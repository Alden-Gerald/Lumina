use crate::providers::{embedding, Result};
use regex::Regex;
use serde::Serialize;
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use walkdir::WalkDir;

#[derive(Clone, Serialize)]
pub struct Project {
    pub path: PathBuf,
    pub name: String,
    #[serde(skip)]
    pub summary: String,
}

pub fn from_folder(folder: PathBuf) -> Result<Project> {
    let path = folder.canonicalize().map_err(|error| error.to_string())?;
    if !path.is_dir() || !path.join(".git").exists() {
        return Err("Choose the root folder of a Git repository.".into());
    }
    let git = Command::new("git")
        .current_dir(&path)
        .args(["rev-parse", "--is-inside-work-tree", "--show-prefix"])
        .output()
        .map_err(|error| format!("Could not check the Git repository: {error}"))?;
    if !git.status.success() || git.stdout != b"true\n\n" {
        return Err("Choose the root folder of a Git repository.".into());
    }
    if path.to_str().is_none() {
        return Err("The project path must use valid UTF-8.".into());
    }
    Ok(describe(&path))
}

pub fn scan(roots: &[String]) -> Vec<Project> {
    let defaults;
    let roots = if roots.is_empty() {
        let Some(home) = std::env::home_dir() else {
            return Vec::new();
        };
        defaults = ["Applications", "Projects", "projects", "src"]
            .into_iter()
            .filter_map(|name| home.join(name).into_os_string().into_string().ok())
            .collect::<Vec<_>>();
        defaults.as_slice()
    } else {
        roots
    };
    let mut seen = HashSet::new();
    let mut projects = Vec::new();
    for root in roots {
        let Ok(root) = fs::canonicalize(root) else {
            continue;
        };
        let mut entries = WalkDir::new(root).max_depth(5).into_iter();
        while let Some(entry) = entries.next() {
            let Ok(entry) = entry else { continue };
            let path = entry.path();
            if !entry.file_type().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy();
            if entry.depth() > 0
                && (name.starts_with('.')
                    || matches!(
                        name.as_ref(),
                        "node_modules" | "target" | "vendor" | "build"
                    ))
            {
                entries.skip_current_dir();
                continue;
            }
            if !path.join(".git").exists() || !seen.insert(path.to_path_buf()) {
                continue;
            }
            projects.push(describe(path));
            if projects.len() >= 100 {
                return projects;
            }
        }
    }
    projects
}

fn describe(path: &Path) -> Project {
    let description = ["README.md", "readme.md", "Cargo.toml", "package.json"]
        .iter()
        .filter_map(|name| bounded_read(&path.join(name), 2000))
        .collect::<Vec<_>>()
        .join(" ");
    let folders = fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .take(30)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(" ");
    Project {
        path: path.to_path_buf(),
        name: path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned(),
        summary: format!("{description} {folders}"),
    }
}

fn bounded_read(path: &Path, limit: usize) -> Option<String> {
    use std::io::Read;
    let info = fs::symlink_metadata(path).ok()?;
    if !info.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(limit as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[derive(Serialize)]
pub struct Matches {
    pub candidates: Vec<Project>,
    pub selected: Option<PathBuf>,
}

pub fn discover(roots: &[String], query: &str) -> Result<Matches> {
    let token = Regex::new(r"[a-z0-9]{3,}").map_err(|err| err.to_string())?;
    let query = query.to_lowercase();
    let terms = token
        .find_iter(&query)
        .map(|m| m.as_str())
        .filter(|t| {
            !matches!(
                *t,
                "the"
                    | "and"
                    | "fix"
                    | "add"
                    | "with"
                    | "for"
                    | "from"
                    | "into"
                    | "this"
                    | "make"
                    | "update"
            )
        })
        .collect::<HashSet<_>>();
    let mut scores: Vec<_> = scan(roots)
        .into_iter()
        .map(|project| {
            let name = project.name.to_lowercase();
            let summary = project.summary.to_lowercase();
            let score = terms
                .iter()
                .map(|t| {
                    if name.contains(t) {
                        4.0
                    } else if summary.contains(t) {
                        1.0
                    } else {
                        0.0
                    }
                })
                .sum::<f32>();
            (score, project)
        })
        .collect();
    scores.sort_by(|a, b| b.0.total_cmp(&a.0));
    if query.is_empty() || scores.is_empty() {
        let selected = (scores.len() == 1).then(|| scores[0].1.path.clone());
        return Ok(Matches {
            candidates: scores.into_iter().map(|(_, project)| project).collect(),
            selected,
        });
    }
    if let Ok(query_vec) = embedding(&query) {
        for (score, project) in scores.iter_mut().take(8) {
            if let Ok(project_vec) = embedding(&format!(
                "{} {}",
                project.name,
                project.summary.chars().take(1200).collect::<String>()
            )) {
                *score += cosine(&query_vec, &project_vec).max(0.0) * 4.0;
            } else {
                break;
            }
        }
        scores.sort_by(|a, b| b.0.total_cmp(&a.0));
    }
    let selected = scores.first().and_then(|(first, project)| {
        let next = scores.get(1).map_or(0.0, |candidate| candidate.0);
        (*first >= 3.0 && first - next >= 2.0 || scores.len() == 1).then(|| project.path.clone())
    });
    Ok(Matches {
        candidates: scores.into_iter().map(|(_, p)| p).collect(),
        selected,
    })
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    let norms =
        (a.iter().map(|x| x * x).sum::<f32>() * b.iter().map(|x| x * x).sum::<f32>()).sqrt();
    if norms == 0.0 {
        return 0.0;
    }
    a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>() / norms
}
