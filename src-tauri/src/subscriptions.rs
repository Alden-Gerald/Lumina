use crate::providers::{Model, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize)]
pub struct AccountModel {
    pub id: String,
    pub label: String,
    pub efforts: Vec<String>,
    pub is_default: bool,
    pub aliases: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Catalog {
    installed: bool,
    enabled: bool,
    status: String,
    auth: String,
    models: Vec<ModelEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModelEntry {
    slug: String,
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    is_default: bool,
    capabilities: Option<Capabilities>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Capabilities {
    #[serde(default)]
    option_descriptors: Vec<OptionDescriptor>,
}

#[derive(Debug, Deserialize)]
struct OptionDescriptor {
    id: String,
    role: Option<String>,
    #[serde(default)]
    options: Vec<OptionChoice>,
    #[serde(default, rename = "promptInjectedValues")]
    prompt_injected_values: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct OptionChoice {
    id: String,
}

impl ModelEntry {
    fn reasoning(&self) -> Option<&OptionDescriptor> {
        self.capabilities
            .as_ref()?
            .option_descriptors
            .iter()
            .find(|option| {
                option.role.as_deref() == Some("reasoning")
                    || matches!(
                        option.id.as_str(),
                        "reasoningEffort" | "effort" | "thought_level"
                    )
            })
    }

    fn efforts(&self) -> impl Iterator<Item = &str> {
        self.reasoning().into_iter().flat_map(|option| {
            option.options.iter().filter_map(|choice| {
                (!option.prompt_injected_values.contains(&choice.id)).then_some(choice.id.as_str())
            })
        })
    }

    fn summary(self) -> AccountModel {
        let efforts = self.efforts().map(str::to_owned).collect();
        AccountModel {
            id: self.slug,
            label: self.name,
            efforts,
            is_default: self.is_default,
            aliases: self.aliases,
        }
    }
}

pub fn models(provider: &str) -> Result<Vec<AccountModel>> {
    #[cfg(target_os = "linux")]
    return linux::models(provider);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = provider;
        Err("T3 Code subscriptions require Relay’s Linux sandbox.".into())
    }
}

pub fn ask(model: &Model, prompt: &str) -> Result<String> {
    #[cfg(target_os = "linux")]
    return linux::ask(model, prompt);
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (model, prompt);
        Err("T3 Code subscriptions require Relay’s Linux sandbox.".into())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use reqwest::blocking::{Client, Response};
    use serde_json::{json, Value};
    use std::{
        fs,
        io::{Read, Write},
        net::TcpListener,
        os::unix::fs::OpenOptionsExt,
        path::{Path, PathBuf},
        process::{Child, Command, Stdio},
        thread,
        time::{Duration, Instant},
    };
    pub(super) struct Login {
        name: &'static str,
        binary: &'static str,
        source: PathBuf,
        destination: &'static str,
    }

    fn antigravity_login(home: &Path, session: &Path) -> Result<Login> {
        let credential = "antigravity-oauth-token";
        let config = home.join(".gemini/antigravity-cli");
        let output = Command::new("timeout")
            .args([
                "8",
                "secret-tool",
                "lookup",
                "username",
                "antigravity-unified",
                "service",
                "gemini",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        let token = match output {
            Ok(output) if output.status.success() && !output.stdout.is_empty() => output.stdout,
            _ if config
                .join("antigravity-oauth-token-unified-session")
                .exists() =>
            {
                return Err(
                    "Unlock your keyring or sign in to Antigravity through Settings → Providers."
                        .into(),
                );
            }
            _ => fs::read(config.join(credential))
                .map_err(|_| "Sign in to Antigravity through Settings → Providers.")?,
        };
        let source = session.join("antigravity");
        fs::create_dir(&source)
            .and_then(|_| {
                fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(source.join(credential))?
                    .write_all(&token)
            })
            .map_err(|_| "Could not prepare the private Antigravity session.")?;
        Ok(Login {
            name: "Antigravity",
            binary: "agy",
            source,
            destination: "/tmp/relay-home/.gemini/antigravity-cli",
        })
    }

    fn login(provider: &str, session: &Path) -> Result<Login> {
        let home = PathBuf::from(
            std::env::var_os("HOME").ok_or("Relay could not locate your home directory.")?,
        );
        if provider == "antigravity-subscription" {
            return antigravity_login(&home, session);
        }
        let codex = provider == "codex-subscription";
        let login = if codex {
            let dir = std::env::var_os("CODEX_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".codex"));
            Login {
                name: "ChatGPT",
                binary: "codex",
                source: dir.join("auth.json"),
                destination: "/tmp/relay-home/.codex/auth.json",
            }
        } else {
            let dir = std::env::var_os("CLAUDE_CONFIG_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join(".claude"));
            Login {
                name: "Claude",
                binary: "claude",
                source: dir.join(".credentials.json"),
                destination: "/tmp/relay-home/.claude/.credentials.json",
            }
        };
        let valid_login = fs::read(&login.source)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|auth| {
                if codex {
                    matches!(
                        auth["auth_mode"].as_str(),
                        Some("chatgpt" | "chatgptAuthTokens") | None
                    ) && auth["tokens"].is_object()
                } else {
                    auth["claudeAiOauth"].is_object()
                }
            });
        if !valid_login {
            return Err(format!("Sign in to the {} subscription through Settings → Providers. Relay needs the local CLI login file.", login.name));
        }
        Ok(login)
    }

    struct Backend {
        child: Child,
        _session: tempfile::TempDir,
        client: Client,
        address: String,
        token: String,
        driver: &'static str,
    }

    impl Drop for Backend {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    impl Backend {
        fn start(provider: &str) -> Result<Self> {
            let driver = match provider {
                "antigravity-subscription" => "antigravity",
                "codex-subscription" => "codex",
                "claude-subscription" => "claudeAgent",
                _ => return Err("Unsupported T3 Code provider.".into()),
            };
            let client = Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(2))
                .timeout(Duration::from_secs(200))
                .build()
                .map_err(|_| "Could not prepare the T3 Code connection.")?;
            let session =
                tempfile::tempdir().map_err(|_| "Could not create a private T3 Code session.")?;
            let install = match std::env::var_os("RELAY_T3_BACKEND") {
                Some(path) => PathBuf::from(path),
                None => PathBuf::from(
                    std::env::var_os("HOME")
                        .ok_or("Relay could not locate your home directory.")?,
                )
                .join(".local/opt/relay/t3-code"),
            };
            let runtime = install.join("relay-node");
            if !runtime.is_file() || !install.join("apps/server/dist/bin.mjs").is_file() {
                return Err("Relay's T3 Code backend is missing. Run t3/install-backend from the Relay source folder.".into());
            }
            let login = login(provider, session.path())?;
            let settings = session.path().join("settings.json");
            let instances = ["antigravity", "codex", "claudeAgent"]
                .into_iter()
                .zip(["agy", "codex", "claude"])
                .map(|(id, bin)| {
                    (
                        id.to_owned(),
                        json!({
                            "driver": id,
                            "enabled": id == driver,
                            "usageAccess": "denied",
                            "config": {"binaryPath": format!("/relay-bin/{bin}")}
                        }),
                    )
                })
                .collect::<serde_json::Map<String, Value>>();
            fs::write(
                &settings,
                json!({
                    "providerInstances": instances,
                    "enableProviderUpdateChecks": false,
                })
                .to_string(),
            )
            .map_err(|_| "Could not initialize the private T3 Code settings.")?;

            let binary = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
                .filter_map(|dir| dir.join(login.binary).canonicalize().ok())
                .find(|path| path.is_file())
                .ok_or_else(|| {
                    format!(
                        "Install the {} CLI and sign in through Relay Settings.",
                        login.name
                    )
                })?;
            let listener = TcpListener::bind(("127.0.0.1", 0))
                .map_err(|_| "Could not reserve a local T3 Code port.")?;
            let port = listener
                .local_addr()
                .map_err(|_| "Could not read the T3 Code port.")?
                .port();
            let mut key = [0u8; 32];
            fs::File::open("/dev/urandom")
                .and_then(|mut file| file.read_exact(&mut key))
                .map_err(|_| "Could not secure the local T3 Code connection.")?;
            let token: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
            let mut command = Command::new("bwrap");
            command.env_clear().env("PATH", "/usr/bin:/bin").args([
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
                "--dev",
                "/dev",
                "--proc",
                "/proc",
                "--tmpfs",
                "/tmp",
                "--dir",
                "/tmp/relay-home",
                "--dir",
                "/work",
                "--chdir",
                "/work",
                "--dir",
                "/relay-bin",
                "--setenv",
                "HOME",
                "/tmp/relay-home",
                "--setenv",
                "PATH",
                "/relay-bin:/usr/bin",
                "--setenv",
                "CI",
                "1",
                "--setenv",
                "DO_NOT_TRACK",
                "1",
                "--setenv",
                "DISABLE_TELEMETRY",
                "1",
            ]);
            command
                .env("RELAY_T3_TOKEN", &token)
                .args(["--setenv", "RELAY_T3_DRIVER", driver])
                .arg("--ro-bind")
                .arg(&install)
                .arg("/relay-t3")
                .arg("--ro-bind")
                .arg(settings)
                .arg("/tmp/relay-home/.t3/userdata/settings.json")
                .arg("--ro-bind")
                .arg(binary)
                .arg(format!("/relay-bin/{}", login.binary));
            if driver == "antigravity" {
                command.args([
                    "--setenv",
                    "AGY_CLI_FORCE_FILE_TOKEN_STORAGE",
                    "1",
                    "--setenv",
                    "AGY_CLI_DISABLE_AUTO_UPDATE",
                    "1",
                ]);
            }
            command
                .arg(if driver == "antigravity" {
                    "--bind"
                } else {
                    "--ro-bind"
                })
                .arg(login.source)
                .arg(login.destination)
                .args([
                    "/relay-t3/relay-node",
                    "/relay-t3/apps/server/dist/bin.mjs",
                    "serve",
                    "--mode",
                    "desktop",
                    "--no-browser",
                    "--host",
                    "127.0.0.1",
                    "--base-dir",
                    "/tmp/relay-home/.t3",
                    "--port",
                ])
                .arg(port.to_string())
                .arg("/work")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            drop(listener);
            let child = command
                .spawn()
                .map_err(|_| "Could not start the isolated T3 Code backend.")?;
            let mut backend = Self {
                child,
                _session: session,
                client,
                address: format!("http://127.0.0.1:{port}/api/relay/v1"),
                token,
                driver,
            };
            let deadline = Instant::now() + Duration::from_secs(20);
            while Instant::now() < deadline {
                if backend
                    .child
                    .try_wait()
                    .map_err(|_| "Could not check the T3 Code backend.")?
                    .is_some()
                {
                    return Err("The isolated T3 Code backend exited during startup.".into());
                }
                let ready = backend
                    .client
                    .get(format!("{}/status", backend.address))
                    .bearer_auth(&backend.token)
                    .timeout(Duration::from_millis(350))
                    .send()
                    .ok()
                    .filter(|response| response.status().is_success())
                    .and_then(|response| response.json::<Value>().ok())
                    .is_some_and(|value| value["version"].as_u64() == Some(1));
                if ready {
                    return Ok(backend);
                }
                thread::sleep(Duration::from_millis(100));
            }
            Err("The T3 Code backend did not answer its version check.".into())
        }

        fn catalog(&self) -> Result<Vec<ModelEntry>> {
            let response = self
                .client
                .get(format!("{}/catalog", self.address))
                .bearer_auth(&self.token)
                .send()
                .map_err(connection_error)?;
            let catalog: Catalog = checked(response)?
                .json()
                .map_err(|_| "T3 Code returned an invalid model catalog.")?;
            if !catalog.installed || !catalog.enabled || catalog.status == "disabled" {
                return Err("This provider is unavailable in the T3 Code backend.".into());
            }
            if catalog.auth == "unauthenticated" {
                return Err(
                    "Sign in to the provider in Relay Settings, then refresh the models.".into(),
                );
            }
            if catalog.status == "error" || catalog.models.is_empty() {
                return Err("T3 Code could not load a model catalog for this provider.".into());
            }
            Ok(catalog.models)
        }

        fn reply(&self, model: &ModelEntry, effort: Option<&str>, prompt: &str) -> Result<String> {
            let mut selection = json!({"instanceId":self.driver,"model":model.slug});
            if let Some(effort) = effort {
                let option = model
                    .reasoning()
                    .filter(|_| model.efforts().any(|choice| choice == effort))
                    .ok_or("Choose a reasoning level offered by this model.")?;
                selection["options"] = json!([{"id":option.id,"value":effort}]);
            }
            let response = self
                .client
                .post(format!("{}/reply", self.address))
                .bearer_auth(&self.token)
                .json(&json!({"selection":selection,"prompt":prompt}))
                .send()
                .map_err(connection_error)?;
            let value: Value = checked(response)?
                .json()
                .map_err(|_| "T3 Code returned an invalid reply.")?;
            value["text"]
                .as_str()
                .filter(|text| !text.trim().is_empty())
                .map(str::to_owned)
                .ok_or_else(|| "The model returned no text.".into())
        }
    }

    fn connection_error(error: reqwest::Error) -> String {
        if error.is_timeout() {
            "The T3 Code provider took too long to respond."
        } else {
            "Could not connect to the isolated T3 Code backend."
        }
        .into()
    }

    fn checked(response: Response) -> Result<Response> {
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status().as_u16();
        let message = response
            .json::<Value>()
            .ok()
            .and_then(|value| value["error"].as_str().map(str::to_owned));
        Err(message.unwrap_or_else(|| format!("T3 Code returned HTTP {status}.")))
    }

    pub fn models(provider: &str) -> Result<Vec<AccountModel>> {
        Backend::start(provider)?
            .catalog()
            .map(|entries| entries.into_iter().map(ModelEntry::summary).collect())
    }

    pub fn ask(model: &Model, prompt: &str) -> Result<String> {
        if prompt.len() > 480_000 {
            return Err("This request exceeds the T3 Code text limit.".into());
        }
        let backend = Backend::start(&model.provider)?;
        let catalog = backend.catalog()?;
        let (slug, legacy_effort) = if model.provider == "antigravity-subscription" {
            model
                .model
                .strip_prefix("gemini-4-neon-")
                .filter(|effort| matches!(*effort, "low" | "medium" | "high" | "xhigh"))
                .map_or((model.model.as_str(), None), |effort| {
                    ("gemini-4-neon", Some(effort))
                })
        } else {
            (model.model.as_str(), None)
        };
        let entry = if slug == "codex-default" && model.provider == "codex-subscription" {
            catalog.iter().find(|entry| entry.is_default).or_else(|| catalog.first())
        } else {
            catalog.iter().find(|entry| entry.slug == slug || entry.aliases.iter().any(|alias| alias == slug))
        }.ok_or_else(|| format!("{} is no longer available in the signed-in provider catalog. Choose another model.", model.model))?;
        backend.reply(entry, model.effort.as_deref().or(legacy_effort), prompt)
    }
}
