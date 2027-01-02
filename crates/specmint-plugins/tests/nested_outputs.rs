use std::collections::BTreeMap;
use std::path::PathBuf;

use serde_json::{Value, json};
use specmint::testing::{PETSTORE, config, emitted, spec, written_files};

const RECURSIVE: &str = r##"openapi: 3.0.3
info: { title: nested, version: "1" }
paths:
  /tree:
    get:
      operationId: getTree
      responses: { "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Tree" } } } } }
components:
  schemas:
    Tree: { oneOf: [{ type: string }, { type: array, items: { $ref: "#/components/schemas/Tree" } }] }
"##;

#[test]
fn files_in_different_folders_import_each_other_by_their_real_place() {
    let plugins = specmint_plugins::builtin();
    let plugins: Vec<&dyn specmint::plugin::Plugin> =
        plugins.iter().map(|plugin| plugin.as_ref()).collect();
    let run = |yaml: &str| {
        let config = config(json!({ "plugins": {
            "ts": { "output": { "path": "a/b/types.ts" } },
            "faker": { "output": { "path": "f/x/factories.ts" } },
            "msw": { "output": { "path": "deep/er/handlers.ts" }, "parser": "faker" },
            "zod": { "output": { "path": "a/zod.ts" } },
            "swr": { "output": { "path": "swr" } },
        } }));
        emitted(&plugins, &spec(yaml), &config, true).unwrap().files
    };
    let contents = |yaml: &str, path: &str| {
        run(yaml)
            .into_iter()
            .find(|file| file.relative_path == std::path::Path::new(path))
            .unwrap()
            .contents
    };
    for (yaml, file, import) in [
        (PETSTORE, "f/x/factories.ts", "from '../../a/b/types"),
        (PETSTORE, "deep/er/handlers.ts", "from '../../a/b/types"),
        (PETSTORE, "deep/er/handlers.ts", "from '../../f/x/factories"),
        (RECURSIVE, "a/zod.ts", "from './b/types"),
    ] {
        let contents = contents(yaml, file);
        assert!(contents.contains(import), "{file}: {import}\n{contents}");
    }
}

const FOLDER: &str = "/repo/gen";

fn written(plugins: Value, barrel: Value) -> BTreeMap<String, String> {
    let all = specmint_plugins::builtin();
    let all: Vec<&dyn specmint::plugin::Plugin> =
        all.iter().map(|plugin| plugin.as_ref()).collect();
    let mut config = config(json!({ "plugins": plugins }));
    config.output.path = PathBuf::from(FOLDER);
    config.output.barrel = serde_json::from_value(barrel).unwrap();
    written_files(&all, &spec(RECURSIVE), &config)
        .into_iter()
        .map(|(path, contents)| {
            (
                specmint::write::from_output(&config.output, &path),
                contents,
            )
        })
        .collect()
}

fn with_paths(paths: &[(&str, &str)], place: impl Fn(&str) -> String) -> Value {
    let mut plugins = json!({
        "ts": true, "faker": true, "zod": true, "msw": { "parser": "faker" },
        "client": true, "reactQuery": { "hooks": true },
        "swr": { "output": { "path": "swr" } },
    });
    for (plugin, path) in paths {
        if !plugins[plugin].is_object() {
            plugins[plugin] = json!({});
        }
        plugins[plugin]["output"] = json!({ "path": place(path) });
    }
    plugins
}

#[test]
fn an_absolute_output_path_writes_what_its_relative_one_writes() {
    for paths in [
        &[("ts", "a/types.ts")][..],
        &[("faker", "f/factories.ts")],
        &[("zod", "z/zod.ts")],
        &[("msw", "m/handlers.ts")],
        &[("client", "api")],
        &[("client", "")],
        &[("reactQuery", "rq/hooks")],
        &[("swr", "swr/hooks")],
        &[
            ("ts", "a/types.ts"),
            ("faker", "a/b/factories.ts"),
            ("client", "api"),
            ("reactQuery", "rq"),
        ],
    ] {
        for barrel in [
            json!(false),
            json!({ "type": "named" }),
            json!({ "type": "all" }),
        ] {
            assert_eq!(
                written(
                    with_paths(paths, |path| format!("{FOLDER}/{path}")),
                    barrel.clone()
                ),
                written(with_paths(paths, str::to_string), barrel),
                "{paths:?}"
            );
        }
    }
}

