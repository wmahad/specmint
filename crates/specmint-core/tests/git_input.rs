use std::path::Path;
use std::process::Command;

use tempfile::tempdir;

use specmint::config::CacheConfig;
use specmint::input::Input;
use specmint::source::SourceLoader;

const SPEC_V1: &str = "openapi: 3.0.3\ninfo:\n  title: v1\n  version: 1.0.0\npaths: {}\n";
const SPEC_V2: &str = "openapi: 3.0.3\ninfo:\n  title: v2\n  version: 2.0.0\npaths: {}\n";

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args([
            "-c",
            "user.name=specmint",
            "-c",
            "user.email=specmint@example.com",
        ])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn git_is_installed() -> bool {
    let found = Command::new("git").arg("--version").output().is_ok();
    if !found {
        eprintln!("skipped: git is not installed");
    }
    found
}

fn commit_spec(repo: &Path, spec: &str) -> String {
    std::fs::create_dir_all(repo.join("specs")).unwrap();
    std::fs::write(repo.join("specs/openapi.yaml"), spec).unwrap();
    git(repo, &["add", "."]);
    git(repo, &["commit", "--quiet", "-m", "spec"]);
    git(repo, &["rev-parse", "HEAD"])
}

fn repo_with_spec(root: &Path) -> (std::path::PathBuf, String) {
    let repo = root.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "--quiet"]);
    let commit = commit_spec(&repo, SPEC_V1);
    (repo, commit)
}

fn loader(root: &Path) -> SourceLoader {
    SourceLoader::new(&CacheConfig {
        dir: root.join("cache"),
        ..CacheConfig::default()
    })
    .unwrap()
}

fn git_input(repo: &Path, git_ref: &str) -> Input {
    let url = format!("file://{}", repo.display());
    Input::parse(&format!("git+{url}#{git_ref}:specs/openapi.yaml")).unwrap()
}

#[test]
fn a_git_input_is_fetched_once_and_then_read_from_the_cache_until_its_branch_moves() {
    if !git_is_installed() {
        return;
    }
    let root = tempdir().unwrap();
    let (repo, _) = repo_with_spec(root.path());
    let loader = loader(root.path());
    let input = git_input(&repo, "main");

    let first = loader.load(&input, false).unwrap();
    assert!(!first.from_cache);
    assert_eq!(first.bytes, SPEC_V1.as_bytes());

    let second = loader.load(&input, false).unwrap();
    assert!(second.from_cache);
    assert_eq!(second.bytes, SPEC_V1.as_bytes());

    let forced = loader.load(&input, true).unwrap();
    assert!(!forced.from_cache);

    commit_spec(&repo, SPEC_V2);
    let moved = loader.load(&input, false).unwrap();
    assert!(!moved.from_cache);
    assert_eq!(moved.bytes, SPEC_V2.as_bytes());
}

#[test]
fn a_git_input_pinned_to_a_commit_is_read_from_the_cache_without_asking_the_remote() {
    if !git_is_installed() {
        return;
    }
    let root = tempdir().unwrap();
    let (repo, commit) = repo_with_spec(root.path());
    let loader = loader(root.path());
    let input = git_input(&repo, &commit);

    assert!(!loader.load(&input, false).unwrap().from_cache);
    std::fs::remove_dir_all(&repo).unwrap();

    let cached = loader.load(&input, false).unwrap();
    assert!(cached.from_cache);
    assert_eq!(cached.bytes, SPEC_V1.as_bytes());
}

#[test]
fn a_git_input_names_what_git_could_not_find() {
    if !git_is_installed() {
        return;
    }
    let root = tempdir().unwrap();
    let (repo, _) = repo_with_spec(root.path());
    let loader = loader(root.path());

    let missing_file = Input::parse(&format!(
        "git+file://{}#main:specs/missing.yaml",
        repo.display()
    ))
    .unwrap();
    let err = loader.load(&missing_file, false).unwrap_err().to_string();
    assert!(err.contains("no file specs/missing.yaml"), "{err}");

    let missing_ref = git_input(&repo, "no-such-branch");
    let err = loader.load(&missing_ref, false).unwrap_err().to_string();
    assert!(err.contains("`git fetch` failed"), "{err}");
}
