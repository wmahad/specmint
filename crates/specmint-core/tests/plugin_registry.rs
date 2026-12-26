use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use tempfile::tempdir;

use specmint::Result;
use specmint::config::{Config, GenerateMode, PluginOutput};
use specmint::generate::{ConfigSource, GenerateOptions, generate};
use specmint::input::Input;
use specmint::plugin::{ActiveDependency, OutputFile, Plugin, PluginContext, PluginRegistry};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FakeOptions {
    file: Option<String>,
    #[serde(default)]
    standalone: bool,
    output: Option<PluginOutput>,
}

type RunLog = Arc<Mutex<Vec<&'static str>>>;

struct FakePlugin {
    name: &'static str,
    dependencies: &'static [&'static str],
    test_data: bool,
    log: RunLog,
}

impl FakePlugin {
    fn new(name: &'static str, log: &RunLog) -> Self {
        Self {
            name,
            dependencies: &[],
            test_data: false,
            log: Arc::clone(log),
        }
    }

    fn options(&self, config: &Config) -> Result<Option<FakeOptions>> {
        config.plugins.section(self.name)
    }

    fn file(&self, config: &Config) -> Result<String> {
        Ok(self
            .options(config)?
            .and_then(|o| o.file.or(o.output.map(|output| output.path)))
            .unwrap_or_else(|| format!("{}.ts", self.name)))
    }
}

impl Plugin for FakePlugin {
    fn name(&self) -> &'static str {
        self.name
    }

    fn dependencies(&self) -> &'static [&'static str] {
        self.dependencies
    }

    fn check_options(&self, config: &Config) -> Result<()> {
        self.options(config).map(|_| ())
    }

    fn writes_test_data(&self) -> bool {
        self.test_data
    }

    fn active_dependencies(&self, config: &Config) -> Result<Vec<ActiveDependency>> {
        if self.options(config)?.is_some_and(|o| o.standalone) {
            return Ok(Vec::new());
        }
        Ok(self
            .dependencies
            .iter()
            .map(|dep| ActiveDependency {
                plugin: dep,
                other_fix: Some(format!("set plugins.{}.standalone to true", self.name)),
            })
            .collect())
    }

    fn output_files(&self, config: &Config) -> Result<Vec<PathBuf>> {
        Ok(vec![PathBuf::from(self.file(config)?)])
    }

    fn generate(&self, ctx: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
        self.log.lock().unwrap().push(self.name);
        Ok(vec![OutputFile {
            relative_path: PathBuf::from(self.file(ctx.config)?),
            contents: format!("// {} for {} schemas\n", self.name, ctx.spec.schemas.len()),
        }])
    }
}

fn config(plugins_json: &str) -> Config {
    let plugins: serde_json::Value = serde_json::from_str(plugins_json).unwrap();
    Config::for_plugins(serde_json::json!({ "plugins": plugins })).unwrap()
}

fn names(
    registry: &PluginRegistry,
    config: &Config,
    mode: Option<GenerateMode>,
    filter: Option<&[String]>,
) -> Vec<&'static str> {
    registry
        .select(config, mode, filter)
        .unwrap()
        .names()
        .collect()
}

#[test]
fn a_plugin_is_on_when_its_section_is_true_or_options_and_off_when_false_or_missing() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![
        Box::new(FakePlugin::new("alpha", &log)),
        Box::new(FakePlugin::new("beta", &log)),
        Box::new(FakePlugin::new("gamma", &log)),
        Box::new(FakePlugin::new("delta", &log)),
    ])
    .unwrap();

    let cfg = config(r#"{ "alpha": {}, "beta": false, "gamma": true }"#);

    assert_eq!(names(&registry, &cfg, None, None), ["alpha", "gamma"]);
}

#[test]
fn a_selection_reports_the_output_files_of_its_plugins() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![
        Box::new(FakePlugin::new("alpha", &log)),
        Box::new(FakePlugin::new("beta", &log)),
    ])
    .unwrap();

    let cfg = config(r#"{ "alpha": { "file": "custom.ts" }, "beta": {} }"#);
    let selection = registry.select(&cfg, None, None).unwrap();

    assert_eq!(
        selection.output_files(&cfg).unwrap(),
        [PathBuf::from("custom.ts"), PathBuf::from("beta.ts")]
    );
}

