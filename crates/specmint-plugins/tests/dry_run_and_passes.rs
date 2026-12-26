use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tempfile::{TempDir, tempdir};

use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, generate};
use specmint::passes::{PassKind, PassStatus};
use specmint::report::{ConfigReport, run_json};
use specmint::write::FileStatus;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../specmint-core/tests/fixtures/{name}.openapi.yaml"
    ))
}

fn project(output: serde_json::Value) -> TempDir {
    let dir = tempdir().unwrap();
    std::fs::copy(fixture("tiny"), dir.path().join("spec.yaml")).unwrap();
    write_config(dir.path(), output);
    dir
}

fn write_config(dir: &Path, output: serde_json::Value) {
    let mut output_config = serde_json::json!({ "path": "gen", "clean": true });
    if let (Some(base), Some(extra)) = (output_config.as_object_mut(), output.as_object()) {
        base.extend(extra.clone());
    }
    let config = serde_json::json!({
        "input": "spec.yaml",
        "cache": { "dir": ".cache" },
        "output": output_config,
        "plugins": { "ts": true, "faker": { "seed": 2 } }
    });
    std::fs::write(dir.join("specmint.config.json"), config.to_string()).unwrap();
}

fn run(dir: &Path, dry_run: bool, force: bool) -> specmint::Result<GenerateReport> {
    generate(GenerateOptions {
        config: ConfigSource::Path(dir.join("specmint.config.json")),
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: None,
        force,
        write_schema: None,
        dry_run,
    })
}

