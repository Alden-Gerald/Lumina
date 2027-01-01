use crate::{providers::Result, subscriptions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Codex,
    Claude,
    Antigravity,
}

impl Provider {
    pub fn binary(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Antigravity => "agy",
        }
    }

    fn subscription(self) -> &'static str {
        match self {
            Self::Codex => "codex-subscription",
            Self::Claude => "claude-subscription",
            Self::Antigravity => "antigravity-subscription",
        }
    }

    pub fn login(self) -> &'static [&'static str] {
        match self {
            Self::Codex => &["login"],
            Self::Claude => &["auth", "login", "--claudeai"],
            Self::Antigravity => &["login"],
        }
    }
}

#[derive(Serialize)]
pub struct AccountStatus {
    status: &'static str,
    plan: Option<String>,
    limits: Vec<Limit>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    models: Vec<subscriptions::AccountModel>,
    #[serde(skip_serializing_if = "Option::is_none")]
    catalog_error: Option<String>,
}

#[derive(Serialize)]
pub struct Limit {
    pub label: String,
    pub remaining: f64,
    pub resets_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reset_label: Option<String>,
}

impl AccountStatus {
    fn new(status: &'static str) -> Self {
        Self {
            status,
            plan: None,
            limits: Vec::new(),
            models: Vec::new(),
            catalog_error: None,
        }
    }
}

pub fn status(provider: Provider, include_usage: bool) -> Result<AccountStatus> {
    let mut account = cli_status(provider, include_usage)?;
    if account.status == "connected" {
        match subscriptions::models(provider.subscription()) {
            Ok(models) => account.models = models,
            Err(error) => account.catalog_error = Some(error),
        }
    }
    Ok(account)
}

fn cli_status(provider: Provider, include_usage: bool) -> Result<AccountStatus> {
    match provider {
        Provider::Codex => codex_status(),
        Provider::Claude => {
            let Some((success, stdout)) =
                read_command(provider.binary(), &["auth", "status", "--json"])?
            else {
                return Ok(AccountStatus::new("missing"));
            };
            let data: Value = serde_json::from_str(&stdout)
                .map_err(|_| "Claude Code could not check its sign-in status.")?;
            if data["loggedIn"].as_bool() == Some(false) {
                return Ok(AccountStatus::new("signed-out"));
            }
            if !success {
                return Err("Claude Code could not check its sign-in status.".into());
            }
            let mut account = AccountStatus::new(match data["authMethod"].as_str() {
                Some("claude.ai" | "claudeai") => "connected",
                _ if data["storedClaudeAiLogin"].as_bool() == Some(true) => "connected",
                _ => "other-auth",
            });
            account.plan = data["planTier"]
                .as_str()
                .or(data["subscriptionType"].as_str())
                .map(str::to_owned);
            if include_usage && account.status == "connected" {
                account.limits = crate::provider_usage::read_claude_limits();
            }
            Ok(account)
        }
        Provider::Antigravity => {
            let Some((success, _)) = read_command(provider.binary(), &["login", "--status"])?
            else {
                return Ok(AccountStatus::new("missing"));
            };
            let mut account = AccountStatus::new(if success { "connected" } else { "signed-out" });
            if include_usage && success {
                if let Ok(Some((true, output))) = read_command(provider.binary(), &["usage", "--json"]) {
                    if let Ok(usage) = serde_json::from_str(&output) {
                        account.limits = crate::provider_usage::antigravity_limits(&usage);
                    }
                }
            }
            Ok(account)
        }
    }
}

pub fn logout(provider: Provider) -> Result<()> {
    let args: &[&str] = match provider {
        Provider::Codex | Provider::Antigravity => &["logout"],
        Provider::Claude => &["auth", "logout"],
    };
    match read_command(provider.binary(), args)? {
        Some((false, _)) => Err("The provider CLI could not sign out.".into()),
        Some((true, _)) | None => Ok(()),
    }
}

