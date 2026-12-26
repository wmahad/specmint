use serde_json::json;
use specmint::testing::{PETSTORE, config, emitted, spec};

#[test]
fn files_in_different_folders_import_each_other_by_their_real_place() {
    let plugins = specmint_plugins::builtin();
    let plugins: Vec<&dyn specmint::plugin::Plugin> =
        plugins.iter().map(|plugin| plugin.as_ref()).collect();
    let recursive = r##"openapi: 3.0.3
info: { title: nested, version: "1" }
paths: {}
components:
  schemas:
    Tree: { oneOf: [{ type: string }, { type: array, items: { $ref: "#/components/schemas/Tree" } }] }
"##;
    let run = |yaml: &str| {
        let config = config(json!({ "plugins": {
            "ts": { "output": { "path": "a/b/types.ts" } },
            "faker": { "output": { "path": "f/x/factories.ts" } },
            "msw": { "output": { "path": "deep/er/handlers.ts" }, "parser": "faker" },
            "zod": { "output": { "path": "a/zod.ts" } },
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
        (recursive, "a/zod.ts", "from './b/types"),
    ] {
        let contents = contents(yaml, file);
        assert!(contents.contains(import), "{file}: {import}\n{contents}");
    }
}
