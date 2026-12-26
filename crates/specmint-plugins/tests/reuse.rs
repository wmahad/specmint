use std::path::PathBuf;

use tempfile::{TempDir, tempdir};

use specmint::adapter::SpecNote;
use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, generate};

const PET: &str = r##"
      type: object
      required: [name]
      properties:
        name: { type: string, minLength: 1 }
        born: { type: string, format: date-time }
        owner: { $ref: "#/components/schemas/Owner" }
"##;

fn spec(body: &str, response: &str) -> String {
    spec_with(body, response, PET)
}

fn spec_with(body: &str, response: &str, component: &str) -> String {
    let indent = |schema: &str, by: usize| {
        schema
            .trim_matches('\n')
            .lines()
            .map(|line| format!("{}{}\n", " ".repeat(by), line.trim_start_matches("      ")))
            .collect::<String>()
    };
    format!(
        r##"openapi: 3.0.3
info: {{ title: reuse, version: "1" }}
paths:
  /pets:
    post:
      operationId: listPets
      requestBody:
        required: true
        content:
          application/json:
            schema:
{body}      responses:
        "200":
          description: ok
          content:
            application/json:
              schema:
{response}components:
  schemas:
    Owner: {{ type: object, properties: {{ name: {{ type: string }} }} }}
    ListPetsBody:
{component}    ListPetsResponse:
{component}"##,
        body = indent(body, 14),
        response = indent(response, 16),
        component = indent(component, 6),
    )
}

struct Run {
    dir: TempDir,
    result: specmint::Result<GenerateReport>,
}

impl Run {
    fn file(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join("gen").join(name)).unwrap()
    }

    fn report(&self) -> &GenerateReport {
        self.result.as_ref().unwrap()
    }
}

fn run(spec: &str, validate: serde_json::Value) -> Run {
    let dir = tempdir().unwrap();
    let input: PathBuf = dir.path().join("spec.yaml");
    std::fs::write(&input, spec).unwrap();
    let config = serde_json::json!({
        "input": input,
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": dir.path().join("gen") },
        "adapter": { "validate": validate },
        "plugins": { "ts": true, "faker": true, "msw": { "parser": "faker" }, "zod": true, "client": true }
    });
    let config_path = dir.path().join("specmint.config.json");
    std::fs::write(&config_path, config.to_string()).unwrap();
    let result = generate(GenerateOptions {
        config: ConfigSource::Path(config_path),
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: None,
        force: true,
        write_schema: None,
        dry_run: false,
    });
    Run { dir, result }
}

fn reuse_note(part: &str, component: &str) -> SpecNote {
    SpecNote {
        message: format!("the {part} of listPets reuses {component} (same schema)"),
        location: "paths[\"/pets\"].post".into(),
    }
}

fn assert_reused(run: &Run) {
    let report = run.report();
    assert_eq!(report.problems, vec![]);
    assert_eq!(
        report.notes,
        vec![
            reuse_note("request body", "ListPetsBody"),
            reuse_note("200 response", "ListPetsResponse"),
        ]
    );
    for file in ["types.ts", "zod.ts", "factories.ts", "handlers.ts"] {
        let contents = run.file(file);
        assert!(!contents.contains("_2"), "{file}:\n{contents}");
    }
    let types = run.file("types.ts");
    assert_eq!(types.matches("type ListPetsBody = ").count(), 1, "{types}");
    assert_eq!(
        types.matches("type ListPetsResponse = ").count(),
        1,
        "{types}"
    );
    assert!(
        types.contains("type ListPetsStatus200 = ListPetsResponse;"),
        "{types}"
    );
}

#[test]
fn an_identical_inline_schema_reuses_the_component() {
    assert_reused(&run(&spec(PET, PET), serde_json::json!("strict")));
}

#[test]
fn docs_and_key_order_do_not_make_schemas_differ() {
    let reordered = r##"
      title: Another pet
      description: documented differently
      externalDocs: { url: "https://example.com" }
      properties:
        owner: { $ref: "#/components/schemas/Owner" }
        born: { format: date-time, type: string, description: when }
        name: { minLength: 1, type: string }
      required: [name]
      type: object
"##;
    assert_reused(&run(
        &spec(reordered, reordered),
        serde_json::json!("strict"),
    ));
}

#[test]
fn a_ref_to_the_component_of_the_same_name_reuses_it() {
    let run = run(
        &spec(
            r##"$ref: "#/components/schemas/ListPetsBody""##,
            r##"$ref: "#/components/schemas/ListPetsResponse""##,
        ),
        serde_json::json!("strict"),
    );
    assert_eq!(run.report().problems, vec![]);
    assert!(!run.file("types.ts").contains("_2"));
}