#[test]
fn a_config_section_for_an_unknown_plugin_is_an_error() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![Box::new(FakePlugin::new("alpha", &log))]).unwrap();

    let cfg = config(r#"{ "alhpa": {} }"#);
    let err = registry.select(&cfg, None, None).err().unwrap().to_string();

    assert!(err.contains("unknown plugin `alhpa`"), "{err}");
    assert!(err.contains("alpha"), "{err}");
}

#[test]
fn a_plugin_that_cannot_parse_its_options_is_an_error_naming_the_plugin() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![Box::new(FakePlugin::new("alpha", &log))]).unwrap();

    let cfg = config(r#"{ "alpha": { "fiel": "x.ts" } }"#);
    let err = registry.select(&cfg, None, None).err().unwrap().to_string();

    assert!(err.contains("plugins.alpha"), "{err}");
    assert!(err.contains("fiel"), "{err}");
}

#[test]
fn the_plugin_filter_overrides_the_config_on_off_switches() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![
        Box::new(FakePlugin::new("alpha", &log)),
        Box::new(FakePlugin::new("beta", &log)),
    ])
    .unwrap();

    let cfg = config(r#"{ "alpha": {} }"#);
    let filter = vec!["beta".to_string()];

    assert_eq!(names(&registry, &cfg, None, Some(&filter)), ["beta"]);
}

#[test]
fn an_unknown_name_in_the_plugin_filter_is_an_error() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![Box::new(FakePlugin::new("alpha", &log))]).unwrap();

    let cfg = config("{}");
    let filter = vec!["omega".to_string()];
    let err = registry
        .select(&cfg, None, Some(&filter))
        .err()
        .unwrap()
        .to_string();

    assert!(err.contains("unknown plugin `omega`"), "{err}");
}

#[test]
fn types_mode_skips_plugins_that_write_test_data() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![
        Box::new(FakePlugin::new("alpha", &log)),
        Box::new(FakePlugin {
            test_data: true,
            ..FakePlugin::new("mocks", &log)
        }),
    ])
    .unwrap();

    let cfg = config(r#"{ "alpha": {}, "mocks": {} }"#);

    assert_eq!(
        names(&registry, &cfg, Some(GenerateMode::Types), None),
        ["alpha"]
    );
    assert_eq!(
        names(&registry, &cfg, Some(GenerateMode::Full), None),
        ["alpha", "mocks"]
    );
}

#[test]
fn plugins_run_after_the_plugins_they_depend_on() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![
        Box::new(FakePlugin {
            dependencies: &["base"],
            ..FakePlugin::new("dependent", &log)
        }),
        Box::new(FakePlugin::new("base", &log)),
    ])
    .unwrap();

    let cfg = config(r#"{ "dependent": {}, "base": {} }"#);

    assert_eq!(names(&registry, &cfg, None, None), ["base", "dependent"]);
}

#[test]
fn a_registry_rejects_unknown_dependencies_cycles_and_duplicate_names() {
    let log = RunLog::default();

    let unknown = PluginRegistry::new(vec![Box::new(FakePlugin {
        dependencies: &["missing"],
        ..FakePlugin::new("alpha", &log)
    })]);
    let err = unknown.err().unwrap().to_string();
    assert!(err.contains("unknown dependency `missing`"), "{err}");

    let cycle = PluginRegistry::new(vec![
        Box::new(FakePlugin {
            dependencies: &["beta"],
            ..FakePlugin::new("alpha", &log)
        }),
        Box::new(FakePlugin {
            dependencies: &["alpha"],
            ..FakePlugin::new("beta", &log)
        }),
    ]);
    let err = cycle.err().unwrap().to_string();
    assert!(
        err.contains("cyclic plugin dependencies: alpha, beta"),
        "{err}"
    );
    assert!(!err.contains("registry"), "{err}");

    let duplicate = PluginRegistry::new(vec![
        Box::new(FakePlugin::new("alpha", &log)),
        Box::new(FakePlugin::new("alpha", &log)),
    ]);
    let err = duplicate.err().unwrap().to_string();
    assert!(err.contains("registered twice"), "{err}");
}

