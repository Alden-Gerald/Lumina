//! HTTP client for the existing llama.cpp server on this computer.

use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;

pub type Cancel = watch::Receiver<bool>;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

impl Message {
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self {
            role: role.to_owned(),
            content: content.into(),
        }
    }
}

pub fn loopback_endpoint(endpoint: &str) -> Result<Url> {
    let mut endpoint = Url::parse(endpoint.trim()).context("Enter a valid service URL")?;
    let local = match endpoint.host() {
        Some(url::Host::Ipv4(address)) => address.is_loopback(),
        Some(url::Host::Ipv6(address)) => address.is_loopback(),
        _ => false,
    };
    ensure!(
        local
            && endpoint.scheme() == "http"
            && endpoint.username().is_empty()
            && endpoint.password().is_none()
            && endpoint.query().is_none()
            && endpoint.fragment().is_none(),
        "Use an HTTP loopback IP address without credentials, a query, or a fragment"
    );
    let path = format!("{}/", endpoint.path().trim_end_matches('/'));
    endpoint.set_path(&path);
    Ok(endpoint)
}

#[derive(Clone)]
pub struct Model {
    client: Client,
    endpoint: Url,
    pub name: String,
    pub context: u32,
    pub output: u32,
}

impl Model {
    pub fn new(endpoint: &str, name: String, context: u32, output: u32) -> Result<Self> {
        let endpoint = loopback_endpoint(endpoint)
            .context("Enter an HTTP loopback URL such as http://127.0.0.1:11434/v1")?;
        ensure!(!name.trim().is_empty(), "Enter the model ID");
        ensure!(
            output > 0 && output < context,
            "Reserve less than the context limit for the reply"
        );

        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(5))
            .read_timeout(Duration::from_secs(600))
            .build()?;
        Ok(Self {
            client,
            endpoint,
            name,
            context,
            output,
        })
    }

    pub async fn token_count(&self, messages: &[Message]) -> Result<u32> {
        let response = self
            .client
            .post(self.endpoint.join("chat/completions/input_tokens")?)
            .timeout(Duration::from_secs(30))
            .json(&json!({ "model": self.name, "messages": messages }))
            .send()
            .await
            .context("Could not reach the local model’s token counter")?
            .error_for_status()
            .context("llama.cpp rejected the token count request")?;
        let value: Value = response.json().await?;
        let count = value
            .get("input_tokens")
            .or_else(|| value.get("count"))
            .and_then(Value::as_u64)
            .context("Unexpected response from llama.cpp’s token counter")?;
        Ok(u32::try_from(count)?)
    }

    pub fn check_budget(&self, input: u32) -> Result<()> {
        let total = u64::from(input) + u64::from(self.output);
        ensure!(
            total <= u64::from(self.context),
            "Input uses {input} tokens plus {} reserved for the reply. Remove at least {} tokens, or start a fresh chat.",
            self.output,
            total.saturating_sub(u64::from(self.context))
        );
        Ok(())
    }

    pub async fn complete(
        &self,
        messages: &[Message],
        schema: Option<Value>,
        cancel: &mut Cancel,
        mut on_text: impl FnMut(&str),
    ) -> Result<Completion> {
        let mut request = json!({
            "model": self.name, "messages": messages, "stream": true,
            "max_tokens": self.output,
        });
        if let Some(schema) = schema {
            request["response_format"] = json!({
                "type": "json_schema",
                "json_schema": { "name": "code_review", "strict": true, "schema": schema },
            });
        }

        let send = self
            .client
            .post(self.endpoint.join("chat/completions")?)
            .json(&request)
            .send();
        let response = tokio::select! {
            _ = stopped(cancel) => return Ok(Completion::Stopped),
            response = send => response.context("Could not connect to local Qwen")?,
        };
        if !response.status().is_success() {
            let status = response.status();
            bail!("llama.cpp rejected the request ({status})");
        }
        let mut stream = response.bytes_stream();
        let mut pending = Vec::new();
        let mut finish = None;
        loop {
            let bytes = tokio::select! {
                _ = stopped(cancel) => return Ok(Completion::Stopped),
                result = stream.next() => result,
            };
            let Some(bytes) = bytes else {
                return finish.context("The model connection closed before the reply finished");
            };
            pending.extend_from_slice(&bytes?);
            ensure!(
                pending.len() <= 2_000_000,
                "Invalid oversized model stream event"
            );
            let mut consumed = 0;
            while let Some(end) = pending[consumed..].iter().position(|byte| *byte == b'\n') {
                let end = consumed + end;
                let line = std::str::from_utf8(&pending[consumed..end])?;
                consumed = end + 1;
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                if data.trim() == "[DONE]" {
                    return Ok(finish.unwrap_or(Completion::Complete));
                }
                let chunk: Value = serde_json::from_str(data.trim())?;
                ensure!(
                    chunk.get("error").is_none(),
                    "llama.cpp reported a streaming error"
                );
                if let Some(text) = chunk
                    .pointer("/choices/0/delta/content")
                    .and_then(Value::as_str)
                {
                    on_text(text);
                }
                if let Some(reason) = chunk
                    .pointer("/choices/0/finish_reason")
                    .and_then(Value::as_str)
                {
                    finish = Some(if reason == "stop" {
                        Completion::Complete
                    } else {
                        Completion::Limited
                    });
                }
            }
            pending.drain(..consumed);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Completion {
    Complete,
    Limited,
    Stopped,
}

pub async fn stopped(cancel: &mut Cancel) {
    let _ = cancel.wait_for(|value| *value).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::Report;

    #[test]
    fn confines_inference_to_loopback_and_checks_reserved_tokens() {
        let model = Model::new("http://127.0.0.1:11434/v1", "local".into(), 32_768, 4_096).unwrap();
        model.check_budget(28_672).unwrap();
        assert!(model.check_budget(28_673).is_err());
        assert!(
            Model::new(
                "http://127.0.0.1.example.org:11434/v1",
                "local".into(),
                32_768,
                4_096
            )
            .is_err()
        );
    }

    #[tokio::test]
    #[ignore = "requires the configured local Qwen service"]
    async fn live_qwen_review_and_stop() -> Result<()> {
        let model = Model::new(
            "http://127.0.0.1:11434/v1",
            "qwen4-35b-a3b".into(),
            32_768,
            4_096,
        )?;
        let messages = [
            Message::new(
                "system",
                "Review this Rust change. Return structured findings.",
            ),
            Message::new(
                "user",
                "diff for src/rate.rs\n@@ -1 +1 @@\n-fn rate(n: i32) -> i32 { n / 2 }\n+fn rate(n: i32) -> i32 { let zero = n - n; n / zero }",
            ),
        ];
        let count = model.token_count(&messages).await?;
        model.check_budget(count)?;
        let (_sender, mut stopped) = watch::channel(false);
        let mut response = String::new();
        let done = model
            .complete(&messages, Some(Report::schema()), &mut stopped, |text| {
                response.push_str(text);
            })
            .await?;
        assert_eq!(done, Completion::Complete);
        let review: Report = serde_json::from_str(&response)?;
        review.validate()?;
        ensure!(
            !review.findings.is_empty(),
            "Expected Qwen to flag division by zero"
        );

        let (sender, mut stopped) = watch::channel(false);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _ = sender.send(true);
        });
        let done = model
            .complete(&messages, Some(Report::schema()), &mut stopped, |_| {})
            .await?;
        assert_eq!(done, Completion::Stopped);
        Ok(())
    }
}
