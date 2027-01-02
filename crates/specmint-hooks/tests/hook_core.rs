use serde_json::json;
use specmint::testing::spec;
use specmint_hooks::{
    HookKind, HookNames, HookReturnType, HookSettings, Infinite, InfiniteOptions, InfiniteSetting,
    MethodGroupOptions, MethodGroupSetting, MutationNames, ParamPath, QueryNames, QueryVariant,
    Skip, SuspenseSetting, check_return_type, skip_reason, streaming_media_type,
};
use specmint_plugin_client::ClientReturnType;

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
    let names = HookNames::new("get_pet-by id", "_2");
    assert_eq!(names.file, "getPetById_2");
    assert_eq!(
        names.mutation,
        MutationNames {
            hook: "useGetPetById_2".into(),
            key: "getPetById_2MutationKey".into(),
            key_type: "GetPetById_2MutationKey".into(),
            arg_type: "GetPetById_2MutationArg".into(),
            options: "getPetById_2MutationOptions".into(),
        }
    );
    let queries: Vec<&QueryNames> = QueryVariant::ALL
        .iter()
        .map(|variant| names.query(*variant))
        .collect();
    assert_eq!(
        queries,
        [
            &QueryNames {
                hook: "useGetPetById_2".into(),
                key: "getPetById_2QueryKey".into(),
                key_type: "GetPetById_2QueryKey".into(),
                options: "getPetById_2QueryOptions".into(),
            },
            &QueryNames {
                hook: "useGetPetById_2Suspense".into(),
                key: "getPetById_2SuspenseQueryKey".into(),
                key_type: "GetPetById_2SuspenseQueryKey".into(),
                options: "getPetById_2SuspenseQueryOptions".into(),
            },
            &QueryNames {
                hook: "useGetPetById_2Infinite".into(),
                key: "getPetById_2InfiniteQueryKey".into(),
                key_type: "GetPetById_2InfiniteQueryKey".into(),
                options: "getPetById_2InfiniteQueryOptions".into(),
            },
            &QueryNames {
                hook: "useGetPetById_2SuspenseInfinite".into(),
                key: "getPetById_2SuspenseInfiniteQueryKey".into(),
                key_type: "GetPetById_2SuspenseInfiniteQueryKey".into(),
                options: "getPetById_2SuspenseInfiniteQueryOptions".into(),
            },
        ]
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

#[test]
fn suspense_and_infinite_are_off_by_default_and_infinite_defaults_follow_kubb() {
    let defaults = settings(MethodGroupSetting::default(), MethodGroupSetting::default());
    assert!(!defaults.suspense);
    assert_eq!(defaults.infinite, None);
    assert_eq!(defaults.return_type, HookReturnType::Data);
    let on = defaults
        .with_variants(
            &SuspenseSetting::Switch(true),
            &InfiniteSetting::Switch(true),
        )
        .unwrap();
    assert!(on.suspense);
    assert_eq!(
        on.infinite,
        Some(Infinite {
            query_param: "id".into(),
            initial_page_param: json!(0),
            next_param: None,
            previous_param: None,
            get_next_page_param: None,
            get_previous_page_param: None,
        })
    );
}

#[test]
fn infinite_paths_take_dots_or_segments() {
    let infinite = |next: ParamPath| {
        Infinite::from_setting(
            "hooksTest",
            &InfiniteSetting::Options(Box::new(InfiniteOptions {
                next_param: Some(next),
                ..InfiniteOptions::default()
            })),
        )
    };
    let dotted = infinite(ParamPath::Dotted("meta.next".into()))
        .unwrap()
        .unwrap();
    let parts = infinite(ParamPath::Parts(vec!["meta".into(), "next".into()]))
        .unwrap()
        .unwrap();
    assert_eq!(dotted.next_param, Some(vec!["meta".into(), "next".into()]));
    assert_eq!(dotted, parts);
    let error = infinite(ParamPath::Dotted("meta..next".into()))
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "config: plugins.hooksTest.infinite.nextParam has an empty segment, but it is a path into the response, such as `meta.next`"
    );
}

#[test]
fn a_full_result_needs_a_client_that_keeps_it() {
    for client in [ClientReturnType::Full, ClientReturnType::Plain] {
        assert!(check_return_type("hooksTest", HookReturnType::Full, client).is_ok());
    }
    assert!(check_return_type("hooksTest", HookReturnType::Data, ClientReturnType::Data).is_ok());
    assert_eq!(
        check_return_type("hooksTest", HookReturnType::Full, ClientReturnType::Data)
            .unwrap_err()
            .to_string(),
        "config: plugins.hooksTest.returnType `full` needs the client's whole result, but plugins.client.returnType is `data`, which resolves to the body alone. Set plugins.client.returnType to `full` or `plain`, or plugins.hooksTest.returnType to `data`."
    );
}