#[test]
fn generate_runs_a_plugin_core_has_never_heard_of() {
    let dir = tempdir().unwrap();
    let out = dir.path().join("generated");
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.openapi.yaml");
    let config_json = serde_json::json!({
        "input": fixture,
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": out },
        "plugins": { "base": {}, "dependent": { "file": "nested/dependent.ts" } },
    });

    let log = RunLog::default();
    let report = generate(GenerateOptions {
        config: ConfigSource::Json {
            json: config_json.to_string(),
            path: dir.path().join("specmint.config.json"),
        },
        input: None,
        plugins: vec![
            Box::new(FakePlugin {
                dependencies: &["base"],
                ..FakePlugin::new("dependent", &log)
            }),
            Box::new(FakePlugin::new("base", &log)),
        ],
        mode: None,
        plugin_filter: None,
        force: true,
        write_schema: None,
        dry_run: false,
    })
    .unwrap();

    assert_eq!(*log.lock().unwrap(), ["base", "dependent"]);
    let dependent = std::fs::read_to_string(out.join("nested/dependent.ts")).unwrap();
    assert!(
        dependent.ends_with("*/\n// dependent for 5 schemas\n"),
        "{dependent}"
    );
    assert_eq!(
        report.written,
        [out.join("base.ts"), out.join("nested/dependent.ts")]
    );
}

#[test]
fn generate_fails_when_no_plugin_is_on() {
    let dir = tempdir().unwrap();
    let config_json = serde_json::json!({
        "input": dir.path().join("missing.yaml"),
        "output": { "path": dir.path().join("out") },
    });

    let log = RunLog::default();
    let err = generate(GenerateOptions {
        config: ConfigSource::Json {
            json: config_json.to_string(),
            path: dir.path().join("specmint.config.json"),
        },
        input: None,
        plugins: vec![Box::new(FakePlugin::new("alpha", &log))],
        mode: None,
        plugin_filter: None,
        force: true,
        write_schema: None,
        dry_run: false,
    })
    .err()
    .unwrap()
    .to_string();

    assert!(err.contains("no plugins are on"), "{err}");
}

#[test]
fn core_writes_each_plugins_banner_or_the_global_one_above_its_content() {
    let dir = tempdir().unwrap();
    let out = dir.path().join("generated");
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.openapi.yaml");
    let config_json = serde_json::json!({
        "input": fixture,
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": out, "banner": "// my banner\n// line two\n\n" },
        "plugins": {
            "alpha": {},
            "beta": { "output": { "path": "beta.ts", "banner": "// beta's own banner" } }
        },
    });

    let log = RunLog::default();
    generate(GenerateOptions {
        config: ConfigSource::Json {
            json: config_json.to_string(),
            path: dir.path().join("specmint.config.json"),
        },
        input: None,
        plugins: vec![
            Box::new(FakePlugin::new("alpha", &log)),
            Box::new(FakePlugin::new("beta", &log)),
        ],
        mode: None,
        plugin_filter: None,
        force: true,
        write_schema: None,
        dry_run: false,
    })
    .unwrap();

    assert_eq!(
        std::fs::read_to_string(out.join("alpha.ts")).unwrap(),
        "// my banner\n// line two\n// alpha for 5 schemas\n"
    );
    assert_eq!(
        std::fs::read_to_string(out.join("beta.ts")).unwrap(),
        "// beta's own banner\n// beta for 5 schemas\n"
    );
}

fn dependent_and_base(log: &RunLog) -> PluginRegistry {
    PluginRegistry::new(vec![
        Box::new(FakePlugin::new("base", log)),
        Box::new(FakePlugin {
            dependencies: &["base"],
            ..FakePlugin::new("dependent", log)
        }),
    ])
    .unwrap()
}