fn one_config_run(report: &GenerateReport) -> serde_json::Value {
    let errors: Vec<String> = report.error.iter().cloned().collect();
    let line = run_json(report.dry_run, &errors, &[report.config_report().json()]);
    serde_json::from_str(&line).unwrap()
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                files.insert(path.clone(), Vec::new());
                stack.push(path);
            } else {
                files.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

fn statuses(report: &GenerateReport, root: &Path) -> Vec<(String, FileStatus)> {
    report
        .files
        .iter()
        .map(|change| {
            let path = change.path.strip_prefix(root).unwrap_or(&change.path);
            (path.display().to_string(), change.status)
        })
        .collect()
}

#[test]
fn a_dry_run_on_a_fresh_folder_lists_every_file_as_created_and_writes_nothing() {
    let dir = project(serde_json::json!({ "format": "prettier", "postGenerate": ["tsc"] }));
    let before = snapshot(dir.path());

    let report = run(dir.path(), true, false).unwrap();

    assert_eq!(snapshot(dir.path()), before, "a dry run writes nothing");
    assert!(report.dry_run);
    assert!(report.written.is_empty());
    let root = dir.path().join("specmint.config.json");
    let root = root.parent().unwrap();
    assert_eq!(
        statuses(&report, root),
        [
            ("gen/types.ts".to_string(), FileStatus::Created),
            ("gen/factories.ts".to_string(), FileStatus::Created),
        ]
    );
    let passes: Vec<(PassKind, &str, PassStatus)> = report
        .passes
        .iter()
        .map(|pass| (pass.kind, pass.name.as_str(), pass.status))
        .collect();
    assert_eq!(
        passes,
        [
            (PassKind::Format, "prettier", PassStatus::Skipped),
            (PassKind::PostGenerate, "tsc", PassStatus::Skipped),
        ]
    );
}

#[test]
fn a_dry_run_on_an_existing_folder_lists_changed_removed_and_unchanged_files() {
    let dir = project(serde_json::json!({}));
    run(dir.path(), false, false).unwrap();
    let gen_dir = dir.path().join("gen");
    std::fs::write(gen_dir.join("stale.ts"), "export {};\n").unwrap();
    std::fs::create_dir_all(gen_dir.join("old")).unwrap();
    std::fs::write(gen_dir.join("old/nested.ts"), "export {};\n").unwrap();
    std::fs::write(gen_dir.join(".gitkeep"), "").unwrap();
    let edited = std::fs::read_to_string(gen_dir.join("types.ts")).unwrap() + "// edited\n";
    std::fs::write(gen_dir.join("types.ts"), edited).unwrap();
    let before = snapshot(dir.path());

    let report = run(dir.path(), true, false).unwrap();

    assert_eq!(snapshot(dir.path()), before, "a dry run writes nothing");
    assert!(!report.skipped);
    assert_eq!(
        statuses(&report, dir.path()),
        [
            ("gen/types.ts".to_string(), FileStatus::Changed),
            ("gen/factories.ts".to_string(), FileStatus::Unchanged),
            ("gen/old/nested.ts".to_string(), FileStatus::Removed),
            ("gen/stale.ts".to_string(), FileStatus::Removed),
        ]
    );
    assert_eq!(
        report.change_lines(),
        [
            format!("changed {}", gen_dir.join("types.ts").display()),
            format!("removed {}", gen_dir.join("old/nested.ts").display()),
            format!("removed {}", gen_dir.join("stale.ts").display()),
        ]
    );
    assert_eq!(
        report.dry_run_summary(),
        "specmint: dry run, 0 created, 1 changed, 2 removed, 1 unchanged; nothing was written"
    );
}

#[test]
fn a_dry_run_after_an_unchanged_run_is_skipped_and_lists_every_file_unchanged() {
    let dir = project(serde_json::json!({}));
    run(dir.path(), false, false).unwrap();

    let report = run(dir.path(), true, false).unwrap();

    assert!(report.skipped && report.dry_run);
    assert!(report.written.is_empty());
    assert!(
        report
            .files
            .iter()
            .all(|change| change.status == FileStatus::Unchanged)
    );
}

#[test]
fn a_dry_run_after_a_spec_change_lists_the_changed_file() {
    let dir = project(serde_json::json!({}));
    run(dir.path(), false, false).unwrap();
    let spec = std::fs::read_to_string(dir.path().join("spec.yaml")).unwrap();
    std::fs::write(
        dir.path().join("spec.yaml"),
        spec.replace("name: limit", "name: maxItems"),
    )
    .unwrap();

    let report = run(dir.path(), true, false).unwrap();

    assert_eq!(
        statuses(&report, dir.path()),
        [
            ("gen/types.ts".to_string(), FileStatus::Changed),
            ("gen/factories.ts".to_string(), FileStatus::Unchanged),
        ]
    );
}

#[test]
fn a_hand_edited_output_is_generated_again_instead_of_skipped() {
    let dir = project(serde_json::json!({}));
    run(dir.path(), false, false).unwrap();
    let types = dir.path().join("gen/types.ts");
    let original = std::fs::read_to_string(&types).unwrap();
    std::fs::write(&types, "export {};\n").unwrap();

    let report = run(dir.path(), false, false).unwrap();

    assert!(!report.skipped);
    assert_eq!(std::fs::read_to_string(&types).unwrap(), original);
}

#[test]
fn the_json_report_carries_files_findings_and_passes_with_a_version() {
    let dir = project(serde_json::json!({}));
    let report = run(dir.path(), true, false).unwrap();

    let json: serde_json::Value = one_config_run(&report);

    assert_eq!(json["version"], 1);
    assert_eq!(json["status"], "ok");
    assert_eq!(json["dryRun"], true);
    assert_eq!(json["errors"], serde_json::json!([]));
    let config = &json["configs"][0];
    assert_eq!(config["name"], serde_json::Value::Null);
    assert_eq!(config["skipped"], false);
    assert_eq!(config["error"], serde_json::Value::Null);
    assert_eq!(config["files"][0]["status"], "created");
    assert!(
        config["files"][0]["path"]
            .as_str()
            .unwrap()
            .ends_with("types.ts")
    );
    for key in ["problems", "warnings", "notes", "passes"] {
        assert!(config[key].is_array(), "{key}");
    }
    let failed: serde_json::Value = serde_json::from_str(&run_json(
        false,
        &["pets: boom".to_string()],
        &[ConfigReport::failed(Some("pets"), "boom").json()],
    ))
    .unwrap();
    assert_eq!(failed["status"], "error");
    assert_eq!(failed["errors"][0], "pets: boom");
    assert_eq!(failed["configs"][0]["error"], "pets: boom");
}

#[test]
fn write_schema_cannot_be_combined_with_a_dry_run() {
    let dir = project(serde_json::json!({}));
    let err = generate(GenerateOptions {
        config: ConfigSource::Path(dir.path().join("specmint.config.json")),
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: None,
        force: false,
        write_schema: Some(dir.path().join("schema.yaml")),
        dry_run: true,
    })
    .unwrap_err();
    assert_eq!(
        err.to_string(),
        "config: --write-schema writes a file, so it can't be used with --dry-run"
    );
}

#[test]
fn an_unknown_formatter_or_linter_is_a_config_error_naming_the_allowed_values() {
    let dir = project(serde_json::json!({ "format": "rome" }));
    let err = run(dir.path(), false, false).unwrap_err().to_string();
    assert!(
        err.contains(
            r#"expected "auto", "prettier", "biome", "oxfmt", "bun" or false, got "rome""#
        ),
        "{err}"
    );

    write_config(dir.path(), serde_json::json!({ "lint": true }));
    let err = run(dir.path(), false, false).unwrap_err().to_string();
    assert!(
        err.contains(r#"expected "auto", "eslint", "biome", "oxlint", "bun" or false, got true"#),
        "{err}"
    );
}

#[cfg(unix)]
mod tools {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn fake_bin(dir: &Path, name: &str) {
        let bin = dir.join("node_modules/.bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = bin.join(name);
        let report = match name {
            "prettier" => "for f in gen/*.ts; do echo \"$f 1ms\"; done",
            _ => "true",
        };
        let check = match name {
            "eslint" => "*--format\\ json*) echo '[]'; exit 0;;",
            _ => "*gen/types.ts*) echo 'Checked 2 files on 2 files'; exit 0;;",
        };
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\ncase \"$*\" in {check} esac\necho \"{name} $*\" >> tools.log\n{report}\n"
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    const PRETTIER: &str = "prettier --ignore-unknown --write --ignore-path=.prettierignore gen\n";
    const OXFMT: &str = "oxfmt --no-ignore=vcs --no-error-on-unmatched-pattern gen\n";
    const BIOME_FORMAT: &str =
        "biome format --write --vcs-enabled=false --no-errors-on-unmatched gen\n";
    const BIOME_LINT: &str = "biome lint --fix --vcs-enabled=false --no-errors-on-unmatched gen\n";

    fn log(dir: &Path) -> String {
        std::fs::read_to_string(dir.join("tools.log")).unwrap_or_default()
    }

    #[test]
    fn a_named_formatter_and_linter_run_on_the_output_folder_from_the_project_root() {
        let dir = project(serde_json::json!({ "format": "prettier", "lint": "eslint" }));
        fake_bin(dir.path(), "prettier");
        fake_bin(dir.path(), "eslint");

        let report = run(dir.path(), false, false).unwrap();

        assert_eq!(
            log(dir.path()),
            "prettier --ignore-unknown --write --ignore-path=.prettierignore gen\neslint gen --fix --no-error-on-unmatched-pattern\n"
        );
        assert_eq!(
            report.pass_lines(),
            [
                "specmint: formatted with prettier",
                "specmint: linted with eslint"
            ]
        );
    }

    #[test]
    fn auto_picks_the_first_tool_the_project_uses_in_kubbs_order() {
        let dir = project(serde_json::json!({ "format": "auto", "lint": "auto" }));
        for tool in ["prettier", "biome", "oxfmt", "oxlint", "eslint"] {
            fake_bin(dir.path(), tool);
        }
        std::fs::write(dir.path().join(".prettierrc"), "{}").unwrap();
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"devDependencies":{"@biomejs/biome":"2.0.0","eslint":"9.0.0"}}"#,
        )
        .unwrap();

        let report = run(dir.path(), false, false).unwrap();

        assert_eq!(
            log(dir.path()),
            "biome format --write --vcs-enabled=false --no-errors-on-unmatched gen\nbiome lint --fix --vcs-enabled=false --no-errors-on-unmatched gen\n"
        );
        assert!(report.passes.iter().all(|pass| pass.detected));
        assert_eq!(
            report.pass_lines()[0],
            "specmint: formatted with biome (auto)"
        );
    }

    #[test]
    fn auto_reads_each_tools_config_files_and_package_json_keys() {
        for (file, contents, format, lint) in [
            (".oxfmtrc.json", "{}", OXFMT, ""),
            ("biome.jsonc", "{}", BIOME_FORMAT, BIOME_LINT),
            ("prettier.config.mjs", "", PRETTIER, ""),
            (".oxlintrc.json", "{}", "", "oxlint --fix --no-ignore gen\n"),
            (
                "eslint.config.js",
                "",
                "",
                "eslint gen --fix --no-error-on-unmatched-pattern\n",
            ),
            ("package.json", r#"{"prettier":{}}"#, PRETTIER, ""),
            (
                "package.json",
                r#"{"eslintConfig":{}}"#,
                "",
                "eslint gen --fix --no-error-on-unmatched-pattern\n",
            ),
        ] {
            let dir = project(serde_json::json!({ "format": "auto", "lint": "auto" }));
            for tool in ["prettier", "biome", "oxfmt", "oxlint", "eslint"] {
                fake_bin(dir.path(), tool);
            }
            std::fs::write(dir.path().join(file), contents).unwrap();

            run(dir.path(), false, false).unwrap();

            assert_eq!(
                log(dir.path()),
                format!("{format}{lint}"),
                "{file} {contents}"
            );
        }
    }

    #[test]
    fn auto_warns_when_the_project_uses_no_tool_or_has_not_installed_it() {
        let dir = project(serde_json::json!({ "format": "auto" }));
        let report = run(dir.path(), false, false).unwrap();
        assert_eq!(report.pass_lines(), ["specmint: output.format not run"]);
        assert_eq!(report.warnings.len(), 1);
        assert!(
            report.warnings[0].starts_with(
                r#"output.format is "auto" but the project uses none of oxfmt, biome, prettier"#
            ),
            "{}",
            report.warnings[0]
        );

        std::fs::write(
            dir.path().join("package.json"),
            r#"{"devDependencies":{"oxfmt":"0.1.0"}}"#,
        )
        .unwrap();
        let report = run(dir.path(), false, true).unwrap();
        assert!(
            report.warnings[0].starts_with(
                r#"output.format is "auto" and the project uses oxfmt, but no node_modules/.bin or PATH has it"#
            ),
            "{}",
            report.warnings[0]
        );
    }

    #[test]
    fn a_named_tool_that_is_not_installed_fails_the_run() {
        let dir = project(serde_json::json!({ "lint": "oxlint" }));
        let path = std::env::var_os("PATH");
        let err = run(dir.path(), false, false).unwrap_err().to_string();
        if which_in(path, "oxlint") {
            return;
        }
        assert!(
            err.starts_with(
                "output.lint: oxlint is not installed: there is no node_modules/.bin/oxlint in "
            ),
            "{err}"
        );
    }

    fn which_in(path: Option<std::ffi::OsString>, name: &str) -> bool {
        path.is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(name).is_file()))
    }

    #[test]
    fn post_generate_commands_run_in_order_from_the_project_root() {
        let dir = project(serde_json::json!({
            "postGenerate": [
                "sh -c \"echo first >> post.log\"",
                { "name": "second", "command": "sh -c 'echo second >> post.log'" }
            ]
        }));

        let report = run(dir.path(), false, false).unwrap();

        assert_eq!(
            std::fs::read_to_string(dir.path().join("post.log")).unwrap(),
            "first\nsecond\n"
        );
        assert_eq!(
            report.pass_lines(),
            [
                "specmint: ran sh -c \"echo first >> post.log\"",
                "specmint: ran second"
            ]
        );
    }

    #[test]
    fn a_failing_post_generate_command_fails_the_run_with_its_output_and_runs_again_next_time() {
        let dir = project(serde_json::json!({
            "postGenerate": ["sh -c \"echo out; echo broken >&2; exit 3\""]
        }));

        let err = run(dir.path(), false, false).unwrap_err().to_string();

        assert_eq!(
            err,
            "output.postGenerate: `sh -c \"echo out; echo broken >&2; exit 3\"` exited with code 3:\nout\nbroken"
        );
        let again = run(dir.path(), false, false).unwrap_err().to_string();
        assert_eq!(
            again, err,
            "a failed run is not recorded as done, so it is not skipped"
        );
    }

    #[test]
    fn a_post_generate_command_that_does_not_exist_fails_the_run() {
        let dir = project(serde_json::json!({ "postGenerate": ["specmint-no-such-tool --x"] }));
        let err = run(dir.path(), false, false).unwrap_err().to_string();
        assert!(
            err.starts_with(
                "output.postGenerate: `specmint-no-such-tool --x` exited with code 127:"
            ),
            "{err}"
        );
        assert!(err.contains("specmint-no-such-tool"), "{err}");
    }

    #[test]
    fn post_generate_commands_run_through_a_shell() {
        for command in ["echo a && false", "true | false"] {
            let dir = project(serde_json::json!({ "postGenerate": [command] }));
            let err = run(dir.path(), false, false).unwrap_err().to_string();
            assert!(
                err.starts_with(&format!(
                    "output.postGenerate: `{command}` exited with code 1"
                )),
                "{err}"
            );
        }

        let dir = project(serde_json::json!({
            "postGenerate": ["echo \"$HOME\" gen/*.ts > expanded.txt"]
        }));
        run(dir.path(), false, false).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("expanded.txt")).unwrap(),
            format!(
                "{} gen/factories.ts gen/types.ts\n",
                std::env::var("HOME").unwrap()
            )
        );
    }

    #[test]
    fn an_auto_formatter_installed_later_formats_on_the_next_run() {
        let dir = project(serde_json::json!({ "format": "auto" }));
        std::fs::write(dir.path().join(".prettierrc"), "{}").unwrap();
        let first = run(dir.path(), false, false).unwrap();
        assert_eq!(first.pass_lines(), ["specmint: output.format not run"]);
        assert_eq!(
            run(dir.path(), true, true).unwrap().pass_lines(),
            ["specmint: dry run, output.format not run"]
        );
        let again = run(dir.path(), false, false).unwrap();
        assert!(again.skipped);
        assert_eq!(again.warnings, first.warnings);

        fake_bin(dir.path(), "prettier");
        let installed = run(dir.path(), false, false).unwrap();

        assert!(!installed.skipped);
        assert_eq!(log(dir.path()), PRETTIER);
        assert!(run(dir.path(), false, false).unwrap().skipped);
    }

    #[test]
    fn a_tool_that_skips_generated_files_is_warned_about_and_runs_again_next_time() {
        let dir = project(serde_json::json!({ "format": "prettier" }));
        fake_bin(dir.path(), "prettier");
        let script = dir.path().join("node_modules/.bin/prettier");
        std::fs::write(&script, "#!/bin/sh\necho 'gen/types.ts 1ms'\n").unwrap();

        let report = run(dir.path(), false, false).unwrap();

        assert_eq!(
            report.warnings,
            [
                "output.format: prettier skipped 1 of 2 generated files, which are left as written (check its ignore settings): gen/factories.ts"
            ]
        );
        assert!(!run(dir.path(), false, false).unwrap().skipped);

        std::fs::write(&script, "#!/bin/sh\n").unwrap();
        let report = run(dir.path(), false, false).unwrap();
        assert_eq!(
            report.pass_lines(),
            ["specmint: prettier ran but skipped every generated file"]
        );
    }

    #[test]
    fn a_failed_pass_reports_the_files_findings_and_every_pass() {
        let dir = project(serde_json::json!({
            "format": "auto",
            "postGenerate": ["true", "false", "true"]
        }));

        let Err(specmint::Error::Pass { report, .. }) = run(dir.path(), false, false) else {
            panic!("the run fails in an output pass");
        };

        assert_eq!(report.written.len(), 2);
        assert_eq!(report.files.len(), 2);
        assert_eq!(report.warnings.len(), 1);
        assert_eq!(
            report
                .passes
                .iter()
                .map(|pass| pass.status)
                .collect::<Vec<_>>(),
            [
                PassStatus::Skipped,
                PassStatus::Ran,
                PassStatus::Failed,
                PassStatus::Skipped
            ]
        );
        let json: serde_json::Value = one_config_run(&report);
        assert_eq!(json["status"], "error");
        let config = &json["configs"][0];
        assert_eq!(config["files"][0]["path"], "gen/types.ts");
        assert_eq!(config["warnings"].as_array().unwrap().len(), 1);
        assert_eq!(config["passes"][2]["status"], "failed");
    }

    #[test]
    fn auto_warns_about_a_preferred_tool_it_passes_over_because_it_is_not_installed() {
        let dir = project(serde_json::json!({ "format": "auto" }));
        fake_bin(dir.path(), "prettier");
        std::fs::write(
            dir.path().join("package.json"),
            r#"{"devDependencies":{"oxfmt":"0.1.0","prettier":"3.0.0"}}"#,
        )
        .unwrap();
        if which_in(std::env::var_os("PATH"), "oxfmt") {
            return;
        }

        let report = run(dir.path(), false, false).unwrap();

        assert_eq!(
            report.warnings,
            [
                "output.format is \"auto\" and the project uses oxfmt, but no node_modules/.bin or PATH has it, so prettier is used instead"
            ]
        );
        assert_eq!(
            report.pass_lines(),
            ["specmint: formatted with prettier (auto)"]
        );
    }

    #[test]
    fn bun_passes_warn_once_that_skipped_files_cannot_be_detected() {
        let dir = project(serde_json::json!({ "format": "bun", "lint": "bun" }));
        fake_bin(dir.path(), "bun");

        let report = run(dir.path(), false, false).unwrap();

        assert_eq!(
            report.warnings,
            [
                "specmint cannot detect which generated files bun skips, so output.format and output.lint may have left some as written"
            ]
        );
    }

    #[test]
    fn what_a_successful_pass_prints_is_reported() {
        let dir = project(serde_json::json!({
            "lint": "eslint",
            "postGenerate": ["echo checked; echo careful >&2"]
        }));
        fake_bin(dir.path(), "eslint");
        let script = dir.path().join("node_modules/.bin/eslint");
        std::fs::write(
            &script,
            "#!/bin/sh\ncase \"$*\" in *json*) echo '[]';; *) echo '1 warning';; esac\n",
        )
        .unwrap();

        let report = run(dir.path(), false, false).unwrap();

        assert_eq!(
            report.pass_lines(),
            [
                "specmint: linted with eslint",
                "1 warning",
                "specmint: ran echo checked; echo careful >&2",
                "checked\ncareful"
            ]
        );
        let json: serde_json::Value = one_config_run(&report);
        let passes = &json["configs"][0]["passes"];
        assert_eq!(passes[0]["output"], "1 warning");
        assert_eq!(passes[1]["output"], "checked\ncareful");
    }

    #[test]
    fn a_dry_run_after_a_failed_pass_still_compares_with_what_the_run_wrote() {
        let dir = project(serde_json::json!({ "postGenerate": ["false"] }));
        run(dir.path(), false, false).unwrap_err();

        let report = run(dir.path(), true, false).unwrap();

        assert!(!report.skipped);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert!(
            report
                .files
                .iter()
                .all(|change| change.status == FileStatus::Unchanged)
        );
        let types = dir.path().join("gen/types.ts");
        std::fs::write(&types, "export {};\n").unwrap();
        let report = run(dir.path(), true, false).unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    }

    #[test]
    fn a_post_generate_command_that_removes_a_generated_file_does_not_fail_the_run() {
        let dir = project(serde_json::json!({ "postGenerate": ["rm gen/factories.ts"] }));
        run(dir.path(), false, false).unwrap();
        assert!(!run(dir.path(), false, false).unwrap().skipped);
    }

    #[test]
    fn a_dry_run_runs_no_formatter_linter_or_post_generate_command() {
        let dir = project(serde_json::json!({
            "format": "prettier",
            "lint": "auto",
            "postGenerate": ["sh -c \"echo ran >> post.log\""]
        }));
        fake_bin(dir.path(), "prettier");

        let report = run(dir.path(), true, false).unwrap();

        assert_eq!(log(dir.path()), "");
        assert!(!dir.path().join("post.log").exists());
        assert_eq!(
            report.pass_lines(),
            [
                "specmint: dry run, output.format not run",
                "specmint: dry run, output.lint not run",
                "specmint: dry run, output.postGenerate not run (`sh -c \"echo ran >> post.log\"`)"
            ]
        );
    }

    #[test]
    fn formatted_output_is_unchanged_in_the_next_dry_run() {
        let dir = project(serde_json::json!({ "format": "prettier" }));
        let bin = dir.path().join("node_modules/.bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = bin.join("prettier");
        std::fs::write(
            &script,
            "#!/bin/sh\nfor f in gen/*.ts; do echo '// formatted' >> \"$f\"; echo \"$f 1ms\"; done\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        run(dir.path(), false, false).unwrap();

        let report = run(dir.path(), true, true).unwrap();

        assert!(!report.skipped);
        assert!(
            report
                .files
                .iter()
                .all(|change| change.status == FileStatus::Unchanged),
            "{:?}",
            report.files
        );
    }
}

#[test]
fn a_dry_run_without_a_record_of_an_earlier_run_says_what_it_compared() {
    let dir = project(serde_json::json!({ "postGenerate": ["true"] }));
    std::fs::create_dir_all(dir.path().join("gen")).unwrap();
    std::fs::write(dir.path().join("gen/types.ts"), "export {};\n").unwrap();

    let report = run(dir.path(), true, false).unwrap();

    assert!(
        report
            .warnings
            .iter()
            .any(|warning| warning.starts_with("there is no record of an earlier run in ")),
        "{:?}",
        report.warnings
    );
}

#[test]
fn barrel_files_are_listed_by_dry_runs_skipped_runs_and_the_json_report() {
    let dir = project(serde_json::json!({ "barrel": { "type": "named" } }));
    let files = |report: &GenerateReport| {
        let mut files: Vec<(String, FileStatus)> = statuses(report, dir.path());
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files
    };
    let all = |status: FileStatus| {
        ["gen/factories.ts", "gen/index.ts", "gen/types.ts"]
            .map(|file| (file.to_string(), status))
            .to_vec()
    };

    let dry = run(dir.path(), true, false).unwrap();
    assert_eq!(files(&dry), all(FileStatus::Created));

    run(dir.path(), false, false).unwrap();
    let skipped = run(dir.path(), false, false).unwrap();
    assert!(skipped.skipped);
    assert_eq!(files(&skipped), all(FileStatus::Unchanged));
    assert_eq!(skipped.written.len(), 3);
    let json = one_config_run(&skipped);
    assert_eq!(json["configs"][0]["files"].as_array().unwrap().len(), 3);

    std::fs::write(dir.path().join("gen/index.ts"), "export {};\n").unwrap();
    assert!(!run(dir.path(), false, false).unwrap().skipped);
}

#[test]
fn a_hand_edited_file_that_only_the_record_knows_is_written_again() {
    let dir = project(serde_json::json!({}));
    let path = dir.path().join("specmint.config.json");
    let mut config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    config["plugins"] = serde_json::json!({ "ts": true, "client": true });
    std::fs::write(&path, config.to_string()).unwrap();
    let written = run(dir.path(), false, false).unwrap().written;
    let skipped = run(dir.path(), false, false).unwrap();
    assert!(skipped.skipped);
    let mut listed = skipped.written.clone();
    let mut expected = written.clone();
    listed.sort();
    expected.sort();
    assert_eq!(listed, expected);

    for file in &written {
        std::fs::write(file, "export {};\n").unwrap();
        assert!(
            !run(dir.path(), false, false).unwrap().skipped,
            "{}",
            file.display()
        );
    }
}
