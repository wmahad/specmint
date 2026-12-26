use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use specmint::generate::ConfigSource;
use specmint::watch::{
    Unwatched, UnwatchedInput, WatchEvent, WatchTargets, Watcher, watch_targets,
};
use tempfile::tempdir;

const WAIT: Duration = Duration::from_secs(5);
const DEBOUNCE: Duration = Duration::from_millis(100);
const QUIET: Duration = Duration::from_millis(400);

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
    let mut watcher = Watcher::new(DEBOUNCE, move |event| {
        if let WatchEvent::Changed(changed) = event {
            let _ = tx.send(changed);
        }
    })
    .unwrap();
    watcher.watch(files).unwrap();
    settle(&rx, &files[0]);
    (watcher, rx)
}

fn settle(rx: &Receiver<Vec<PathBuf>>, file: &Path) {
    std::fs::write(file, "settle").unwrap();
    rx.recv_timeout(WAIT)
        .expect("the watcher never reported the settle write");
    while rx.recv_timeout(DEBOUNCE * 2).is_ok() {}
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
            unwatched: Vec::new(),
            config_imports_unwatched: false,
            specs_by_config: vec![vec![dir.join("spec.yaml")]],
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

    assert_eq!(targets.files, vec![config.clone()]);
    assert_eq!(
        targets.unwatched,
        vec![Unwatched {
            name: None,
            reason: UnwatchedInput::NotLocal("https://example.com/openapi.yaml".to_owned()),
        }]
    );
    assert_eq!(
        targets.announcement(),
        "specmint: https://example.com/openapi.yaml is not a local file, so only the config is watched\nspecmint: watching specmint.config.json"
            .replace("specmint.config.json", &config.display().to_string())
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
            unwatched: Vec::new(),
            config_imports_unwatched: false,
            specs_by_config: vec![Vec::new()],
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
    assert_eq!(
        targets.unwatched,
        vec![Unwatched {
            name: None,
            reason: UnwatchedInput::ConfigNotLoaded,
        }]
    );
    assert!(targets.announcement().starts_with(
        "specmint: the config can't be loaded, so the spec is not watched until it loads\n"
    ));
}

#[test]
fn a_config_that_is_not_json_says_its_imports_are_not_watched() {
    let dir = tempdir().unwrap();
    let config = dir.path().join("specmint.config.mts");
    let targets = watch_targets(&ConfigSource::Path(config.clone()), None);
    assert!(targets.config_imports_unwatched);
    assert!(targets.announcement().contains("files imported by "));

    let json = write_config(dir.path(), r#""spec.yaml""#);
    let targets = watch_targets(&ConfigSource::Path(json), None);
    assert!(!targets.config_imports_unwatched);
    assert!(!targets.announcement().contains("files imported by"));
}

fn write_array_config(dir: &Path) -> PathBuf {
    let path = dir.join("specmint.config.json");
    std::fs::write(
        &path,
        r#"[{"name":"pets","input":"pets.yaml","output":{"path":"gen/pets"},"plugins":{"ts":true}},{"name":"remote","input":"https://example.com/openapi.yaml","output":{"path":"gen/remote"},"plugins":{"ts":true}},{"name":"store","input":"store.yaml","output":{"path":"gen/store"},"plugins":{"ts":true}}]"#,
    )
    .unwrap();
    path
}

#[test]
fn an_array_config_watches_every_configs_spec_and_names_the_unwatched_ones() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let config = write_array_config(&dir);

    let targets = watch_targets(&ConfigSource::Path(config.clone()), None);

    assert_eq!(
        targets.files,
        vec![config, dir.join("pets.yaml"), dir.join("store.yaml")]
    );
    assert_eq!(
        targets.specs_by_config,
        vec![
            vec![dir.join("pets.yaml")],
            Vec::new(),
            vec![dir.join("store.yaml")]
        ]
    );
    assert!(targets.announcement().starts_with(
        "specmint: remote: https://example.com/openapi.yaml is not a local file, so its spec is not watched\n"
    ));
}

#[test]
fn only_the_configs_whose_spec_changed_are_affected_and_a_config_edit_affects_all() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let config = write_array_config(&dir);
    let targets = watch_targets(&ConfigSource::Path(config.clone()), None);

    assert_eq!(targets.affected(&[dir.join("store.yaml")]), Some(vec![2]));
    assert_eq!(
        targets.affected(&[dir.join("pets.yaml"), dir.join("store.yaml")]),
        Some(vec![0, 2])
    );
    assert_eq!(targets.affected(&[config, dir.join("pets.yaml")]), None);
}

#[test]
fn editing_a_watched_file_reports_it_once_per_burst() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    std::fs::write(&spec, "a").unwrap();
    let (_watcher, rx) = started(std::slice::from_ref(&spec));

    let mut file = std::fs::OpenOptions::new().write(true).open(&spec).unwrap();
    file.write_all(b"b").unwrap();
    file.write_all(b"c").unwrap();
    drop(file);

    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec]);
    assert!(rx.recv_timeout(QUIET).is_err());
}

#[test]
fn one_save_is_one_report() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    std::fs::write(&spec, "a").unwrap();
    let (_watcher, rx) = started(std::slice::from_ref(&spec));

    std::fs::write(&spec, "b").unwrap();

    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec]);
    assert!(rx.recv_timeout(QUIET).is_err());
}

#[test]
fn a_write_made_just_before_watching_is_not_reported() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    let (tx, rx) = channel();
    let mut watcher = Watcher::new(DEBOUNCE, move |event| {
        if let WatchEvent::Changed(changed) = event {
            let _ = tx.send(changed);
        }
    })
    .unwrap();

    std::fs::write(&spec, "a").unwrap();
    watcher.watch(std::slice::from_ref(&spec)).unwrap();

    assert!(rx.recv_timeout(QUIET * 2).is_err());
    std::fs::write(&spec, "b").unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec]);
}

#[test]
fn a_save_that_leaves_the_content_unchanged_is_not_reported() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    std::fs::write(&spec, "a").unwrap();
    let (_watcher, rx) = started(std::slice::from_ref(&spec));

    std::fs::write(&spec, "settle").unwrap();
    assert!(rx.recv_timeout(QUIET).is_err());

    std::fs::write(&spec, "b").unwrap();
    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec]);
}

#[test]
fn after_a_failed_run_a_save_of_the_same_bytes_is_reported() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    std::fs::write(&spec, "a").unwrap();
    let (watcher, rx) = started(std::slice::from_ref(&spec));

    watcher.run_failed();
    assert!(rx.recv_timeout(QUIET).is_err());
    std::fs::write(&spec, "settle").unwrap();

    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec]);
}

#[test]
fn a_failed_run_does_not_report_a_write_made_just_before_watching() {
    let dir = tempdir().unwrap();
    let dir = real(dir.path());
    let spec = dir.join("spec.yaml");
    let (tx, rx) = channel();
    let mut watcher = Watcher::new(DEBOUNCE, move |event| {
        if let WatchEvent::Changed(changed) = event {
            let _ = tx.send(changed);
        }
    })
    .unwrap();

    std::fs::write(&spec, "a").unwrap();
    watcher.watch(std::slice::from_ref(&spec)).unwrap();
    watcher.run_failed();

    assert!(rx.recv_timeout(QUIET * 2).is_err());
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
    std::fs::write(&spec, "b").unwrap();

    assert_eq!(rx.recv_timeout(WAIT).unwrap(), vec![spec]);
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
    settle(&rx, &new);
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