#[test]
fn a_plugin_whose_dependency_is_off_stops_the_run_and_names_the_fix() {
    let log = RunLog::default();
    let registry = dependent_and_base(&log);

    let cfg = config(r#"{ "dependent": {} }"#);
    let err = registry.select(&cfg, None, None).err().unwrap().to_string();

    assert_eq!(
        err,
        "plugin[dependent]: needs the `base` plugin, which is off. \
         Switch on `base`, or set plugins.dependent.standalone to true."
    );
}

#[test]
fn a_dependency_without_another_fix_only_suggests_switching_it_on() {
    struct Plain;
    impl Plugin for Plain {
        fn name(&self) -> &'static str {
            "plain"
        }
        fn dependencies(&self) -> &'static [&'static str] {
            &["base"]
        }
        fn output_files(&self, _: &Config) -> Result<Vec<PathBuf>> {
            Ok(vec![])
        }
        fn generate(&self, _: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
            Ok(vec![])
        }
    }
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![
        Box::new(FakePlugin::new("base", &log)),
        Box::new(Plain),
    ])
    .unwrap();

    let err = registry
        .select(&config(r#"{ "plain": true }"#), None, None)
        .err()
        .unwrap()
        .to_string();

    assert_eq!(
        err,
        "plugin[plain]: needs the `base` plugin, which is off. Switch on `base`."
    );
}

#[test]
fn a_dependency_that_options_drop_lets_the_plugin_run_alone() {
    let log = RunLog::default();
    let registry = dependent_and_base(&log);

    let cfg = config(r#"{ "dependent": { "standalone": true } }"#);

    assert_eq!(names(&registry, &cfg, None, None), ["dependent"]);
}

#[test]
fn specmint_never_switches_on_a_dependency_itself() {
    let log = RunLog::default();
    let registry = dependent_and_base(&log);

    let cfg = config(r#"{ "base": {}, "dependent": {} }"#);
    let filter = vec!["dependent".to_string()];
    let err = registry
        .select(&cfg, None, Some(&filter))
        .err()
        .unwrap()
        .to_string();

    assert_eq!(
        err,
        "plugin[dependent]: needs the `base` plugin, which is not in --plugins. \
         Add `base` to --plugins, or set plugins.dependent.standalone to true."
    );
}

#[test]
fn types_mode_switching_off_a_dependency_stops_the_run() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![
        Box::new(FakePlugin {
            test_data: true,
            ..FakePlugin::new("mocks", &log)
        }),
        Box::new(FakePlugin {
            dependencies: &["mocks"],
            ..FakePlugin::new("dependent", &log)
        }),
    ])
    .unwrap();

    let cfg = config(r#"{ "mocks": {}, "dependent": {} }"#);
    let err = registry
        .select(&cfg, Some(GenerateMode::Types), None)
        .err()
        .unwrap()
        .to_string();

    assert_eq!(
        err,
        "plugin[dependent]: needs the `mocks` plugin, which --mode types skips. \
         Run without --mode types, or set plugins.dependent.standalone to true."
    );
}

#[test]
fn an_active_dependency_must_be_a_declared_dependency() {
    struct Sneaky;
    impl Plugin for Sneaky {
        fn name(&self) -> &'static str {
            "sneaky"
        }
        fn active_dependencies(&self, _: &Config) -> Result<Vec<ActiveDependency>> {
            Ok(vec![ActiveDependency {
                plugin: "base",
                other_fix: None,
            }])
        }
        fn output_files(&self, _: &Config) -> Result<Vec<PathBuf>> {
            Ok(vec![])
        }
        fn generate(&self, _: &PluginContext<'_>) -> Result<Vec<OutputFile>> {
            Ok(vec![])
        }
    }
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![
        Box::new(FakePlugin::new("base", &log)),
        Box::new(Sneaky),
    ])
    .unwrap();

    let err = registry
        .select(&config(r#"{ "base": {}, "sneaky": true }"#), None, None)
        .err()
        .unwrap()
        .to_string();
    assert!(
        err.contains("depends on `base` with this config, but `base` is not in its dependencies()"),
        "an active dependency outside dependencies() would not be ordered before the plugin, so it is a plugin bug, not a config problem: {err}"
    );
}

#[test]
fn plugins_keep_registration_order_unless_a_dependency_forces_a_move() {
    let log = RunLog::default();
    let registry = PluginRegistry::new(vec![
        Box::new(FakePlugin::new("a", &log)),
        Box::new(FakePlugin {
            dependencies: &["d"],
            ..FakePlugin::new("b", &log)
        }),
        Box::new(FakePlugin {
            dependencies: &["a"],
            ..FakePlugin::new("c", &log)
        }),
        Box::new(FakePlugin::new("d", &log)),
        Box::new(FakePlugin::new("e", &log)),
    ])
    .unwrap();

    assert_eq!(
        registry.names().collect::<Vec<_>>(),
        ["a", "c", "d", "b", "e"]
    );
}

#[test]
fn the_input_argument_replaces_the_configs_input() {
    let dir = tempdir().unwrap();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.openapi.yaml");
    let config_json = serde_json::json!({
        "input": dir.path().join("missing.yaml"),
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": dir.path().join("out") },
        "plugins": { "alpha": {} },
    });
    let log = RunLog::default();
    let run = |input: Option<&str>| {
        generate(GenerateOptions {
            config: ConfigSource::Json {
                json: config_json.to_string(),
                path: dir.path().join("specmint.config.json"),
            },
            input: input.map(String::from),
            plugins: vec![Box::new(FakePlugin::new("alpha", &log))],
            mode: None,
            plugin_filter: None,
            force: true,
            write_schema: None,
            dry_run: false,
        })
    };

    assert!(run(None).is_err(), "the config's input does not exist");
    let report = run(Some(fixture.to_str().unwrap())).unwrap();
    assert_eq!(report.written, [dir.path().join("out/alpha.ts")]);
    assert_eq!(
        run(Some("  ")).err().unwrap().to_string(),
        "config: the input argument must not be empty"
    );
}

fn write_relative_config_in(
    dir: &std::path::Path,
    folder: &str,
    extra: serde_json::Value,
) -> PathBuf {
    let mut config = serde_json::json!({
        "input": "spec.yaml",
        "cache": { "dir": ".cache" },
        "output": { "path": "gen" },
        "plugins": { "alpha": {} },
    });
    config
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let path = dir.join(folder).join("specmint.config.json");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, config.to_string()).unwrap();
    path
}

fn write_relative_config(dir: &std::path::Path, extra: serde_json::Value) -> PathBuf {
    write_relative_config_in(dir, "app", extra)
}

fn generate_from(config_path: PathBuf) -> specmint::Result<specmint::generate::GenerateReport> {
    let log = RunLog::default();
    generate(GenerateOptions {
        config: ConfigSource::Path(config_path),
        input: None,
        plugins: vec![Box::new(FakePlugin::new("alpha", &log))],
        mode: None,
        plugin_filter: None,
        force: true,
        write_schema: None,
        dry_run: false,
    })
}

fn copy_spec_to(path: PathBuf) {
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.openapi.yaml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::copy(fixture, path).unwrap();
}

#[test]
fn relative_paths_in_a_config_resolve_from_the_configs_folder() {
    let dir = tempdir().unwrap();
    let config_path = write_relative_config(dir.path(), serde_json::json!({}));
    copy_spec_to(dir.path().join("app/spec.yaml"));

    let report = generate_from(config_path).unwrap();

    assert_eq!(report.written, [dir.path().join("app/gen/alpha.ts")]);
    assert!(dir.path().join("app/.cache").exists());
}

#[test]
fn a_config_in_a_configs_or_dot_config_folder_resolves_from_that_folders_parent() {
    for folder in ["configs", ".config"] {
        let dir = tempdir().unwrap();
        let config_path = write_relative_config_in(dir.path(), folder, serde_json::json!({}));
        copy_spec_to(dir.path().join("spec.yaml"));

        let report = generate_from(config_path).unwrap();

        assert_eq!(
            report.written,
            [dir.path().join("gen/alpha.ts")],
            "{folder}"
        );
    }
}

#[test]
fn root_replaces_the_configs_folder_as_the_base_for_relative_paths() {
    let dir = tempdir().unwrap();
    let config_path = write_relative_config(dir.path(), serde_json::json!({ "root": "../app" }));
    copy_spec_to(dir.path().join("app/spec.yaml"));

    let report = generate_from(config_path).unwrap();

    assert!(
        dir.path().join("app/gen/alpha.ts").exists(),
        "{:?}",
        report.written
    );
}

#[test]
fn an_absolute_root_is_used_as_it_is() {
    let dir = tempdir().unwrap();
    let other = dir.path().join("other");
    let config_path = write_relative_config(dir.path(), serde_json::json!({ "root": other }));
    copy_spec_to(other.join("spec.yaml"));

    let report = generate_from(config_path).unwrap();

    assert_eq!(report.written, [other.join("gen/alpha.ts")]);
}

#[test]
fn url_inputs_and_absolute_paths_are_not_resolved_against_the_config() {
    let mut config = Config::from_json_str(
        &serde_json::json!({
            "input": "https://example.com/openapi.json",
            "output": { "path": "/abs/out" },
            "cache": { "dir": "/abs/cache" },
        })
        .to_string(),
    )
    .unwrap();

    config.resolve_paths(std::path::Path::new("/settings"));

    assert_eq!(
        config.input,
        Input::Url("https://example.com/openapi.json".into())
    );
    assert_eq!(config.output.path, PathBuf::from("/abs/out"));
    assert_eq!(config.cache.dir, PathBuf::from("/abs/cache"));
}
