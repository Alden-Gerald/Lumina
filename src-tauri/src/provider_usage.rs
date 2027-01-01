use crate::accounts::Limit;
use serde_json::Value;
use time::{format_description::well_known::Rfc3339, OffsetDateTime};

pub fn antigravity_limits(data: &Value) -> Vec<Limit> {
    fn visit(value: &Value, inherited_label: Option<&str>, limits: &mut Vec<Limit>) {
        if let Some(rows) = value.as_array() {
            for row in rows {
                visit(row, inherited_label, limits);
            }
        }
        let Some(fields) = value.as_object() else {
            return;
        };
        let string = |keys: &[&str]| keys.iter().find_map(|key| fields.get(*key)?.as_str());
        let number = |keys: &[&str]| keys.iter().find_map(|key| fields.get(*key)?.as_f64());
        let label = string(&[
            "display_name",
            "displayName",
            "model_name",
            "modelName",
            "model_id",
            "modelId",
            "name",
            "label",
            "model",
        ])
        .or(inherited_label);
        let remaining = number(&[
            "remaining_percentage",
            "remainingPercentage",
            "remaining_percent",
            "remainingPercent",
        ])
        .or_else(|| {
            number(&["remaining_fraction", "remainingFraction"]).map(|fraction| fraction * 100.0)
        });
        if let (Some(label), Some(remaining)) = (label, remaining) {
            let reset = fields
                .get("reset_time")
                .or_else(|| fields.get("resetTime"))
                .or_else(|| fields.get("resetsAt"));
            let resets_at = reset.and_then(|reset| {
                reset.as_i64().or_else(|| {
                    OffsetDateTime::parse(reset.as_str()?, &Rfc3339)
                        .ok()
                        .map(|date| date.unix_timestamp())
                })
            });
            if !limits.iter().any(|limit| limit.label == label) {
                limits.push(Limit {
                    label: label.into(),
                    remaining: remaining.clamp(0.0, 100.0),
                    resets_at,
                    reset_label: None,
                });
            }
            return;
        }
        for (key, field) in fields {
            if field.is_array() || field.is_object() {
                let key_label = key.starts_with("gemini-").then_some(key.as_str());
                visit(field, key_label.or(label), limits);
            }
        }
    }
    let mut limits = Vec::new();
    visit(data, None, &mut limits);
    limits
}

fn claude_limits(screen: &str) -> Vec<Limit> {
    use regex::Regex;
    use std::sync::OnceLock;

    static PERCENT: OnceLock<Regex> = OnceLock::new();
    let percent = PERCENT.get_or_init(|| {
        Regex::new(r"(?i)(\d{1,3}(?:\.\d+)?)\s*%\s*(used|left|remaining)").unwrap()
    });
    let mut label = None;
    let mut limits: Vec<Limit> = Vec::new();
    for line in screen.lines().map(str::trim) {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("current session")
            || lower.starts_with("current week")
            || lower.starts_with("extra usage")
        {
            label = Some(line);
        } else if let Some(reset) = line.strip_prefix("Resets ") {
            if let Some(limit) = limits.last_mut() {
                limit.reset_label = Some(reset.trim().to_owned());
            }
        } else if let (Some(name), Some(found)) = (label, percent.captures(line)) {
            label = None;
            if let Ok(value) = found[1].parse::<f64>() {
                let remaining = if found[2].eq_ignore_ascii_case("used") {
                    100.0 - value
                } else {
                    value
                };
                limits.push(Limit {
                    label: name.into(),
                    remaining: remaining.clamp(0.0, 100.0),
                    resets_at: None,
                    reset_label: None,
                });
            }
        }
    }
    limits
}

#[cfg(target_os = "linux")]
pub fn read_claude_limits() -> Vec<Limit> {
    read_claude_screen().unwrap_or_default()
}

#[cfg(not(target_os = "linux"))]
pub fn read_claude_limits() -> Vec<Limit> {
    Vec::new()
}