fn read_command(binary: &str, args: &[&str]) -> Result<Option<(bool, String)>> {
    let mut child = match Command::new(binary)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("Could not start the provider CLI.".into()),
    };
    let Some(stdout) = child.stdout.take() else {
        return Err("Could not read provider output.".into());
    };
    let (tx, rx) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        use std::io::Read;
        let mut output = String::new();
        let result = stdout
            .take(64 * 1024)
            .read_to_string(&mut output)
            .map(|_| output);
        let _ = tx.send(result);
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    let output = (|| {
        let text = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .map_err(|_| "The provider CLI did not respond.")?
            .map_err(|_| "Could not read the provider status.")?;
        loop {
            if let Some(status) = child
                .try_wait()
                .map_err(|_| "Could not read the provider exit status.")?
            {
                return Ok(Some((status.success(), text)));
            }
            if Instant::now() >= deadline {
                return Err("The provider CLI did not exit.".into());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    })();
    if output.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    output
}

struct Codex {
    child: Child,
    stdin: ChildStdin,
    responses: Receiver<Value>,
}

impl Drop for Codex {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Codex {
    fn open() -> Result<Option<Self>> {
        let mut child = match Command::new("codex")
            .arg("app-server")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("Could not start Codex app-server.".into()),
        };
        let stdin = child.stdin.take().ok_or("Could not open Codex input.")?;
        let stdout = child.stdout.take().ok_or("Could not open Codex output.")?;
        let (tx, responses) = mpsc::sync_channel(16);
        std::thread::spawn(move || {
            for line in BufReader::new(stdout)
                .lines()
                .map_while(std::result::Result::ok)
            {
                if let Ok(response) = serde_json::from_str(&line) {
                    if tx.send(response).is_err() {
                        break;
                    }
                }
            }
        });
        Ok(Some(Self {
            child,
            stdin,
            responses,
        }))
    }

    fn send(&mut self, message: Value) -> Result<()> {
        writeln!(self.stdin, "{message}")
            .and_then(|_| self.stdin.flush())
            .map_err(|_| "Codex app-server stopped responding.".into())
    }

    fn request(&mut self, id: u64, method: &str, params: Option<Value>) -> Result<Value> {
        let mut message = json!({"id":id,"method":method});
        if let Some(params) = params {
            message["params"] = params;
        }
        self.send(message)?;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let response = self
                .responses
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .map_err(|_| "Codex app-server did not respond.")?;
            if response["id"].as_u64() == Some(id) && response.get("method").is_none() {
                return response
                    .get("result")
                    .cloned()
                    .ok_or_else(|| format!("Codex could not complete {method}."));
            }
        }
    }


}

fn codex_status() -> Result<AccountStatus> {
    let Some(mut codex) = Codex::open()? else {
        return Ok(AccountStatus::new("missing"));
    };
    codex.request(1,"initialize",Some(json!({"clientInfo":{"name":"relay","title":"Relay","version":env!("CARGO_PKG_VERSION")}})))?;
    codex.send(json!({"method":"initialized"}))?;
    let info = codex.request(2, "account/read", Some(json!({"refreshToken":false})))?;
    let account = &info["account"];
    let auth = match account["type"].as_str() {
        Some("chatgpt" | "chatgptAuthTokens") => "connected",
        Some(_) => "other-auth",
        None => "signed-out",
    };
    let mut status = AccountStatus::new(auth);
    status.plan = account["planType"].as_str().map(str::to_owned);
    if auth == "connected" {
        if let Ok(data) = codex.request(3, "account/rateLimits/read", None) {
            status.limits = codex_limits(&data);
        }
    }
    Ok(status)
}

fn codex_limits(data: &Value) -> Vec<Limit> {
    let related = data["rateLimitsByLimitId"]
        .as_object()
        .filter(|limits| !limits.is_empty());
    let snapshots: Vec<&Value> = related.map_or_else(
        || vec![&data["rateLimits"]],
        |limits| limits.values().collect(),
    );
    let multiple = snapshots.len() > 1;
    snapshots
        .into_iter()
        .flat_map(|snapshot| {
            ["primary", "secondary"].into_iter().filter_map(move |key| {
                let window = &snapshot[key];
                let used = window["usedPercent"].as_f64()?;
                let span = window["windowDurationMins"].as_u64();
                let mut label = match span {
                    Some(10080) => "Weekly".to_owned(),
                    Some(1440) => "Daily".to_owned(),
                    Some(minutes) if minutes >= 60 && minutes % 60 == 0 => {
                        format!("{}-hour window", minutes / 60)
                    }
                    Some(minutes) if minutes > 0 => format!("{minutes}-minute window"),
                    _ if key == "primary" => "Session".to_owned(),
                    _ => "Secondary window".to_owned(),
                };
                if multiple {
                    if let Some(name) = snapshot["limitName"]
                        .as_str()
                        .or(snapshot["limitId"].as_str())
                    {
                        label = format!("{name} · {label}");
                    }
                }
                Some(Limit {
                    label,
                    remaining: (100.0 - used).clamp(0.0, 100.0),
                    resets_at: window["resetsAt"].as_i64(),
                    reset_label: None,
                })
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn percentage_remaining_comes_from_reported_usage() {
        let data = json!({"rateLimits":{"primary":{"usedPercent":37,"windowDurationMins":300,"resetsAt":1790000000},"secondary":{"usedPercent":120,"windowDurationMins":10080}}});
        let limits = codex_limits(&data);
        assert_eq!(limits[0].remaining, 63.0);
        assert_eq!(limits[0].resets_at, Some(1790000000));
        assert_eq!(limits[1].label, "Weekly");
        assert_eq!(limits[1].remaining, 0.0);
        assert!(codex_limits(&Value::Null).is_empty());
    }
}
