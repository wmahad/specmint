use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Output};

use sha2::{Digest, Sha256};

use crate::error::{Error, Result};
use crate::input::GitInput;

pub struct Fetched {
    pub bytes: Vec<u8>,
    pub commit: String,
}

pub fn cache_key(git: &GitInput) -> String {
    let mut hasher = Sha256::new();
    hasher.update(git.repo.as_bytes());
    hasher.update(b"\0");
    hasher.update(git.git_ref.as_deref().unwrap_or("HEAD").as_bytes());
    hasher.update(b"\0");
    hasher.update(git.path.as_bytes());
    super::hex_encode(hasher.finalize())
}

pub fn remote_commit(git: &GitInput) -> Result<Option<String>> {
    let wanted = git.git_ref.as_deref().unwrap_or("HEAD");
    let output = run_git(git, None, &["ls-remote", &git.repo, wanted])?;
    let listed = String::from_utf8_lossy(&output.stdout);
    let refs: Vec<(&str, &str)> = listed
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect();
    let candidates = [
        wanted.to_owned(),
        format!("refs/tags/{wanted}"),
        format!("refs/heads/{wanted}"),
    ];
    Ok(candidates.iter().find_map(|candidate| {
        refs.iter()
            .find(|(_, name)| name == candidate)
            .map(|(sha, _)| (*sha).to_owned())
    }))
}

pub fn fetch(git: &GitInput, work_dir: &Path) -> Result<Fetched> {
    if work_dir.exists() {
        std::fs::remove_dir_all(work_dir)?;
    }
    std::fs::create_dir_all(work_dir)?;
    let fetched = fetch_into(git, work_dir);
    let _ = std::fs::remove_dir_all(work_dir);
    fetched
}

fn fetch_into(git: &GitInput, dir: &Path) -> Result<Fetched> {
    let wanted = git.git_ref.as_deref().unwrap_or("HEAD");
    let blob = format!("FETCH_HEAD:{}", git.path);
    run_git(git, Some(dir), &["init", "--quiet"])?;
    run_git(git, Some(dir), &["remote", "add", "origin", &git.repo])?;
    run_git(
        git,
        Some(dir),
        &[
            "fetch",
            "--quiet",
            "--depth",
            "1",
            "--filter=blob:none",
            "origin",
            wanted,
        ],
    )?;
    let commit = run_git(git, Some(dir), &["rev-parse", "FETCH_HEAD"])?;
    let bytes = run_git(git, Some(dir), &["cat-file", "blob", &blob])
        .map_err(|_| {
            Error::source(format!(
                "{git}: no file {} in the repository at {wanted}",
                git.path
            ))
        })?
        .stdout;
    Ok(Fetched {
        bytes,
        commit: String::from_utf8_lossy(&commit.stdout).trim().to_owned(),
    })
}

fn run_git(git: &GitInput, dir: Option<&Path>, args: &[&str]) -> Result<Output> {
    let mut command = Command::new("git");
    command.args(args).env("GIT_TERMINAL_PROMPT", "0");
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let output = command.output().map_err(|e| match e.kind() {
        ErrorKind::NotFound => Error::source(format!(
            "{git}: a git input needs `git`, which is not installed or not on PATH"
        )),
        _ => Error::source(format!("{git}: could not run `git {}`: {e}", args[0])),
    })?;
    if output.status.success() {
        return Ok(output);
    }
    let stderr = String::from_utf8_lossy(&output.stderr).replace(&git.repo, &git.redacted_repo());
    let stderr = stderr.trim();
    let reason = if stderr.is_empty() {
        format!("exit status {}", output.status)
    } else {
        stderr.to_owned()
    };
    Err(Error::source(format!(
        "{git}: `git {}` failed: {reason}",
        args[0]
    )))
}
