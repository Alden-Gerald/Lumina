//! A small, versioned desktop store. Legacy Lumina data uses a different directory.

use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::Message;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Settings {
    pub endpoint: String,
    #[serde(default = "default_search_endpoint")]
    pub search_endpoint: String,
    pub model: String,
    pub context: u32,
    pub output: u32,
    pub prompts: Vec<Preset>,
    pub providers: Vec<Provider>,
    pub default_provider: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            endpoint: "http://127.0.0.1:11434/v1".to_owned(),
            search_endpoint: default_search_endpoint(),
            model: "qwen4-35b-a3b".to_owned(),
            context: 32_768,
            output: 4_096,
            prompts: vec![Preset {
                name: "General review".to_owned(),
                text: "Look for bugs introduced by the change. Prioritize clear correctness regressions, data loss and missing edge cases. Report only findings supported by the code.".to_owned(),
            }],
            providers: Vec::new(),
            default_provider: None,
        }
    }
}

fn default_search_endpoint() -> String {
    crate::search::DEFAULT_ENDPOINT.to_owned()
}

impl Settings {
    pub fn default_provider(&self) -> Option<&Provider> {
        self.providers
            .iter()
            .find(|p| Some(&p.id) == self.default_provider.as_ref())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub repository: String,
    pub trigger: Trigger,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Trigger {
    Mention { handle: String },
    Workflow { file: String, reference: String },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Turn {
    pub message: Message,
    pub note: Option<String>,
    #[serde(default)]
    pub sources: Vec<crate::search::SearchSource>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub title: String,
    pub turns: Vec<Turn>,
}

impl Conversation {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            title: "New chat".to_owned(),
            turns: Vec::new(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Data {
    pub version: u32,
    pub settings: Settings,
    pub conversations: Vec<Conversation>,
    #[serde(default)]
    pub workflow_requests: Vec<String>,
    #[serde(default)]
    pub reviews: Vec<crate::review::SavedReview>,
}

impl Default for Data {
    fn default() -> Self {
        Self {
            version: 1,
            settings: Settings::default(),
            conversations: Vec::new(),
            workflow_requests: Vec::new(),
            reviews: Vec::new(),
        }
    }
}

pub struct Store(PathBuf);

impl Store {
    pub fn open() -> Result<(Self, Data)> {
        let path = gtk::glib::user_data_dir().join("lumina-desktop");
        let store = Self(path);
        let data = match fs::read(store.file()) {
            Ok(bytes) => {
                let data: Data = serde_json::from_slice(&bytes)
                    .context("Could not read chat history and settings")?;
                ensure!(data.version == 1, "Unsupported app data version");
                data
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Data::default(),
            Err(error) => return Err(error).context("Could not open desktop data"),
        };
        Ok((store, data))
    }

    fn file(&self) -> PathBuf {
        self.0.join("workspace.json")
    }

    pub fn save(&self, data: &Data) -> Result<()> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.0)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(&serde_json::to_vec_pretty(data)?)?;
        file.as_file().sync_all()?;
        file.persist(self.file())?;
        Ok(())
    }
}

pub fn text_file(path: &Path) -> Result<String> {
    use std::io::Read;

    ensure!(fs::metadata(path)?.is_file(), "Choose a regular text file");
    let file = fs::File::open(path)?;
    ensure!(file.metadata()?.is_file(), "Choose a regular text file");
    let mut bytes = Vec::new();
    file.take(512 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= 512 * 1024,
        "Attachments are limited to 512 KiB per file"
    );
    ensure!(!bytes.contains(&0), "Choose a text file");
    String::from_utf8(bytes).context("Choose a UTF-8 text file")
}
