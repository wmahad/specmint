use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use tempfile::tempdir;

const WAIT: Duration = Duration::from_secs(10);
const CONFIG: &str = r#"{"input":"spec.yaml","cache":{"dir":".cache"},"output":{"path":"gen"},"plugins":{"ts":true}}"#;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Line {
    Out(String),
    Err(String),
}

struct Watch {
    child: Child,
    lines: Receiver<Line>,
}

impl Watch {
    fn start(cwd: &Path, args: &[&str]) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_specmint"))
            .args(["generate", "--watch"])
            .args(args)
            .current_dir(cwd)
            .env_remove("RUST_LOG")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (tx, lines) = channel();
        let out = BufReader::new(child.stdout.take().unwrap());
        let err = BufReader::new(child.stderr.take().unwrap());
        let out_tx = tx.clone();
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                let _ = out_tx.send(Line::Out(line));
            }
        });
        std::thread::spawn(move || {
            for line in err.lines().map_while(Result::ok) {
                let _ = tx.send(Line::Err(line));
            }
        });
        Self { child, lines }
    }

    fn until(&self, wanted: impl Fn(&Line) -> bool) -> Vec<Line> {
        let deadline = Instant::now() + WAIT;
        let mut seen = Vec::new();
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            let Ok(line) = self.lines.recv_timeout(left) else {
                break;
            };
            let done = wanted(&line);
            seen.push(line);
            if done {
                return seen;
            }
        }
        panic!("timed out; saw {seen:#?}");
    }

    fn until_watching(&self) -> Vec<Line> {
        let seen = self.until(
            |line| matches!(line, Line::Err(text) if text.starts_with("specmint: watching")),
        );
        std::thread::sleep(Duration::from_millis(500));
        seen
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn project() -> (tempfile::TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../specmint-core/tests/fixtures/tiny.openapi.yaml"),
        dir.path().join("spec.yaml"),
    )
    .unwrap();
    std::fs::write(dir.path().join("specmint.config.json"), CONFIG).unwrap();
    let spec = dir.path().join("spec.yaml");
    (dir, spec)
}

fn out(text: &str) -> Line {
    Line::Out(text.to_owned())
}

fn err(text: &str) -> Line {
    Line::Err(text.to_owned())
}

#[test]
fn editing_the_spec_regenerates_and_an_unchanged_save_writes_nothing() {
    let (dir, spec) = project();
    let watch = Watch::start(dir.path(), &[]);

    assert_eq!(
        watch.until_watching(),
        vec![
            out("gen/types.ts"),
            err("specmint: watching specmint.config.json, spec.yaml"),
        ]
    );

    let original = std::fs::read_to_string(&spec).unwrap();
    std::fs::write(&spec, original.replace("Pet", "Animal")).unwrap();
    assert_eq!(
        watch.until(|line| line == &out("gen/types.ts")),
        vec![err("specmint: spec.yaml changed"), out("gen/types.ts")]
    );
    let types = std::fs::read_to_string(dir.path().join("gen/types.ts")).unwrap();
    assert!(types.contains("Animal"), "{types}");

    let written = std::fs::metadata(dir.path().join("gen/types.ts"))
        .unwrap()
        .modified()
        .unwrap();
    std::fs::write(&spec, original.replace("Pet", "Animal")).unwrap();
    let seen = watch.until(|line| matches!(line, Line::Err(text) if text.contains("unchanged")));
    assert_eq!(seen.first(), Some(&err("specmint: spec.yaml changed")));
    assert!(!seen.iter().any(|line| matches!(line, Line::Out(_))));
    assert_eq!(
        std::fs::metadata(dir.path().join("gen/types.ts"))
            .unwrap()
            .modified()
            .unwrap(),
        written
    );
}

#[test]
fn a_failed_run_prints_the_error_and_keeps_watching() {
    let (dir, spec) = project();
    let config = dir.path().join("specmint.config.json");
    std::fs::write(&spec, "openapi: [").unwrap();
    let watch = Watch::start(dir.path(), &[]);

    let first = watch.until_watching();
    assert!(
        matches!(first.first(), Some(Line::Err(text)) if text.starts_with("error: ")),
        "{first:#?}"
    );
    assert_eq!(
        first.last(),
        Some(&err("specmint: watching specmint.config.json, spec.yaml"))
    );

    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../specmint-core/tests/fixtures/tiny.openapi.yaml"),
        &spec,
    )
    .unwrap();
    assert_eq!(
        watch.until(|line| line == &out("gen/types.ts")),
        vec![err("specmint: spec.yaml changed"), out("gen/types.ts")]
    );

    std::fs::write(&config, "{ not json").unwrap();
    let broken = watch.until_watching();
    assert_eq!(broken[0], err("specmint: specmint.config.json changed"));
    assert!(matches!(&broken[1], Line::Err(text) if text.starts_with("error: ")));
    assert_eq!(
        broken.last(),
        Some(&err("specmint: watching specmint.config.json"))
    );

    std::fs::write(&config, CONFIG.replace(".cache", ".cache2")).unwrap();
    assert_eq!(
        watch.until_watching(),
        vec![
            err("specmint: specmint.config.json changed"),
            out("gen/types.ts"),
            err("specmint: watching specmint.config.json, spec.yaml"),
        ]
    );
}

#[test]
fn a_remote_input_says_only_the_config_is_watched() {
    let (dir, _) = project();
    std::fs::write(
        dir.path().join("specmint.config.json"),
        CONFIG.replace("spec.yaml", "http://127.0.0.1:9/openapi.yaml"),
    )
    .unwrap();
    let watch = Watch::start(dir.path(), &[]);

    let seen = watch.until_watching();

    assert!(seen.contains(&err(
        "specmint: http://127.0.0.1:9/openapi.yaml is not a local file, so only the config is watched"
    )));
    assert_eq!(
        seen.last(),
        Some(&err("specmint: watching specmint.config.json"))
    );
}
