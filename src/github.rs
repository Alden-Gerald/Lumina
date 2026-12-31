//! GitHub access through the user's existing GitHub CLI login.

use std::{path::Path, process::Stdio, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};
use url::Url;

use crate::store::{Provider, Trigger};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    pub repo: String,
    pub number: u64,
}

impl PullRequest {
    pub fn parse(input: &str) -> Result<Self> {
        let url = Url::parse(input.trim()).context("Enter a GitHub pull request URL")?;
        ensure!(
            url.scheme() == "https"
                && url.host_str() == Some("github.com")
                && url.port().is_none()
                && url.username().is_empty()
                && url.password().is_none(),
            "Use a https://github.com/OWNER/REPO/pull/NUMBER URL"
        );
        let path = url
            .path()
            .trim_end_matches('/')
            .split('/')
            .skip(1)
            .collect::<Vec<_>>();
        let [owner, repo, "pull", number] = path.as_slice() else {
            bail!("Use a GitHub pull request URL ending in /pull/NUMBER");
        };
        let repo = format!("{owner}/{repo}");
        validate_repo(&repo)?;
        let number = number.parse()?;
        ensure!(number > 0, "Enter a positive PR number");
        Ok(Self {
            repo: repo.to_ascii_lowercase(),
            number,
        })
    }

    pub fn endpoint(&self) -> String {
        format!("repos/{}/pulls/{}", self.repo, self.number)
    }

    pub fn url(&self) -> String {
        format!("https://github.com/{}/pull/{}", self.repo, self.number)
    }

    fn comments(&self) -> String {
        format!("repos/{}/issues/{}/comments", self.repo, self.number)
    }
}