#[test]
fn a_schema_that_differs_is_a_collision() {
    let differences = [
        PET.replace("required: [name]", "required: [name, born]"),
        PET.replace("minLength: 1 }", "minLength: 1, example: Rex }"),
        PET.replace("minLength: 1 }", "minLength: 1, default: Rex }"),
        PET.replace("minLength: 1 }", "minLength: 2 }"),
        PET.replace("minLength: 1 }", "minLength: 1, readOnly: true }"),
        PET.replace("format: date-time", "format: date"),
        PET.replace(
            "type: object",
            "type: object\n      additionalProperties: false",
        ),
    ];
    for different in differences {
        let spec = spec(&different, PET);

        let strict = run(&spec, serde_json::json!("strict"));
        let error = strict.result.as_ref().unwrap_err().to_string();
        assert!(error.contains("`ListPetsBody_2`"), "{different}: {error}");

        let warned = run(&spec, serde_json::json!(true));
        let report = warned.report();
        assert!(
            report
                .problems
                .iter()
                .any(|problem| problem.message.contains("`ListPetsBody_2`")),
            "{different}: {:?}",
            report.problems
        );
        assert!(warned.file("types.ts").contains("ListPetsBody_2"));

        let quiet = run(&spec, serde_json::json!(false));
        let report = quiet.report();
        assert_eq!(report.problems, vec![], "{different}");
        assert!(
            report
                .notes
                .iter()
                .any(|note| note.message.contains("`ListPetsBody_2`")),
            "{different}: {:?}",
            report.notes
        );
    }
}

#[test]
fn a_shape_the_component_cannot_stand_for_is_a_collision() {
    let read_only = PET.replace("minLength: 1 }", "minLength: 1, readOnly: true }");
    let spec = spec_with(&read_only, &read_only, &read_only);
    let run = run(&spec, serde_json::json!(true));
    assert!(
        run.report()
            .problems
            .iter()
            .any(|problem| problem.message.contains("`ListPetsBody_2`")),
        "{:?}",
        run.report().problems
    );
}

#[test]
fn duplicate_operation_ids_are_one_problem_and_one_note() {
    let spec = r#"openapi: 3.0.3
info: { title: twice, version: "1" }
paths:
  /a: { get: { operationId: twice, responses: { "200": { description: ok } } } }
  /b: { get: { operationId: twice, responses: { "200": { description: ok } } } }
"#;
    for (validate, problems) in [(serde_json::json!(true), 1), (serde_json::json!(false), 0)] {
        let run = run(spec, validate);
        let report = run.report();
        assert_eq!(report.problems.len(), problems, "{:?}", report.problems);
        assert_eq!(report.notes.len(), 1, "{:?}", report.notes);
        assert!(
            report.notes[0].message.contains("`twice`")
                && report.notes[0].message.contains("`TwiceStatus200_2`"),
            "{:?}",
            report.notes
        );
    }
}

#[test]
fn synthesized_operation_ids_that_repeat_are_a_problem() {
    let spec = r#"openapi: 3.0.3
info: { title: twice, version: "1" }
paths:
  /a_b: { get: { responses: { "200": { description: ok } } } }
  /a/b: { get: { responses: { "200": { description: ok } } } }
"#;
    let run = run(spec, serde_json::json!(true));
    assert_eq!(
        run.report().problems.len(),
        1,
        "{:?}",
        run.report().problems
    );
}

#[test]
fn an_operation_id_used_three_times_is_still_one_problem_and_one_note() {
    let spec = r#"openapi: 3.0.3
info: { title: thrice, version: "1" }
paths:
  /a: { get: { operationId: thrice, responses: { "200": { description: ok } } } }
  /b: { get: { operationId: thrice, responses: { "200": { description: ok } } } }
  /c: { get: { operationId: thrice, responses: { "200": { description: ok } } } }
"#;
    let run = run(spec, serde_json::json!(true));
    let report = run.report();
    let problems: Vec<String> = report.problems.iter().map(ToString::to_string).collect();
    assert_eq!(
        problems,
        [
            "duplicate operationId `thrice`, also repeated by GET /c (at paths[\"/b\"].get.operationId)"
        ]
    );
    assert_eq!(report.notes.len(), 1, "{:?}", report.notes);
}

#[test]
fn nullable_items_in_a_reused_body_are_noted_once_for_each_place_they_are_written() {
    let schema = r##"
      type: object
      properties:
        tags: { type: array, items: { type: string, nullable: true } }
"##;
    let run = run(
        &spec_with(schema, schema, schema),
        serde_json::json!("strict"),
    );

    let nullable = |location: &str| {
        SpecNote {
        message: "array items are nullable, so the array can hold `null` entries; if the array itself can be null, put `nullable: true` on the array instead of on its `items`".into(),
        location: format!("{location}.properties.tags.items"),
    }
    };
    assert_eq!(
        run.report().notes,
        [
            nullable(r#"paths["/pets"].post.requestBody.content["application/json"].schema"#),
            nullable(r#"paths["/pets"].post.responses["200"].content["application/json"].schema"#),
            nullable("components.schemas.ListPetsBody"),
            nullable("components.schemas.ListPetsResponse"),
            reuse_note("request body", "ListPetsBody"),
            reuse_note("200 response", "ListPetsResponse"),
        ]
    );
}
