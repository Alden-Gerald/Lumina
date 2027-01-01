use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Model {
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub fallback: Option<Box<Model>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

pub fn client() -> Result<Client> {
    Client::builder()
        .timeout(Duration::from_secs(240))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|err| err.to_string())
}

fn key(name: &str) -> Result<String> {
    std::env::var(name).map_err(|_| format!("Set {name} before launching Relay."))
}

fn valid_model(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./:".contains(&b))
        && !name.contains("..")
}

pub fn resolve(model: &Model) -> Result<(&Model, bool)> {
    if model.provider == "claude-cli" && claude_available() {
        return Ok((model, false));
    }
    if model.provider.ends_with("-cli") {
        let fallback = model.fallback.as_deref().ok_or_else(|| {
            "This coding CLI has no verified permission adapter. Configure a compatible fallback."
                .to_owned()
        })?;
        if fallback.provider.ends_with("-cli") || fallback.provider.ends_with("-subscription") {
            return Err("Choose a direct API or local model for the fallback.".to_owned());
        }
        return Ok((fallback, true));
    }
    Ok((model, false))
}

pub fn ask(model: &Model, prompt: &str) -> Result<String> {
    if !valid_model(&model.model) {
        return Err("Enter a valid provider model ID.".to_owned());
    }
    if matches!(
        model.provider.as_str(),
        "claude-subscription" | "codex-subscription" | "antigravity-subscription"
    ) {
        return crate::subscriptions::ask(model, prompt);
    }
    if model.provider == "claude-cli" {
        return ask_claude(model, prompt);
    }
    let client = client()?;
    let (request, mut body) = match model.provider.as_str() {
        "anthropic" => (
            client
                .post("https://api.anthropic.com/v1/messages")
                .header("x-api-key", key("ANTHROPIC_API_KEY")?)
                .header("anthropic-version", "2023-06-01"),
            json!({"model":model.model,"max_tokens":8192,"messages":[{"role":"user","content":prompt}]}),
        ),
        "gemini" => (
            client
                .post(format!(
                    "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
                    model.model
                ))
                .header("x-goog-api-key", key("GEMINI_API_KEY")?),
            json!({"contents":[{"role":"user","parts":[{"text":prompt}]}]}),
        ),
        "openai" => (
            client
                .post("https://api.openai.com/v1/chat/completions")
                .bearer_auth(key("OPENAI_API_KEY")?),
            json!({"model":model.model,"messages":[{"role":"user","content":prompt}]}),
        ),
        "local" => (
            client.post(format!(
                "http://127.0.0.1:{}/v1/chat/completions",
                local_port("RELAY_LOCAL_PORT", 18767)
            )),
            json!({"model":model.model,"messages":[{"role":"user","content":prompt}],"chat_template_kwargs":{"enable_thinking":false},"max_tokens":3072}),
        ),
        _ => return Err("Unsupported provider.".into()),
    };
    if let Some(effort) = model.effort.as_deref() {
        match (model.provider.as_str(), model.model.as_str(), effort) {
            ("anthropic", "claude-opus-5-6" | "claude-sonnet-5-6" | "claude-opus-5-5" | "claude-sonnet-5-5", "low" | "medium" | "high" | "xhigh" | "max") => {
                body["output_config"] = json!({"effort": effort});
                body["max_tokens"] = json!(32768);
            }
            ("openai", "gpt-5.4", "low" | "medium" | "high" | "xhigh") => {
                body["reasoning_effort"] = json!(effort);
            }
            _ => return Err("Choose a reasoning level supported by this model.".into()),
        }
    }
    let response = request.json(&body).send().map_err(|err| {
        if err.is_timeout() {
            "The model took too long to respond."
        } else {
            "Could not connect to the model provider."
        }
        .to_owned()
    })?;
    if !response.status().is_success() {
        return Err(format!(
            "{} returned HTTP {} for {}.",
            model.provider,
            response.status(),
            model.model
        ));
    }
    let value: Value = response
        .json()
        .map_err(|_| "Invalid provider response.".to_owned())?;
    let text = match model.provider.as_str() {
        "anthropic" => collect(&value["content"]),
        "gemini" => collect(&value["candidates"][0]["content"]["parts"]),
        _ => value
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned(),
    };
    if text.trim().is_empty() {
        return Err("The model returned no text.".into());
    }
    Ok(text)
}