#[cfg(target_os = "linux")]
fn read_claude_screen() -> Option<Vec<Limit>> {
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};
    use serde_json::json;
    use std::{
        fs,
        io::{Read, Write},
        path::PathBuf,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let credentials = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".claude"))
        .join(".credentials.json");
    let cli = std::env::split_paths(&std::env::var_os("PATH")?).find_map(|dir| {
        dir.join("claude")
            .canonicalize()
            .ok()
            .filter(|p| p.is_file())
    })?;
    let scratch = tempfile::tempdir().ok()?;
    fs::write(
        scratch.path().join(".claude.json"),
        json!({
            "hasCompletedOnboarding": true, "theme": "dark", "hasAcknowledgedSecurityNotice": true,
            "projects": {"/tmp/relay-work": {"hasTrustDialogAccepted":true}}
        })
        .to_string(),
    )
    .ok()?;

    let mut command = CommandBuilder::new("/usr/bin/bwrap");
    command.env_clear();
    command.env("PATH", "/usr/bin");
    command.args([
        "--unshare-all",
        "--share-net",
        "--die-with-parent",
        "--cap-drop",
        "ALL",
        "--ro-bind",
        "/usr",
        "/usr",
        "--symlink",
        "usr/bin",
        "/bin",
        "--symlink",
        "usr/lib64",
        "/lib64",
        "--symlink",
        "usr/lib",
        "/lib",
        "--ro-bind",
        "/etc/resolv.conf",
        "/etc/resolv.conf",
        "--ro-bind-try",
        "/etc/pki",
        "/etc/pki",
        "--ro-bind-try",
        "/etc/ssl",
        "/etc/ssl",
        "--ro-bind-try",
        "/usr/share/zoneinfo",
        "/usr/share/zoneinfo",
        "--dev",
        "/dev",
        "--proc",
        "/proc",
        "--tmpfs",
        "/tmp",
        "--dir",
        "/tmp/relay-work",
        "--chdir",
        "/tmp/relay-work",
        "--setenv",
        "HOME",
        "/tmp/relay-home",
        "--setenv",
        "TERM",
        "xterm-256color",
        "--setenv",
        "DISABLE_TELEMETRY",
        "1",
        "--setenv",
        "DISABLE_AUTOUPDATER",
        "1",
        "--bind",
    ]);
    command.arg(scratch.path());
    command.args([
        "/tmp/relay-home/.claude",
        "--setenv",
        "CLAUDE_CONFIG_DIR",
        "/tmp/relay-home/.claude",
        "--ro-bind",
    ]);
    command.arg(credentials);
    command.args(["/tmp/relay-home/.claude/.credentials.json", "--ro-bind"]);
    command.arg(cli);
    command.args([
        "/relay-claude",
        "/relay-claude",
        "--safe-mode",
        "--strict-mcp-config",
        "--mcp-config",
        r#"{"mcpServers":{}}"#,
        "--tools",
        "",
    ]);
    for key in ["TZ", "LANG"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 48,
            cols: 115,
            pixel_width: 0,
            pixel_height: 0,
        })
        .ok()?;
    let mut child = pair.slave.spawn_command(command).ok()?;
    drop(pair.slave);
    let result = (|| {
        let mut reader = pair.master.try_clone_reader().ok()?;
        let mut input = pair.master.take_writer().ok()?;
        let (tx, rx) = mpsc::sync_channel(8);
        thread::spawn(move || {
            let mut buf = [0; 8192];
            while let Ok(size) = reader.read(&mut buf) {
                if size == 0 || tx.send(buf[..size].to_vec()).is_err() {
                    break;
                }
            }
        });
        let mut parser = vt100::Parser::new(48, 115, 0);
        let mut sent = false;
        let mut best = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(9);
        while Instant::now() < deadline {
            match rx.recv_timeout(Duration::from_millis(350)) {
                Ok(bytes) => parser.process(&bytes),
                Err(mpsc::RecvTimeoutError::Timeout) if !best.is_empty() => break,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            let screen = parser.screen().contents();
            if !sent && screen.contains("❯") && !screen.contains("Trust this folder") {
                input.write_all(b"/usage").ok()?;
                thread::sleep(Duration::from_millis(100));
                input.write_all(b"\r").ok()?;
                sent = true;
            }
            if sent {
                let limits = claude_limits(&screen);
                if !limits.is_empty() && limits.len() >= best.len() {
                    best = limits;
                }
            }
        }
        Some(best)
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    #[ignore = "requires an installed Claude Code CLI with a local subscription login"]
    fn reads_live_claude_usage() {
        let limits = read_claude_limits();
        assert!(!limits.is_empty(), "Claude did not report usage windows");
        assert!(limits
            .iter()
            .all(|limit| (0.0..=100.0).contains(&limit.remaining)));
    }
    #[test]
    fn parses_usage_windows_and_keeps_provider_reset_text() {
        let limits = claude_limits("Current session\n\n████ 12% used\nResets 5:20pm (Asia/Jakarta)\n\nCurrent week (all models)\n████ 98% used\nResets Jan 4, 1am (Asia/Jakarta)");
        assert_eq!(limits.len(), 2);
        assert_eq!(limits[0].remaining, 88.0);
        assert_eq!(
            limits[1].reset_label.as_deref(),
            Some("Jan 4, 1am (Asia/Jakarta)")
        );
    }
    #[test]
    fn parses_reported_antigravity_quota_and_reset_time() {
        let limits = antigravity_limits(
            &json!({"quota_buckets":[{"model_name":"Gemini","remaining_fraction":0.73,"reset_time":"2027-01-02T01:00:00Z"}]}),
        );
        assert_eq!(limits.len(), 1);
        assert_eq!(limits[0].remaining, 73.0);
        assert!(limits[0].resets_at.is_some());
    }
}
