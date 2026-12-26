use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use tempfile::tempdir;

const WAIT: Duration = Duration::from_secs(10);
const QUIET: Duration = Duration::from_secs(1);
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
        let (reader, writer) = std::io::pipe().unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_specmint"))
            .args(["generate", "--watch"])
            .args(args)
            .current_dir(cwd)
            .env_remove("RUST_LOG")
            .stdout(writer.try_clone().unwrap())
            .stderr(writer)
            .spawn()
            .unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines().map_while(Result::ok) {
                let line = if line.starts_with("gen/") {
                    Line::Out(line)
                } else {
                    Line::Err(line)
                };
                let _ = tx.send(line);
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

    fn quiet(&self) {
        if let Ok(line) = self.lines.recv_timeout(QUIET) {
            panic!("expected no output, saw {line:?}");
        }
    }

    fn until_watching(&self) -> Vec<Line> {
        self.until(|line| matches!(line, Line::Err(text) if text.starts_with("specmint: watching")))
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
    watch.quiet();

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
    watch.quiet();
    std::fs::write(
        &spec,
        format!("{}# a comment\n", original.replace("Pet", "Animal")),
    )
    .unwrap();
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
fn after_a_failed_run_saving_the_same_bytes_runs_again() {
    let (dir, spec) = project();
    let gen_path = dir.path().join("gen");
    std::fs::write(&gen_path, "in the way").unwrap();
    let watch = Watch::start(dir.path(), &[]);
    let first = watch.until_watching();
    assert!(
        matches!(first.first(), Some(Line::Err(text)) if text.starts_with("error: ")),
        "{first:#?}"
    );
    watch.quiet();

    std::fs::remove_file(&gen_path).unwrap();
    let same = std::fs::read(&spec).unwrap();
    std::fs::write(&spec, same).unwrap();

    assert_eq!(
        watch.until(|line| line == &out("gen/types.ts")),
        vec![err("specmint: spec.yaml changed"), out("gen/types.ts")]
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

#[test]
fn a_config_that_does_not_load_at_startup_says_the_spec_is_not_watched_until_it_does() {
    let (dir, _) = project();
    let config = dir.path().join("specmint.config.json");
    std::fs::write(&config, "{ not json").unwrap();
    let watch = Watch::start(dir.path(), &[]);

    let first = watch.until_watching();
    assert_eq!(
        first[first.len() - 2..],
        [
            err("specmint: the config can't be loaded, so the spec is not watched until it loads"),
            err("specmint: watching specmint.config.json"),
        ]
    );

    std::fs::write(&config, CONFIG).unwrap();
    assert_eq!(
        watch.until_watching(),
        vec![
            err("specmint: specmint.config.json changed"),
            out("gen/types.ts"),
            err("specmint: watching specmint.config.json, spec.yaml"),
        ]
    );
}

#[cfg(unix)]
#[test]
fn ctrl_c_stops_watching_with_exit_code_zero() {
    let (dir, _) = project();
    let mut watch = Watch::start(dir.path(), &[]);
    watch.until_watching();

    let status = Command::new("kill")
        .args(["-INT", &watch.child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());

    let deadline = Instant::now() + WAIT;
    let exit = loop {
        if let Some(exit) = watch.child.try_wait().unwrap() {
            break exit;
        }
        assert!(Instant::now() < deadline, "still running after SIGINT");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(exit.code(), Some(0));
}

#[test]
fn a_rerun_prints_problems_then_plugin_warnings_then_notes() {
    let (dir, spec) = project();
    std::fs::write(
        dir.path().join("specmint.config.json"),
        r#"{"input":"spec.yaml","cache":{"dir":".cache"},"output":{"path":"gen"},"plugins":{"ts":true,"zod":true}}"#,
    )
    .unwrap();
    let watch = Watch::start(dir.path(), &["--plugins", "zod"]);
    watch.until_watching();

    let next = dir.path().join("next.yaml");
    std::fs::copy(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../specmint-core/tests/fixtures/findings.openapi.yaml"),
        &next,
    )
    .unwrap();
    std::fs::rename(&next, &spec).unwrap();
    let seen = watch.until(|line| line == &out("gen/zod.ts"));
    let rerun = seen
        .iter()
        .rposition(|line| line == &err("specmint: spec.yaml changed"))
        .unwrap();
    assert_eq!(
        seen[rerun..],
        [
            err("specmint: spec.yaml changed"),
            err(
                r#"warning: duplicate operationId `listPets` (at paths["/owners"].get.operationId)"#
            ),
            err(
                "warning: zod.ts imports its cycle types from types.ts, which the `ts` plugin writes, but `ts` is not in this run. Generate types.ts too or the import will not resolve"
            ),
            err(
                "note: $ref `#/components/schemas/Pet` inside example data is literal; OpenAPI doesn't follow it (at components.schemas.Pet.example)"
            ),
            err(
                r#"note: the status 200 response type of operation `listPets` and the status 200 response type of operation `listPets` both name the identifier `ListPetsStatus200`; the latter is emitted as `ListPetsStatus200_2` (at paths["/owners"].get)"#
            ),
            err(
                r#"note: the success response type of operation `listPets` and the success response type of operation `listPets` both name the identifier `ListPetsResponse`; the latter is emitted as `ListPetsResponse_2` (at paths["/owners"].get)"#
            ),
            err(
                r#"note: the options type of operation `listPets` and the options type of operation `listPets` both name the identifier `ListPetsOptions`; the latter is emitted as `ListPetsOptions_2` (at paths["/owners"].get)"#
            ),
            err(
                r#"note: the responses type of operation `listPets` and the responses type of operation `listPets` both name the identifier `ListPetsResponses`; the latter is emitted as `ListPetsResponses_2` (at paths["/owners"].get)"#
            ),
            out("gen/zod.ts"),
        ]
    );
}

#[test]
fn with_an_array_config_editing_one_spec_regenerates_only_that_config() {
    let (dir, spec) = project();
    std::fs::copy(&spec, dir.path().join("other.yaml")).unwrap();
    std::fs::write(
        dir.path().join("specmint.config.json"),
        r#"[{"name":"pets","input":"spec.yaml","cache":{"dir":".cache"},"output":{"path":"gen/pets"},"plugins":{"ts":true}},{"name":"other","input":"other.yaml","cache":{"dir":".cache"},"output":{"path":"gen/other"},"plugins":{"ts":true}}]"#,
    )
    .unwrap();
    let watch = Watch::start(dir.path(), &[]);

    assert_eq!(
        watch.until_watching(),
        vec![
            err("specmint: generating pets"),
            out("gen/pets/types.ts"),
            err("specmint: generating other"),
            out("gen/other/types.ts"),
            err("specmint: watching specmint.config.json, spec.yaml, other.yaml"),
        ]
    );
    watch.quiet();

    let original = std::fs::read_to_string(&spec).unwrap();
    std::fs::write(
        dir.path().join("other.yaml"),
        original.replace("Pet", "Animal"),
    )
    .unwrap();
    assert_eq!(
        watch.until(|line| line == &out("gen/other/types.ts")),
        vec![
            err("specmint: other.yaml changed"),
            err("specmint: generating other"),
            out("gen/other/types.ts"),
        ]
    );
    watch.quiet();
}

#[test]
fn a_failed_config_is_retried_by_the_same_bytes_after_another_config_succeeds() {
    let (dir, spec) = project();
    std::fs::copy(&spec, dir.path().join("other.yaml")).unwrap();
    std::fs::write(&spec, "openapi: [").unwrap();
    std::fs::write(
        dir.path().join("specmint.config.json"),
        r#"[{"name":"pets","input":"spec.yaml","cache":{"dir":".cache"},"output":{"path":"gen/pets"},"plugins":{"ts":true}},{"name":"other","input":"other.yaml","cache":{"dir":".cache"},"output":{"path":"gen/other"},"plugins":{"ts":true}}]"#,
    )
    .unwrap();
    let watch = Watch::start(dir.path(), &[]);
    watch.until_watching();
    watch.quiet();

    let other = std::fs::read_to_string(dir.path().join("other.yaml")).unwrap();
    std::fs::write(
        dir.path().join("other.yaml"),
        other.replace("Pet", "Animal"),
    )
    .unwrap();
    watch.until(|line| line == &out("gen/other/types.ts"));
    watch.quiet();

    std::fs::write(&spec, "openapi: [").unwrap();
    let seen =
        watch.until(|line| matches!(line, line if format!("{line:?}").contains("error: pets: ")));
    assert_eq!(
        seen[..2],
        [
            err("specmint: spec.yaml changed"),
            err("specmint: generating pets"),
        ]
    );
}
