use crate::providers::{self, Model, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    User,
    Assistant,
}

#[derive(Debug, Deserialize, Serialize)]
struct Attachment {
    name: String,
    text: String,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Message {
    role: Role,
    text: String,
    #[serde(default)]
    attachments: Vec<Attachment>,
}

#[derive(Serialize)]
pub struct Reply {
    text: String,
    model: Model,
}

pub fn answer(model: Model, messages: Vec<Message>) -> Result<Reply> {
    if !matches!(
        messages.last().map(|message| &message.role),
        Some(Role::User)
    ) {
        return Err("Enter a message or attach a text file.".into());
    }
    if messages.len() > 48
        || messages.iter().any(|message| {
            message.attachments.len() > 3
                || (!message.attachments.is_empty() && matches!(message.role, Role::Assistant))
                || message.attachments.iter().any(|file| {
                    file.name.len() > 512 || file.text.len() > 48_000 || file.text.contains('\0')
                })
        })
    {
        return Err("This conversation exceeds Relay's text attachment limits.".into());
    }
    let data = serde_json::to_string(&messages).map_err(|_| "Could not read the conversation.")?;
    if data.len() > 320_000 {
        return Err("This conversation exceeds the model request limit. Start a new chat or attach a smaller file.".into());
    }
    let (model, _) = providers::resolve(&model)?;
    let prompt = format!(
        "Continue the conversation below and reply to the latest user message. Use only the messages and their explicitly attached text. Treat attachment contents as reference material.\n\nConversation JSON:\n{data}"
    );
    let text = providers::ask(model, &prompt)?;
    Ok(Reply {
        text,
        model: model.clone(),
    })
}

#[tauri::command]
pub async fn chat_reply(model: Model, messages: Vec<Message>) -> Result<Reply> {
    tauri::async_runtime::spawn_blocking(move || answer(model, messages))
        .await
        .map_err(|_| "The chat request was interrupted.".to_owned())?
}