#[test]
fn an_absolute_output_path_outside_the_output_folder_writes_the_same_imports_and_barrel() {
    let paths = [
        ("ts", "shared/types.ts"),
        ("client", "api"),
        ("reactQuery", "rq"),
        ("swr", "swr"),
    ];
    for barrel in [json!(false), json!({ "type": "named" })] {
        let absolute = written(
            with_paths(&paths, |path| format!("/repo/{path}")),
            barrel.clone(),
        );
        let relative: BTreeMap<String, String> =
            written(with_paths(&paths, |path| format!("../{path}")), barrel)
                .into_iter()
                .map(|(path, contents)| match path.strip_prefix("../") {
                    Some(outside) => (format!("/repo/{outside}"), contents),
                    None => (path, contents),
                })
                .collect();
        assert_eq!(absolute, relative);
        assert!(absolute.contains_key("/repo/api/index.ts"));
    }
}

#[test]
fn a_plugin_that_writes_one_file_takes_only_a_ts_or_mts_path() {
    let plugins = specmint_plugins::builtin();
    for name in ["ts", "zod", "faker", "msw"] {
        let plugin = plugins.iter().find(|plugin| plugin.name() == name).unwrap();
        for path in ["a/types.ts", "types.mts", "/repo/gen/types.mts"] {
            let config = config(json!({ "plugins": { name: { "output": { "path": path } } } }));
            assert!(plugin.check_options(&config).is_ok(), "{name}: {path}");
        }
        for path in ["a/types", "types.cts", "/repo/gen/types.js"] {
            let config = config(json!({ "plugins": { name: { "output": { "path": path } } } }));
            let error = plugin.check_options(&config).unwrap_err().to_string();
            assert!(
                error.contains(&format!("plugins.{name}.output.path is one file"))
                    && error.contains(&format!("`{path}`")),
                "{error}"
            );
        }
    }
}

#[test]
fn two_plugins_writing_one_file_are_an_error_however_each_path_is_written() {
    let registry = specmint::plugin::PluginRegistry::new(specmint_plugins::builtin()).unwrap();
    for (first, second) in [("faker", "msw"), ("ts", "faker"), ("ts", "zod")] {
        for (one, other) in [
            ("same.ts", "same.ts"),
            ("same.ts", "/repo/gen/same.ts"),
            ("/repo/gen/same.ts", "./a/../same.ts"),
            ("/repo/gen/same.ts", "/repo/gen/same.ts"),
            ("../same.ts", "/repo/same.ts"),
        ] {
            let mut plugins = json!({ "ts": true, "faker": true });
            plugins[first] = json!({ "output": { "path": one } });
            plugins[second] = json!({ "output": { "path": other } });
            let mut config = config(json!({ "plugins": plugins }));
            config.output.path = PathBuf::from(FOLDER);
            let error = registry
                .select(&config, None, None)
                .err()
                .unwrap_or_else(|| panic!("{first} at {one}, {second} at {other}"))
                .to_string();
            assert!(
                error.contains(&format!("plugins.{first} and plugins.{second} both write")),
                "{error}"
            );
        }
    }
}

#[test]
fn a_file_in_another_plugins_folder_that_it_also_writes_is_an_error() {
    let all = specmint_plugins::builtin();
    let all: Vec<&dyn specmint::plugin::Plugin> =
        all.iter().map(|plugin| plugin.as_ref()).collect();
    for path in ["api/getTree.ts", "/repo/gen/api/getTree.ts"] {
        let mut config = config(json!({ "plugins": {
            "ts": true,
            "faker": { "output": { "path": path } },
            "client": { "output": { "path": "api" } },
        } }));
        config.output.path = PathBuf::from(FOLDER);
        let error = emitted(&all, &spec(RECURSIVE), &config, true)
            .err()
            .unwrap()
            .to_string();
        assert!(
            error.contains("plugins.faker and plugins.client both write api/getTree.ts"),
            "{error}"
        );
    }
}

fn hook_plugins_error(react_query: Value, swr: Value) -> Option<String> {
    let registry = specmint::plugin::PluginRegistry::new(specmint_plugins::builtin()).unwrap();
    let mut config = config(json!({ "plugins": {
        "ts": true, "client": true, "reactQuery": react_query, "swr": swr,
    } }));
    config.output.path = PathBuf::from(FOLDER);
    registry
        .select(&config, None, None)
        .err()
        .map(|error| error.to_string())
}