fn collect(parts: &Value) -> String {
    parts
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn embedding(text: &str) -> Result<Vec<f32>> {
    let body: Value = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(4))
        .build()
        .map_err(|e| e.to_string())?
        .post(format!(
            "http://127.0.0.1:{}/v1/embeddings",
            local_port("RELAY_EMBEDDING_PORT", 18768)
        ))
        .json(&json!({"input":text}))
        .send()
        .and_then(|r| r.error_for_status())
        .and_then(|r| r.json())
        .map_err(|e| e.to_string())?;
    serde_json::from_value(body["data"][0]["embedding"].clone()).map_err(|e| e.to_string())
}

fn local_port(key: &str, default: u16) -> u16 {
    std::env::var(key)
        .ok()
        .and_then(|port| port.parse().ok())
        .unwrap_or(default)
}

#[cfg(target_os = "linux")]
fn claude_path() -> Option<std::path::PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join("claude"))
        .find_map(|path| path.canonicalize().ok().filter(|path| path.is_file()))
}

fn claude_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        claude_path().is_some()
            && std::env::var_os("ANTHROPIC_API_KEY").is_some()
            && std::process::Command::new("bwrap")
                .args([
                    "--unshare-all",
                    "--ro-bind",
                    "/usr",
                    "/usr",
                    "--symlink",
                    "usr/lib64",
                    "/lib64",
                    "/usr/bin/true",
                ])
                .status()
                .is_ok_and(|s| s.success())
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

fn ask_claude(model: &Model, prompt: &str) -> Result<String> {
    #[cfg(target_os = "linux")]
    {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let path = claude_path().ok_or("Install Claude Code to use this connection.")?;
        let mut process = Command::new("bwrap")
            .env_clear()
            .env("ANTHROPIC_API_KEY", key("ANTHROPIC_API_KEY")?)
            .args([
                "--unshare-all",
                "--share-net",
                "--die-with-parent",
                "--cap-drop",
                "ALL",
                "--ro-bind",
                "/usr",
                "/usr",
            ])
            .args([
                "--symlink",
                "usr/bin",
                "/bin",
                "--symlink",
                "usr/lib64",
                "/lib64",
                "--symlink",
                "usr/lib",
                "/lib",
            ])
            .args([
                "--ro-bind",
                "/etc/resolv.conf",
                "/etc/resolv.conf",
                "--ro-bind-try",
                "/etc/pki",
                "/etc/pki",
                "--ro-bind-try",
                "/etc/ssl",
                "/etc/ssl",
                "--dev",
                "/dev",
                "--proc",
                "/proc",
                "--tmpfs",
                "/tmp",
                "--ro-bind",
            ])
            .arg(path)
            .args([
                "/claude",
                "--chdir",
                "/tmp",
                "--setenv",
                "HOME",
                "/tmp",
                "--setenv",
                "PATH",
                "/usr/bin",
                "--setenv",
                "DISABLE_TELEMETRY",
                "1",
                "/usr/bin/timeout",
                "-k",
                "10",
                "240",
                "/claude",
                "-p",
                "--model",
                &model.model,
                "--tools",
                "",
                "--strict-mcp-config",
                "--mcp-config",
                "{\"mcpServers\":{}}",
                "--no-session-persistence",
                "--output-format",
                "json",
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Could not start Claude Code in isolation.")?;
        process
            .stdin
            .take()
            .ok_or("Claude Code has no input stream.")?
            .write_all(prompt.as_bytes())
            .map_err(|_| "Claude Code closed the input stream.")?;
        let output = process
            .wait_with_output()
            .map_err(|_| "Claude Code did not finish.")?;
        if !output.status.success() {
            return Err(
                "Claude Code returned an error. Check the CLI version, model and API key.".into(),
            );
        }
        let value: Value =
            serde_json::from_slice(&output.stdout).map_err(|_| "Invalid Claude Code response.")?;
        value["result"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
            .ok_or("Claude Code did not return text.".into())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (model, prompt);
        Err("The Claude Code adapter currently requires Linux.".into())
    }
}
