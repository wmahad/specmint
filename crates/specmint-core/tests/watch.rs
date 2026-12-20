use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use specmint::generate::ConfigSource;
use specmint::watch::{WatchTargets, Watcher, watch_targets};
use tempfile::tempdir;

const WAIT: Duration = Duration::from_secs(5);
const QUIET: Duration = Duration::from_millis(800);

fn real(dir: &Path) -> PathBuf {
    dir.canonicalize().unwrap()
}

fn write_config(dir: &Path, input: &str) -> PathBuf {
    let path = dir.join("specmint.config.json");
    std::fs::write(
        &path,
        format!(r#"{{"input":{input},"output":{{"path":"gen"}},"plugins":{{"ts":true}}}}"#),
    )
    .unwrap();
    path
}

fn started(files: &[PathBuf]) -> (Watcher, Receiver<Vec<PathBuf>>) {
    let (tx, rx) = channel();
    let mut watcher = Watcher::new(Duration::from_millis(100), move |changed| {
        let _ = tx.send(changed);
    })
    .unwrap();
    watcher.watch(files).unwrap();
    settle(&rx);
    (watcher, rx)
}

fn settle(rx: &Receiver<Vec<PathBuf>>) {
    std::thread::sleep(Duration::from_millis(500));
    while rx.try_recv().is_ok() {}
}

#[test]
fn a_local_spec_and_the_config_are_watched() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let config = write_config(&dir, r#""spec.yaml""#);

    let targets = watch_targets(&ConfigSource::Path(config.clone()), None);

    assert_eq!(
        targets,
        WatchTargets {
            files: vec![config, dir.join("spec.yaml")],
            unwatched_input: None,
        }
    );
}

#[test]
fn the_input_argument_replaces_the_configs_spec() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let config = write_config(&dir, r#""spec.yaml""#);
    let other = dir.join("other.yaml");

    let targets = watch_targets(
        &ConfigSource::Path(config.clone()),
        Some(other.display().to_string()),
    );

    assert_eq!(targets.files, vec![config, other]);
}

#[test]
fn a_remote_input_leaves_only_the_config_watched_and_says_so() {
    let dir = tempdir().unwrap();
    let config = write_config(dir.path(), r#""https://example.com/openapi.yaml""#);

    let targets = watch_targets(&ConfigSource::Path(config.clone()), None);

    assert_eq!(targets.files, vec![config]);
    assert_eq!(
        targets.unwatched_input.as_deref(),
        Some("https://example.com/openapi.yaml")
    );
}

#[test]
fn an_inline_spec_lives_in_the_config_so_watching_the_config_covers_it() {
    let dir = tempdir().unwrap();
    let config = write_config(dir.path(), r#"{"openapi":"3.0.3","paths":{}}"#);

    let targets = watch_targets(&ConfigSource::Path(config.clone()), None);

    assert_eq!(
        targets,
        WatchTargets {
            files: vec![config],
            unwatched_input: None,
        }
    );
}

#[test]
fn a_broken_config_is_still_watched() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("specmint.config.json");
    std::fs::write(&config, "{ not json").unwrap();

    let targets = watch_targets(&ConfigSource::Path(config.clone()), None);

    assert_eq!(targets.files, vec![config]);
}

#[test]
fn editing_a_watched_file_reports_it_once_per_burst() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    std::fs::write(&spec, "a").unwrap();
    let (_watcher, rx) = started(std::slice::from_ref(&spec));

    std::fs::write(&spec, "b").unwrap();
    std::fs::write(&spec, "c").unwrap();

    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec]);
    assert!(rx.recv_timeout(QUIET).is_err());
}

#[test]
fn a_save_that_replaces_the_file_is_seen() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    std::fs::write(&spec, "a").unwrap();
    let (_watcher, rx) = started(std::slice::from_ref(&spec));

    let temp = dir.join(".spec.yaml.swp");
    std::fs::write(&temp, "b").unwrap();
    std::fs::rename(&temp, &spec).unwrap();

    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec.clone()]);

    std::fs::write(&spec, "c").unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec]);
}

#[test]
fn other_files_in_the_same_folder_are_ignored() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    std::fs::write(&spec, "a").unwrap();
    let (_watcher, rx) = started(std::slice::from_ref(&spec));

    std::fs::create_dir(dir.join("gen")).unwrap();
    std::fs::write(dir.join("gen").join("types.ts"), "x").unwrap();
    std::fs::write(dir.join("notes.txt"), "x").unwrap();

    assert!(rx.recv_timeout(QUIET).is_err());
}

#[test]
fn watching_a_new_set_drops_the_old_files() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let old = dir.join("old.yaml");
    let new = dir.join("new.yaml");
    std::fs::write(&old, "a").unwrap();
    std::fs::write(&new, "a").unwrap();
    let (mut watcher, rx) = started(std::slice::from_ref(&old));

    watcher.watch(std::slice::from_ref(&new)).unwrap();
    settle(&rx);
    std::fs::write(&old, "b").unwrap();
    std::fs::write(&new, "b").unwrap();

    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![new]);
}

#[test]
fn a_relative_path_is_watched_from_the_current_folder() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    std::fs::write(&spec, "a").unwrap();
    let relative = pathdiff(&spec);
    let (_watcher, rx) = started(&[relative]);

    std::fs::write(&spec, "b").unwrap();

    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec]);
}

fn pathdiff(target: &Path) -> PathBuf {
    let cwd = std::env::current_dir().unwrap().canonicalize().unwrap();
    let ups = cwd.components().count() - 1;
    let mut relative = PathBuf::new();
    for _ in 0..ups {
        relative.push("..");
    }
    relative.join(target.strip_prefix("/").unwrap())
}