fn safe_component(text: &str) -> bool {
    !text.is_empty()
        && text != "."
        && text != ".."
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

pub fn validate_repo(repo: &str) -> Result<()> {
    let (owner, name) = repo
        .split_once('/')
        .context("Enter a repository as OWNER/REPO")?;
    ensure!(
        safe_component(owner) && safe_component(name),
        "Invalid repository name"
    );
    Ok(())
}

pub fn validate_provider(provider: &Provider) -> Result<()> {
    ensure!(
        !provider.name.trim().is_empty(),
        "Give the provider a display name"
    );
    validate_repo(&provider.repository)?;
    match &provider.trigger {
        Trigger::Mention { handle } => {
            let login = handle
                .strip_prefix('@')
                .context("Enter an agent mention starting with @")?;
            ensure!(
                !login.is_empty()
                    && login
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
                "Enter one GitHub agent handle, such as @claude"
            );
            ensure!(
                !["everyone", "here"].contains(&login.to_ascii_lowercase().as_str()),
                "Enter a coding agent handle"
            );
        }
        Trigger::Workflow { file, reference } => {
            ensure!(
                safe_component(file) && (file.ends_with(".yml") || file.ends_with(".yaml")),
                "Enter a GitHub Actions workflow filename, such as request-fix.yml"
            );
            ensure!(
                !reference.is_empty() && reference.split('/').all(safe_component),
                "Enter the configured GitHub ref, such as main"
            );
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Revision {
    pub sha: String,
    pub repo: Option<Repository>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Repository {
    pub full_name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Metadata {
    pub title: String,
    pub state: String,
    pub base: Revision,
    pub head: Revision,
    pub changed_files: usize,
}

impl Metadata {
    pub fn compare(&self, loaded: &Self) -> Result<()> {
        ensure!(self.state == "open", "This pull request is no longer open");
        ensure!(
            self.base == loaded.base && self.head == loaded.head,
            "The pull request changed. Reload it and review the current revision."
        );
        Ok(())
    }
}

#[derive(Debug, Deserialize)]
pub struct ChangedFile {
    pub filename: String,
    pub previous_filename: Option<String>,
    pub status: String,
    pub additions: usize,
    pub deletions: usize,
    pub patch: Option<String>,
}

#[derive(Deserialize)]
struct User {
    login: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Comment {
    pub html_url: String,
}

#[derive(Deserialize)]
struct ExistingComment {
    user: Option<User>,
    body: Option<String>,
    html_url: String,
}

pub async fn metadata(pr: &PullRequest) -> Result<Metadata> {
    let data: Metadata = get(&pr.endpoint()).await?;
    for sha in [&data.base.sha, &data.head.sha] {
        ensure!(
            (sha.len() == 40 || sha.len() == 64) && sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "GitHub returned an invalid commit ID"
        );
    }
    Ok(data)
}

pub async fn files(pr: &PullRequest) -> Result<Vec<ChangedFile>> {
    paginated(&format!("{}/files?per_page=100", pr.endpoint())).await
}

pub async fn file_at(revision: &Revision, path: &str) -> Result<String> {
    let repo = revision
        .repo
        .as_ref()
        .context("The head repository is unavailable")?;
    validate_repo(&repo.full_name)?;
    ensure!(
        !path.is_empty() && path.split('/').all(|part| !matches!(part, "" | "." | "..")),
        "Enter a repository-relative file path"
    );
    let mut url = Url::parse(&format!(
        "https://api.github.com/repos/{}/contents",
        repo.full_name
    ))?;
    url.path_segments_mut()
        .map_err(|()| anyhow::anyhow!("Invalid contents URL"))?
        .extend(path.split('/'));
    url.query_pairs_mut().append_pair("ref", &revision.sha);
    let endpoint = format!(
        "{}?{}",
        url.path().trim_start_matches('/'),
        url.query().unwrap_or("")
    );
    let mut command = api(&endpoint);
    command.args(["-H", "Accept: application/vnd.github.raw+json"]);
    let bytes = run(&mut command, None).await?;
    ensure!(
        bytes.len() <= 512 * 1024 && !bytes.contains(&0),
        "Choose a text file no larger than 512 KiB"
    );
    String::from_utf8(bytes).context("Choose a UTF-8 text file")
}

#[derive(Clone, Debug)]
pub struct FixRequest {
    pub pr: PullRequest,
    pub revision: Metadata,
    pub findings: Comment,
    pub provider: Provider,
}

impl FixRequest {
    pub fn key(&self) -> String {
        hex::encode(Sha256::digest(format!(
            "{}\n{}\n{}\n{}\n{}",
            self.pr.url(),
            self.revision.base.sha,
            self.revision.head.sha,
            self.findings.html_url,
            self.provider.id
        )))
    }

    pub async fn check(&self) -> Result<()> {
        validate_provider(&self.provider)?;
        ensure!(
            self.provider.repository.eq_ignore_ascii_case(&self.pr.repo),
            "The default provider is configured for a different repository"
        );
        metadata(&self.pr).await?.compare(&self.revision)
    }

    pub async fn send(&self) -> Result<String> {
        match &self.provider.trigger {
            Trigger::Mention { handle } => {
                let body = format!(
                    "{handle} Please verify the findings in {} against commits {}..{} and fix confirmed issues on this pull request. Add relevant regression tests.",
                    self.findings.html_url, self.revision.base.sha, self.revision.head.sha
                );
                Ok(post_comment(&self.pr, &self.revision, &body, "fix")
                    .await?
                    .html_url)
            }
            Trigger::Workflow { file, reference } => {
                let endpoint =
                    format!("repos/{}/actions/workflows/{file}/dispatches", self.pr.repo);
                let input = json!({
                    "ref": reference,
                    "inputs": {
                        "pr_number": self.pr.number.to_string(),
                        "findings_url": self.findings.html_url,
                        "head_sha": self.revision.head.sha,
                    },
                });
                let reply = send_json(&endpoint, &input).await?;
                let url = serde_json::from_slice::<Value>(&reply)
                    .ok()
                    .and_then(|value| {
                        value
                            .get("html_url")
                            .and_then(Value::as_str)
                            .map(str::to_owned)
                    })
                    .unwrap_or_else(|| {
                        format!(
                            "https://github.com/{}/actions/workflows/{file}",
                            self.pr.repo
                        )
                    });
                Ok(url)
            }
        }
    }
}

pub async fn publish(pr: &PullRequest, revision: &Metadata, body: &str) -> Result<Comment> {
    metadata(pr).await?.compare(revision)?;
    post_comment(pr, revision, body, "review").await
}

async fn post_comment(
    pr: &PullRequest,
    revision: &Metadata,
    body: &str,
    kind: &str,
) -> Result<Comment> {
    let marker = format!(
        "<!-- lumina-{kind}:{} -->",
        hex::encode(Sha256::digest(body.as_bytes()))
    );
    let endpoint = pr.comments();
    let user: User = get("user").await?;
    let comments: Vec<ExistingComment> = paginated(&format!("{endpoint}?per_page=100")).await?;
    if let Some(previous) = comments.into_iter().find(|comment| {
        comment
            .user
            .as_ref()
            .is_some_and(|poster| poster.login == user.login)
            && comment
                .body
                .as_deref()
                .is_some_and(|text| text.trim_end().ends_with(&marker))
    }) {
        return Ok(Comment {
            html_url: previous.html_url,
        });
    }
    metadata(pr).await?.compare(revision)?;
    let payload = json!({ "body": format!("{body}\n\n{marker}") });
    let bytes = send_json(&endpoint, &payload).await?;
    serde_json::from_slice(&bytes)
        .context("Could not confirm the posted comment. Retry to check GitHub.")
}

fn api(endpoint: &str) -> Command {
    let mut command = Command::new("gh");
    command
        .args(["api", "--hostname", "github.com", endpoint])
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_PAGER", "cat");
    command
}

async fn get<T: DeserializeOwned>(endpoint: &str) -> Result<T> {
    let bytes = run(&mut api(endpoint), None).await?;
    serde_json::from_slice(&bytes).context("Could not read the GitHub response")
}

async fn paginated<T: DeserializeOwned>(endpoint: &str) -> Result<Vec<T>> {
    let bytes = run(api(endpoint).args(["--paginate", "--slurp"]), None).await?;
    let pages: Vec<Vec<T>> =
        serde_json::from_slice(&bytes).context("Could not read GitHub pages")?;
    Ok(pages.into_iter().flatten().collect())
}

async fn send_json(endpoint: &str, input: &Value) -> Result<Vec<u8>> {
    let bytes = serde_json::to_vec(input)?;
    run(
        api(endpoint).args(["--method", "POST", "--input", "-"]),
        Some(&bytes),
    )
    .await
}

pub async fn git(folder: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut command = Command::new("git");
    command
        .current_dir(folder)
        .args([
            "-c",
            "core.fsmonitor=false",
            "--no-optional-locks",
            "--literal-pathspecs",
        ])
        .args(args);
    run(&mut command, None).await
}

async fn run(command: &mut Command, input: Option<&[u8]>) -> Result<Vec<u8>> {
    let program = command
        .as_std()
        .get_program()
        .to_string_lossy()
        .into_owned();
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command.stdin(if input.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    let mut child = command
        .spawn()
        .with_context(|| format!("Could not start {program}. Check that it is installed."))?;
    let stdin = child.stdin.take();
    let result = timeout(Duration::from_secs(90), async move {
        let write = async {
            if let (Some(mut stdin), Some(input)) = (stdin, input) {
                stdin.write_all(input).await?;
            }
            Ok::<(), std::io::Error>(())
        };
        let (output, ()) = tokio::try_join!(child.wait_with_output(), write)?;
        Ok::<_, std::io::Error>(output)
    })
    .await
    .with_context(|| format!("{program} timed out"))??;
    if !result.status.success() {
        let details = String::from_utf8_lossy(&result.stderr);
        let details = details.trim().chars().take(500).collect::<String>();
        return Err(CommandFailure { program, details }.into());
    }
    Ok(result.stdout)
}

#[derive(Debug)]
struct CommandFailure {
    program: String,
    details: String,
}

impl std::fmt::Display for CommandFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} failed: {}", self.program, self.details)
    }
}

impl std::error::Error for CommandFailure {}

pub fn dispatch_rejected(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<CommandFailure>()
        .is_some_and(|failure| {
            ["400", "401", "403", "404", "409", "422", "429"]
                .iter()
                .any(|code| failure.details.contains(&format!("(HTTP {code})")))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_only_github_pull_requests() {
        let pr = PullRequest::parse("https://github.com/Alden-Gerald/Lumina/pull/12").unwrap();
        assert_eq!(pr.repo, "alden-gerald/lumina");
        assert_eq!(pr.number, 12);
        assert!(PullRequest::parse("https://github.com.example.org/org/repo/pull/12").is_err());
        assert!(PullRequest::parse("https://github.com/org/repo/pull/0").is_err());
    }

    #[test]
    fn rejects_changed_or_closed_pull_requests() {
        let loaded: Metadata = serde_json::from_value(json!({
            "title": "Test", "state": "open", "changed_files": 1,
            "base": {"sha": "base"}, "head": {"sha": "head"},
        }))
        .unwrap();
        let mut current = loaded.clone();
        current.compare(&loaded).unwrap();
        current.head.sha = "new".to_owned();
        assert!(current.compare(&loaded).is_err());
        current = loaded.clone();
        current.state = "closed".to_owned();
        assert!(current.compare(&loaded).is_err());
    }
}