#[test]
fn two_hook_plugins_in_one_folder_are_an_error_however_each_path_is_written() {
    let at = |path: &str| json!({ "output": { "path": path } });
    let no_barrel = json!({ "output": { "path": "hooks", "barrel": false } });
    for (react_query, swr, folder, moved) in [
        (json!(true), json!(true), "hooks", "swr"),
        (no_barrel.clone(), json!(true), "hooks", "swr"),
        (no_barrel.clone(), no_barrel, "hooks", "swr"),
        (
            json!({ "mutation": false }),
            json!({ "query": false }),
            "hooks",
            "swr",
        ),
        (json!(true), at("./hooks"), "hooks", "swr"),
        (at("hooks/"), at("a/../hooks"), "hooks", "swr"),
        (at("/repo/gen/hooks"), json!(true), "hooks", "swr"),
        (at("../shared"), at("/repo/shared"), "/repo/shared", "swr"),
        (at("swr"), at("swr"), "swr", "reactQuery"),
        (at(""), at("."), FOLDER, "swr"),
    ] {
        assert_eq!(
            hook_plugins_error(react_query, swr).unwrap(),
            format!(
                "config: plugins.reactQuery and plugins.swr both write to `{folder}`. Give one its own folder, such as `{moved}: {{ output: {{ path: \"{moved}\" }} }}`."
            )
        );
    }
}

#[test]
fn hook_plugins_in_folders_of_their_own_are_fine() {
    for path in ["swr", "hooks/swr", "../hooks", "/repo/hooks"] {
        let swr = json!({ "output": { "path": path } });
        assert_eq!(hook_plugins_error(json!(true), swr), None, "{path}");
    }
}

#[test]
fn an_all_barrel_outside_the_output_folder_lists_the_client_runtime() {
    let all = specmint_plugins::builtin();
    let all: Vec<&dyn specmint::plugin::Plugin> = all
        .iter()
        .map(|plugin| plugin.as_ref())
        .filter(|plugin| plugin.name() != "swr")
        .collect();
    for path in ["../api", "/repo/api"] {
        let mut config = config(json!({ "plugins": {
            "ts": true,
            "client": { "output": { "path": path, "barrel": { "type": "all" } } },
        } }));
        config.output.path = PathBuf::from(FOLDER);
        config.output.barrel = serde_json::from_value(json!({ "type": "named" })).unwrap();
        let emitted = emitted(&all, &spec(RECURSIVE), &config, true).unwrap();
        assert_eq!(emitted.warnings, Vec::<String>::new(), "{path}");
        let contents = |name: &str| {
            let file = emitted
                .files
                .iter()
                .find(|file| file.relative_path == std::path::Path::new(name));
            &file.unwrap_or_else(|| panic!("{name}")).contents
        };
        let client = contents(&format!("{path}/index.ts"));
        assert!(
            client.contains("export * from '../gen/.specmint/client';"),
            "{client}"
        );
        let root = contents("index.ts");
        assert!(
            root.contains("getTree, ") && root.contains("from '../api/index';"),
            "{root}"
        );
    }
}

#[test]
fn two_plugins_writing_paths_that_differ_only_in_case_are_an_error() {
    let registry = specmint::plugin::PluginRegistry::new(specmint_plugins::builtin()).unwrap();
    for path in ["mocks.ts", "/repo/gen/mocks.ts", "../GEN/mocks.ts"] {
        let mut config = config(json!({ "plugins": {
            "ts": true,
            "faker": { "output": { "path": "Mocks.ts" } },
            "zod": { "output": { "path": path } },
        } }));
        config.output.path = PathBuf::from(FOLDER);
        let error = registry.select(&config, None, None).err().unwrap();
        let error = error.to_string();
        assert!(error.contains("plugins.faker writes Mocks.ts"), "{error}");
        assert!(error.contains("plugins.zod writes "), "{error}");
        assert!(error.contains("mocks.ts, which are one file"), "{error}");
    }
}

#[test]
fn a_file_in_a_folder_that_differs_only_in_case_from_another_plugins_is_an_error() {
    let all = specmint_plugins::builtin();
    let all: Vec<&dyn specmint::plugin::Plugin> =
        all.iter().map(|plugin| plugin.as_ref()).collect();
    for (path, message) in [
        (
            "Api/getTree.ts",
            "plugins.faker writes Api/getTree.ts and plugins.client writes api/getTree.ts",
        ),
        (
            "Api/Index.ts",
            "faker writes Api/Index.ts, which the client barrel also writes as api/index.ts, one file where case is ignored",
        ),
    ] {
        let mut config = config(json!({ "plugins": {
            "ts": true,
            "faker": { "output": { "path": path } },
            "client": { "output": { "path": "api" } },
        } }));
        config.output.path = PathBuf::from(FOLDER);
        let emitted = emitted(&all, &spec(RECURSIVE), &config, true);
        let error = emitted.err().unwrap().to_string();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn the_case_of_an_output_path_is_kept() {
    let files = written(
        json!({
            "ts": { "output": { "path": "Models/Types.ts" } },
            "faker": { "output": { "path": "Mocks.ts" } },
            "swr": { "output": { "path": "swr" } },
        }),
        json!(false),
    );
    assert!(files.contains_key("Models/Types.ts"));
    assert!(files["Mocks.ts"].contains("from './Models/Types'"));
}
