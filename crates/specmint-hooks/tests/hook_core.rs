use specmint::testing::spec;
use specmint_hooks::{
    HookKind, HookNames, HookSettings, MethodGroupOptions, MethodGroupSetting, Skip, skip_reason,
    streaming_media_type,
};

const SPEC: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /things/{id}:
    get:
      operationId: getThing
      parameters: [{ name: id, in: path, required: true, schema: { type: string } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
    delete:
      operationId: deleteThing
      parameters: [{ name: id, in: path, required: true, schema: { type: string } }]
      responses:
        "204": { description: gone }
    options:
      operationId: thingOptions
      responses:
        "200": { description: ok }
  /lines:
    get:
      operationId: streamLines
      responses:
        "200": { description: ok, content: { application/x-ndjson: { schema: { type: string } } } }
        "400": { description: bad, content: { application/json: { schema: { type: string } } } }
  /fallback:
    post:
      operationId: streamFallback
      responses:
        default: { description: ok, content: { "text/event-stream; charset=utf-8": { schema: { type: string } } } }
  /error-stream:
    get:
      operationId: errorStream
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
        "500": { description: bad, content: { text/event-stream: { schema: { type: string } } } }
"##;

fn settings(query: MethodGroupSetting, mutation: MethodGroupSetting) -> HookSettings {
    HookSettings::new("hooksTest", "hooks", &query, &mutation, "lib").unwrap()
}

#[test]
fn get_is_a_query_and_post_put_patch_delete_are_mutations_by_default() {
    let parsed = spec(SPEC);
    let defaults = settings(MethodGroupSetting::default(), MethodGroupSetting::default());
    let kinds: Vec<(&str, Option<HookKind>)> = parsed
        .operations
        .iter()
        .map(|op| (op.operation_id.as_str(), defaults.kind_of(op)))
        .collect();
    assert_eq!(
        kinds,
        [
            ("getThing", Some(HookKind::Query)),
            ("deleteThing", Some(HookKind::Mutation)),
            ("thingOptions", None),
            ("streamLines", Some(HookKind::Query)),
            ("streamFallback", Some(HookKind::Mutation)),
            ("errorStream", Some(HookKind::Query)),
        ]
    );
    assert_eq!(defaults.query.unwrap().import_path, "lib");
}

#[test]
fn a_switched_off_group_classifies_nothing() {
    let parsed = spec(SPEC);
    let off = settings(
        MethodGroupSetting::Switch(false),
        MethodGroupSetting::default(),
    );
    assert_eq!(off.kind_of(&parsed.operations[0]), None);
    assert_eq!(
        skip_reason(&off, &parsed.operations[0]),
        Some(Skip::NoMethodGroup)
    );
}

#[test]
fn methods_ignore_case_and_a_custom_import_path_is_kept() {
    let parsed = spec(SPEC);
    let custom = settings(
        MethodGroupSetting::Options(MethodGroupOptions {
            methods: Some(vec!["options".into()]),
            import_path: Some("./wrapper".into()),
        }),
        MethodGroupSetting::default(),
    );
    assert_eq!(custom.kind_of(&parsed.operations[2]), Some(HookKind::Query));
    assert_eq!(custom.query.unwrap().import_path, "./wrapper");
}

#[test]
fn a_streamed_success_response_marks_an_operation_as_streaming() {
    let parsed = spec(SPEC);
    let streams: Vec<Option<String>> = parsed.operations.iter().map(streaming_media_type).collect();
    assert_eq!(
        streams,
        [
            None,
            None,
            None,
            Some("application/x-ndjson".to_string()),
            Some("text/event-stream".to_string()),
            None,
        ]
    );
}

#[test]
fn names_follow_kubb_and_share_one_dedupe_suffix() {
    assert_eq!(
        HookNames::new("get_pet-by id", "_2"),
        HookNames {
            file: "getPetById_2".into(),
            hook: "useGetPetById_2".into(),
            query_key: "getPetById_2QueryKey".into(),
            query_key_type: "GetPetById_2QueryKey".into(),
            query_options: "getPetById_2QueryOptions".into(),
            mutation_key: "getPetById_2MutationKey".into(),
            mutation_options: "getPetById_2MutationOptions".into(),
        }
    );
}

#[test]
fn an_output_path_naming_a_file_is_a_config_error() {
    let error = HookSettings::new(
        "hooksTest",
        "hooks.ts",
        &MethodGroupSetting::default(),
        &MethodGroupSetting::default(),
        "lib",
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("plugins.hooksTest.output.path is a directory"),
        "{error}"
    );
}
