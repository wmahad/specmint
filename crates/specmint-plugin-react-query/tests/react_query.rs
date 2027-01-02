use std::collections::BTreeMap;

use serde_json::json;
use specmint::naming::Naming;
use specmint::plugin::{Plugin, PluginContext, PluginRegistry};
use specmint::testing::{PETSTORE, config, files, spec};
use specmint_plugin_client::ClientPlugin;
use specmint_plugin_react_query::ReactQueryPlugin;
use specmint_plugin_ts::TsPlugin;
use specmint_plugin_zod::ZodPlugin;

fn generate(yaml: &str, react_query: serde_json::Value) -> BTreeMap<String, String> {
    generate_with(yaml, json!({}), react_query)
}

fn rooted(value: serde_json::Value) -> specmint::config::Config {
    let mut config = config(value);
    config.output.path = "src/gen".into();
    config
}

fn generate_with(
    yaml: &str,
    client: serde_json::Value,
    react_query: serde_json::Value,
) -> BTreeMap<String, String> {
    files(
        &[&ClientPlugin, &ReactQueryPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": true, "client": client, "reactQuery": react_query } })),
    )
    .into_iter()
    .filter(|(path, _)| path.starts_with("hooks/"))
    .collect()
}

fn warnings(yaml: &str, react_query: serde_json::Value) -> Vec<String> {
    let parsed = spec(yaml);
    let cfg =
        config(json!({ "plugins": { "ts": true, "client": true, "reactQuery": react_query } }));
    let naming = Naming::new(cfg.naming.clone()).unwrap();
    let ctx = PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    ReactQueryPlugin
        .warnings(&ctx, &["ts", "client", "reactQuery"])
        .unwrap()
}

const METHODS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /things:
    get:
      operationId: listThings
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: array, items: { type: string } } } } }
    post:
      operationId: createThing
      requestBody: { content: { application/json: { schema: { type: string } } } }
      responses:
        "201": { description: created }
    head:
      operationId: headThings
      responses:
        "200": { description: ok }
    trace:
      operationId: traceThings
      responses:
        "200": { description: ok }
  /events:
    get:
      operationId: streamEvents
      responses:
        "200": { description: events, content: { text/event-stream: { schema: { type: string } } } }
"##;

#[test]
fn writes_one_file_per_query_and_mutation_and_a_barrel() {
    let names: Vec<String> = generate(PETSTORE, json!(true)).into_keys().collect();
    assert_eq!(
        names,
        [
            "hooks/addPet.ts",
            "hooks/deletePet.ts",
            "hooks/findPetsByStatus.ts",
            "hooks/findPetsByTags.ts",
            "hooks/getInventory.ts",
            "hooks/getPetById.ts",
            "hooks/getUserByName.ts",
            "hooks/index.ts",
            "hooks/loginUser.ts",
        ]
    );
}

#[test]
fn a_get_operation_gets_a_query_key_its_type_and_a_query_options_factory() {
    assert_eq!(
        generate(PETSTORE, json!(true))["hooks/getPetById.ts"],
        "import type { Options, ResponseErrorOf, UnwrappedResult } from '../.specmint/client';
import type { GetPetByIdOptions, GetPetByIdResponses } from '../types';
import { queryOptions } from '@tanstack/react-query';
import { getPetById } from '../clients/getPetById';

export const getPetByIdQueryKey = (options: GetPetByIdOptions) => [{ url: '/pet/:petId', params: options.path }] as const;

export type GetPetByIdQueryKey = ReturnType<typeof getPetByIdQueryKey>;

export function getPetByIdQueryOptions<TData = UnwrappedResult<GetPetByIdResponses>>(options: Options<GetPetByIdOptions>) {
  return queryOptions<UnwrappedResult<GetPetByIdResponses>, ResponseErrorOf<GetPetByIdResponses> | Error, TData, GetPetByIdQueryKey>({
    queryKey: getPetByIdQueryKey(options),
    queryFn: async ({ signal }) => (await getPetById({ ...options, signal, throwOnError: true })).data,
  });
}
"
    );
}

#[test]
fn a_query_key_holds_the_query_and_leaves_out_what_the_operation_does_not_take() {
    let files = generate(PETSTORE, json!(true));
    assert!(files["hooks/findPetsByTags.ts"].contains(
        "export const findPetsByTagsQueryKey = (options: FindPetsByTagsOptions = {}) => [{ url: '/pet/findByTags' }, ...(options.query ? [options.query] : [])] as const;"
    ));
    assert!(files["hooks/getInventory.ts"].contains(
        "export const getInventoryQueryKey = () => [{ url: '/store/inventory' }] as const;"
    ));
    assert!(files["hooks/getInventory.ts"].contains("    queryKey: getInventoryQueryKey(),\n"));
    assert!(
        files["hooks/getInventory.ts"].contains("(options: Options<GetInventoryOptions> = {}) {")
    );
}

#[test]
fn a_post_operation_gets_a_mutation_key_and_a_mutation_options_factory() {
    assert_eq!(
        generate(PETSTORE, json!(true))["hooks/addPet.ts"],
        "import type { Options, ResponseErrorOf, UnwrappedResult } from '../.specmint/client';
import type { AddPetOptions, AddPetResponses } from '../types';
import { mutationOptions } from '@tanstack/react-query';
import { addPet } from '../clients/addPet';

export const addPetMutationKey = () => [{ url: '/pet' }] as const;

export function addPetMutationOptions<TContext = unknown>(config: Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'> = {}) {
  return mutationOptions<UnwrappedResult<AddPetResponses>, ResponseErrorOf<AddPetResponses> | Error, AddPetOptions, TContext>({
    mutationKey: addPetMutationKey(),
    mutationFn: async (variables) => (await addPet({ ...config, ...variables, throwOnError: true })).data,
  });
}
"
    );
}

#[test]
fn mutation_variables_may_be_left_out_when_nothing_is_required() {
    let file = &generate(METHODS, json!(true))["hooks/createThing.ts"];
    assert!(file.contains(
        "mutationOptions<UnwrappedResult<CreateThingResponses>, ResponseErrorOf<CreateThingResponses> | Error, CreateThingOptions | void, TContext>"
    ));
}

#[test]
fn hooks_wrap_the_factories_only_when_switched_on() {
    let files = generate(PETSTORE, json!({ "hooks": true }));
    let query = &files["hooks/getPetById.ts"];
    assert!(query.starts_with(
        "import type { QueryClient, QueryKey, UseQueryOptions, UseQueryResult } from '@tanstack/react-query';\n"
    ));
    assert!(query.contains("import { queryOptions, useQuery } from '@tanstack/react-query';\n"));
    assert!(query.ends_with(
        "export function useGetPetById<TData = UnwrappedResult<GetPetByIdResponses>, TQueryKey extends QueryKey = GetPetByIdQueryKey>(
  options: Options<GetPetByIdOptions>,
  hookOptions: {
    query?: Partial<Omit<UseQueryOptions<UnwrappedResult<GetPetByIdResponses>, ResponseErrorOf<GetPetByIdResponses> | Error, TData, TQueryKey>, 'queryFn'>> & { client?: QueryClient };
    client?: Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>;
  } = {},
): UseQueryResult<TData, ResponseErrorOf<GetPetByIdResponses> | Error> & { queryKey: TQueryKey } {
  const { query: { client: queryClient, ...queryConfig } = {}, client: config } = hookOptions;
  const factory = getPetByIdQueryOptions<TData, TQueryKey>({ ...config, ...options });
  const queryKey = (queryConfig.queryKey ?? factory.queryKey) as TQueryKey;
  return Object.assign(useQuery({ ...factory, ...queryConfig, queryKey } as UseQueryOptions<UnwrappedResult<GetPetByIdResponses>, ResponseErrorOf<GetPetByIdResponses> | Error, TData, TQueryKey>, queryClient), { queryKey });
}
"
    ));
    assert!(files["hooks/addPet.ts"].ends_with(
        "export function useAddPet<TContext = unknown>(
  hookOptions: {
    mutation?: Omit<UseMutationOptions<UnwrappedResult<AddPetResponses>, ResponseErrorOf<AddPetResponses> | Error, AddPetOptions, TContext>, 'mutationFn'> & { client?: QueryClient };
    client?: Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>;
  } = {},
): UseMutationResult<UnwrappedResult<AddPetResponses>, ResponseErrorOf<AddPetResponses> | Error, AddPetOptions, TContext> {
  const { mutation: { client: queryClient, ...mutationConfig } = {}, client: config } = hookOptions;
  return useMutation({ ...addPetMutationOptions<TContext>(config), ...mutationConfig, mutationKey: mutationConfig.mutationKey ?? addPetMutationKey() }, queryClient);
}
"
    ));
    let without = generate(PETSTORE, json!(true));
    assert!(
        without
            .values()
            .all(|file| !file.contains("useQuery") && !file.contains("useMutation"))
    );
}

#[test]
fn the_barrel_exports_every_helper_factory_hook_and_key_type() {
    let barrel = &generate(PETSTORE, json!({ "hooks": true }))["hooks/index.ts"];
    assert!(barrel.starts_with(
        "export { addPetMutationKey, addPetMutationOptions, useAddPet } from './addPet';
export { deletePetMutationKey, deletePetMutationOptions, useDeletePet } from './deletePet';
export { findPetsByStatusQueryKey, findPetsByStatusQueryOptions, useFindPetsByStatus } from './findPetsByStatus';
export type { FindPetsByStatusQueryKey } from './findPetsByStatus';
"
    ));
}

#[test]
fn a_data_client_is_returned_from_directly() {
    let file = &generate_with(PETSTORE, json!({ "returnType": "data" }), json!(true))["hooks/getPetById.ts"];
    assert!(file.contains(
        "    queryFn: ({ signal }) => getPetById({ ...options, signal, throwOnError: true }),\n"
    ));
    let plain =
        &generate_with(PETSTORE, json!({ "returnType": "plain" }), json!(true))["hooks/addPet.ts"];
    assert!(plain.contains(
        "    mutationFn: async (variables) => (await addPet({ ...config, ...variables, throwOnError: true })).data,\n"
    ));
}

#[test]
fn query_and_mutation_methods_and_import_paths_are_configurable() {
    let files = generate(
        METHODS,
        json!({
            "query": { "methods": ["get", "post"], "importPath": "./query" },
            "mutation": { "methods": ["HEAD"], "importPath": "./mutation" },
        }),
    );
    assert!(files["hooks/createThing.ts"].contains("import { queryOptions } from './query';"));
    assert!(files["hooks/headThings.ts"].contains("import { mutationOptions } from './mutation';"));
    assert!(files["hooks/createThing.ts"].contains(
        "[{ url: '/things' }, ...(options.body !== undefined ? [options.body] : [])] as const"
    ));
    let off = generate(METHODS, json!({ "mutation": false }));
    assert!(!off.contains_key("hooks/createThing.ts"));
    assert!(off.contains_key("hooks/listThings.ts"));
}

#[test]
fn a_method_in_both_lists_stays_a_query() {
    let files = generate(
        METHODS,
        json!({ "query": { "methods": ["GET", "POST"] }, "mutation": { "methods": ["POST"] } }),
    );
    assert!(files["hooks/createThing.ts"].contains("createThingQueryOptions"));
}

#[test]
fn an_unknown_method_is_a_config_error() {
    let cfg = config(json!({
        "plugins": { "ts": true, "client": true, "reactQuery": { "query": { "methods": ["FETCH"] } } }
    }));
    let error = ReactQueryPlugin
        .check_options(&cfg)
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "config: plugins.reactQuery.query.methods: `FETCH` is not an HTTP method an OpenAPI operation can have (GET, PUT, POST, DELETE, OPTIONS, HEAD, PATCH, TRACE)"
    );
}

#[test]
fn skipped_operations_are_reported_and_get_no_files() {
    let files = generate(METHODS, json!(true));
    for skipped in ["headThings", "traceThings", "streamEvents"] {
        assert!(
            !files.contains_key(&format!("hooks/{skipped}.ts")),
            "{skipped}"
        );
    }
    assert_eq!(
        warnings(METHODS, json!(true)),
        [
            "reactQuery writes nothing for headThings, since HEAD is in neither plugins.reactQuery.query.methods nor plugins.reactQuery.mutation.methods",
            "the client writes no function for the TRACE operation traceThings, so reactQuery writes nothing for it",
            "streamEvents streams its response as text/event-stream, which a query or mutation cannot hold as one value, so reactQuery writes nothing for it; call its client function instead",
        ]
    );
}

const SHARED_KEYS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /a:
    get:
      operationId: readA
      responses:
        "200": { description: ok }
    post:
      operationId: searchA
      responses:
        "200": { description: ok }
    put:
      operationId: replaceA
      responses:
        "200": { description: ok }
    delete:
      operationId: removeA
      responses:
        "200": { description: ok }
  /a/{id}:
    delete:
      operationId: removeOne
      parameters: [{ name: id, in: path, required: true, schema: { type: string } }]
      responses:
        "200": { description: ok }
"##;

#[test]
fn queries_whose_keys_look_the_same_are_reported_and_mutations_are_not() {
    assert_eq!(
        warnings(
            SHARED_KEYS,
            json!({ "query": { "methods": ["GET", "POST"] } })
        ),
        [
            "readA and searchA have the same reactQuery query key for '/a', since keys carry no method, so they can share one cache entry; set plugins.reactQuery.queryKey.preset to `operationId` to keep them apart",
        ]
    );
    assert!(
        warnings(
            SHARED_KEYS,
            json!({ "mutation": false, "query": { "methods": ["GET"] } })
        )
        .iter()
        .all(|warning| !warning.contains("same reactQuery"))
    );
}

fn keys(files: &BTreeMap<String, String>, file: &str) -> Vec<String> {
    files[file]
        .lines()
        .filter(|line| line.starts_with("export const"))
        .map(|line| line.split_once("=> ").unwrap().1.to_string())
        .collect()
}

#[test]
fn a_prefix_goes_before_the_default_query_and_mutation_keys() {
    let files = generate(
        PETSTORE,
        json!({
            "queryKey": { "prefix": ["it's", 2, true] },
            "mutationKey": { "prefix": "pets" }
        }),
    );
    assert_eq!(
        keys(&files, "hooks/getPetById.ts"),
        ["['it\\'s', 2, true, { url: '/pet/:petId', params: options.path }] as const;"]
    );
    assert_eq!(
        keys(&files, "hooks/findPetsByTags.ts"),
        [
            "['it\\'s', 2, true, { url: '/pet/findByTags' }, ...(options.query ? [options.query] : [])] as const;"
        ]
    );
    assert_eq!(
        keys(&files, "hooks/addPet.ts"),
        ["['pets', { url: '/pet' }] as const;"]
    );
}

#[test]
fn the_operation_id_preset_puts_the_operation_id_in_place_of_the_url() {
    let files = generate(
        PETSTORE,
        json!({
            "queryKey": { "preset": "operationId" },
            "mutationKey": { "preset": "operationId" }
        }),
    );
    assert_eq!(
        keys(&files, "hooks/getPetById.ts"),
        ["[{ operationId: 'getPetById', params: options.path }] as const;"]
    );
    assert_eq!(
        keys(&files, "hooks/addPet.ts"),
        ["[{ operationId: 'addPet' }] as const;"]
    );
}

#[test]
fn the_url_preset_and_a_template_of_the_default_alone_change_nothing() {
    let by_default = generate(PETSTORE, json!({ "hooks": true }));
    for key in [
        json!({}),
        json!({ "preset": "url" }),
        json!({ "template": ["{default}"] }),
    ] {
        assert_eq!(
            generate(
                PETSTORE,
                json!({ "hooks": true, "queryKey": key, "mutationKey": key })
            ),
            by_default
        );
    }
}

#[test]
fn a_template_places_the_default_entries_and_the_operation_id() {
    let files = generate(
        PAGES,
        json!({
            "hooks": true,
            "suspense": true,
            "infinite": cursor_paging(),
            "queryKey": { "prefix": "app", "template": ["{operationId}", "{default}", "v2"] }
        }),
    );
    let plain = "['app', 'listPets', { url: '/pets' }, ...(options.query ? [options.query] : []), 'v2'] as const;";
    let infinite = "['app', 'listPets', { url: '/pets', infinite: true }, ...(options.query ? [options.query] : []), 'v2'] as const;";
    assert_eq!(
        keys(&files, "hooks/listPets.ts"),
        [plain, plain, infinite, infinite]
    );
}

#[test]
fn infinite_keys_by_operation_id_still_differ_from_plain_ones() {
    let files = generate(
        PAGES,
        json!({ "infinite": cursor_paging(), "queryKey": { "preset": "operationId" } }),
    );
    assert_eq!(
        keys(&files, "hooks/listPets.ts"),
        [
            "[{ operationId: 'listPets' }, ...(options.query ? [options.query] : [])] as const;",
            "[{ operationId: 'listPets', infinite: true }, ...(options.query ? [options.query] : [])] as const;",
        ]
    );
}

#[test]
fn keys_that_hold_the_operation_id_are_not_reported_as_shared() {
    for key in [
        json!({ "preset": "operationId" }),
        json!({ "template": ["{operationId}", "{default}"] }),
    ] {
        assert_eq!(
            warnings(
                SHARED_KEYS,
                json!({ "query": { "methods": ["GET", "POST"] }, "queryKey": key })
            ),
            Vec::<String>::new()
        );
    }
    assert_eq!(
        warnings(
            SHARED_KEYS,
            json!({ "query": { "methods": ["GET", "POST"] }, "queryKey": { "prefix": "app" } })
        )
        .len(),
        1
    );
}

#[test]
fn a_key_holds_the_operation_id_its_names_are_deduplicated_to() {
    let get = |path: &str, id: &str| {
        format!(
            "  {path}:\n    get:\n      operationId: {id}\n      responses:\n        \"200\": {{ description: ok }}\n"
        )
    };
    let yaml = format!(
        "openapi: 3.0.3\ninfo: {{ title: t, version: \"1\" }}\npaths:\n{}{}{}{}",
        get("/a", "readA"),
        get("/b", "readA"),
        get("/c", "readA_2"),
        get("/d", "read-d")
    );
    for options in [
        json!({ "queryKey": { "preset": "operationId" } }),
        json!({ "queryKey": { "template": ["{operationId}", "{default}"] } }),
    ] {
        let files = generate(&yaml, options);
        for id in ["readA", "readA_2", "readA2", "readD"] {
            let key = &keys(&files, &format!("hooks/{id}.ts"))[0];
            assert!(key.contains(&format!("'{id}'")), "{id}: {key}");
        }
    }
}

#[test]
fn a_key_format_for_a_group_that_is_off_is_reported() {
    assert_eq!(
        warnings(
            PETSTORE,
            json!({ "mutation": false, "mutationKey": { "prefix": "app" } })
        )
        .into_iter()
        .filter(|warning| warning.contains("mutationKey"))
        .collect::<Vec<_>>(),
        ["plugins.reactQuery.mutationKey is ignored, since plugins.reactQuery.mutation is `false`"]
    );
}

#[test]
fn a_bad_key_format_is_a_config_error_naming_the_option() {
    let check = |options: serde_json::Value| {
        let cfg =
            config(json!({ "plugins": { "ts": true, "client": true, "reactQuery": options } }));
        ReactQueryPlugin
            .check_options(&cfg)
            .unwrap_err()
            .to_string()
    };
    let cases = [
        (
            json!({ "queryKey": { "preset": "path" } }),
            "plugins.reactQuery.queryKey.preset: unknown variant `path`, expected `url` or `operationId`",
        ),
        (
            json!({ "queryKey": { "prefix": "" } }),
            "plugins.reactQuery.queryKey.prefix is empty",
        ),
        (
            json!({ "queryKey": { "prefix": [] } }),
            "plugins.reactQuery.queryKey.prefix is an empty list, but it holds the entries every key starts with",
        ),
        (
            json!({ "queryKey": { "prefix": null } }),
            "plugins.reactQuery.queryKey.prefix: a key prefix is a string, a number or a boolean, or a list of them",
        ),
        (
            json!({ "mutationKey": { "template": null } }),
            "plugins.reactQuery.mutationKey.template: invalid type: null, expected a sequence",
        ),
        (
            json!({ "queryKey": { "prefix": ["a", { "b": 1 }] } }),
            "plugins.reactQuery.queryKey.prefix: a key prefix is a string, a number or a boolean, or a list of them",
        ),
        (
            json!({ "queryKey": { "prefix": ["a", "{operationId}"] } }),
            "plugins.reactQuery.queryKey.prefix[1] is a placeholder, which only plugins.reactQuery.queryKey.template can hold",
        ),
        (
            json!({ "mutationKey": { "template": ["v2"] } }),
            "plugins.reactQuery.mutationKey.template must hold `{default}` exactly once, since it stands for the entries that tell operations apart, but it holds it 0 times",
        ),
        (
            json!({ "queryKey": { "template": ["{default}", "{default}"] } }),
            "plugins.reactQuery.queryKey.template must hold `{default}` exactly once, since it stands for the entries that tell operations apart, but it holds it 2 times",
        ),
        (
            json!({ "queryKey": { "template": ["{default}", "{tag}"] } }),
            "plugins.reactQuery.queryKey.template[1]: `{tag}` is not a key placeholder (`{default}`, `{operationId}`)",
        ),
        (
            json!({ "queryKey": { "template": ["{default}", "v2-{operationId}"] } }),
            "plugins.reactQuery.queryKey.template[1] is `v2-{operationId}`, but `{operationId}` is replaced only when it is a whole entry",
        ),
        (
            json!({ "queryKey": { "template": ["{default}", null] } }),
            "plugins.reactQuery.queryKey.template[1]: a key entry is a string, a number or a boolean",
        ),
    ];
    for (options, message) in cases {
        assert_eq!(check(options), format!("config: {message}"));
    }
}

#[test]
fn hooks_spread_the_custom_options_between_the_factory_and_the_callers_options() {
    let files = generate(
        PETSTORE,
        json!({ "hooks": true, "suspense": true, "customOptions": { "importPath": "./mine" } }),
    );
    let pet = &files["hooks/getPetById.ts"];
    assert!(pet.contains(
        "import type { HookOptions } from './HookOptions';\nimport { useCustomHookOptions } from './mine';\n"
    ));
    for hook in ["useGetPetById", "useGetPetByIdSuspense"] {
        assert!(pet.contains(&format!(
            "  const customOptions: HookOptions['{hook}'] | undefined = useCustomHookOptions({{ hookName: '{hook}', operationId: 'getPetById' }});\n"
        )));
    }
    assert!(pet.contains("useQuery({ ...factory, ...customOptions, ...queryConfig, queryKey }"));
    let add = &files["hooks/addPet.ts"];
    assert!(add.contains("useCustomHookOptions({ hookName: 'useAddPet', operationId: 'addPet' })"));
    assert!(add.contains(
        "{ ...addPetMutationOptions<TContext>(config), ...customOptions, ...mutationConfig, mutationKey:"
    ));
    let map = &files["hooks/HookOptions.ts"];
    assert!(
        map.contains("import type { useGetPetById, useGetPetByIdSuspense } from './getPetById';")
    );
    assert!(map.contains(
        "  useGetPetById: QueryHookOptions<typeof useGetPetById>;\n  useGetPetByIdSuspense: QueryHookOptions<typeof useGetPetByIdSuspense>;\n"
    ));
    assert!(map.contains("  useAddPet: MutationHookOptions<typeof useAddPet>;\n"));
    assert!(files["hooks/index.ts"].contains("export type { HookOptions } from './HookOptions';"));
}

#[test]
fn custom_options_without_hooks_write_nothing_and_say_so() {
    let options = json!({ "customOptions": { "importPath": "./mine", "name": "useMine" } });
    assert_eq!(
        generate(PETSTORE, options.clone()),
        generate(PETSTORE, json!(true))
    );
    assert_eq!(
        warnings(PETSTORE, options),
        [
            "plugins.reactQuery.customOptions needs plugins.reactQuery.hooks, since only hooks call useMine, so it is ignored; switch on hooks"
        ]
    );
}

#[test]
fn an_operation_named_like_the_custom_options_files_is_renamed() {
    let yaml = METHODS
        .replace("listThings", "hookOptions")
        .replace("headThings", "mine");
    let files = generate(
        &yaml,
        json!({
            "hooks": true,
            "query": { "methods": ["GET", "HEAD"] },
            "customOptions": { "importPath": "./mine" }
        }),
    );
    let names: Vec<&str> = files.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "hooks/HookOptions.ts",
            "hooks/createThing.ts",
            "hooks/hookOptions_2.ts",
            "hooks/index.ts",
            "hooks/mine_2.ts",
        ]
    );
}

#[test]
fn the_custom_options_import_follows_the_output_extension() {
    let import = |extension: &str, import_path: &str| {
        let mut cfg = config(
            json!({ "plugins": { "ts": true, "client": true, "reactQuery": {
            "hooks": true, "customOptions": { "importPath": import_path }
        } } }),
        );
        cfg.output.extension = serde_json::from_value(json!({ ".ts": extension })).unwrap();
        files(&[&ClientPlugin, &ReactQueryPlugin], &spec(PETSTORE), &cfg)["hooks/addPet.ts"]
            .lines()
            .find_map(|line| line.strip_prefix("import { useCustomHookOptions } from "))
            .unwrap()
            .to_string()
    };
    for (extension, import_path, written) in [
        ("", "./mine.ts", "'./mine';"),
        (".js", "./mine", "'./mine.js';"),
        (".ts", "./mine", "'./mine.ts';"),
        ("", "./mine.tsx", "'./mine';"),
        (".js", "./mine.tsx", "'./mine.js';"),
        (".ts", "./mine.tsx", "'./mine.tsx';"),
        ("", "./mine.mjs", "'./mine.mjs';"),
        (".ts", "@app/options", "'@app/options';"),
    ] {
        assert_eq!(import(extension, import_path), written);
    }
}

#[test]
fn bad_custom_options_are_config_errors_naming_the_option() {
    let check = |options: serde_json::Value| {
        let cfg = config(json!({
            "plugins": { "ts": true, "client": true, "reactQuery": { "customOptions": options } }
        }));
        ReactQueryPlugin
            .check_options(&cfg)
            .unwrap_err()
            .to_string()
    };
    for (options, message) in [
        (
            json!({ "name": "useMine" }),
            "plugins.reactQuery.customOptions: missing field `importPath`",
        ),
        (
            json!(null),
            "plugins.reactQuery.customOptions: invalid type: null, expected struct CustomOptions",
        ),
        (
            json!({ "importPath": "./mine", "name": null }),
            "plugins.reactQuery.customOptions.name: invalid type: null, expected a string",
        ),
        (
            json!({ "importPath": " " }),
            "plugins.reactQuery.customOptions.importPath is empty, but it names the module your options hook is in",
        ),
        (
            json!({ "importPath": "./mine", "name": "use-mine" }),
            "plugins.reactQuery.customOptions.name is `use-mine`, which is not a name a function can have",
        ),
        (
            json!({ "importPath": "./mine", "name": "useQuery" }),
            "plugins.reactQuery.customOptions.name is `useQuery`, which the generated hooks use themselves; rename your hook",
        ),
    ] {
        assert_eq!(check(options), format!("config: {message}"));
    }
}

#[test]
fn petstore_has_nothing_to_report() {
    assert!(warnings(PETSTORE, json!({ "hooks": true })).is_empty());
}

#[test]
fn the_client_plugin_being_off_is_a_config_error_naming_the_fix() {
    let registry = PluginRegistry::new(vec![
        Box::new(TsPlugin),
        Box::new(ZodPlugin),
        Box::new(ClientPlugin),
        Box::new(ReactQueryPlugin),
    ])
    .unwrap();
    let cfg = config(json!({ "plugins": { "ts": true, "reactQuery": true } }));
    let error = registry.select(&cfg, None, None).err().unwrap().to_string();
    assert_eq!(
        error,
        "plugin[reactQuery]: needs the `client` plugin, which is off. Switch on `client`."
    );
}

#[test]
fn a_client_function_named_like_a_react_query_import_is_renamed() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /q:
    get:
      operationId: useQuery
      responses:
        "200": { description: ok }
"##;
    let all = files(
        &[&ClientPlugin, &ReactQueryPlugin],
        &spec(yaml),
        &config(
            json!({ "plugins": { "ts": true, "client": true, "reactQuery": { "hooks": true } } }),
        ),
    );
    assert!(all.contains_key("clients/useQuery_2.ts"));
    let hooks = &all["hooks/useQuery.ts"];
    assert!(hooks.contains("import { useQuery_2 } from '../clients/useQuery_2';"));
    assert!(hooks.contains("export function useUseQuery<"));
}

const PAGES: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      parameters:
        - { name: cursor, in: query, schema: { type: string } }
        - { name: limit, in: query, schema: { type: integer } }
      responses:
        "200":
          description: ok
          headers:
            x-total: { schema: { type: integer } }
          content: { application/json: { schema: { $ref: '#/components/schemas/PetPage' } } }
  /tags:
    get:
      operationId: listTags
      parameters: [{ name: page, in: query, schema: { type: integer } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: array, items: { type: string } } } } }
  /summary:
    get:
      operationId: getSummary
      parameters: [{ name: page, in: query, schema: { type: integer } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { total: { type: integer } } } } } }
components:
  schemas:
    PetPage:
      type: object
      required: [items, meta]
      properties:
        items: { type: array, items: { type: string } }
        meta:
          type: object
          properties:
            next: { type: string, nullable: true }
            previous: { type: string, nullable: true }
"##;

fn cursor_paging() -> serde_json::Value {
    json!({
        "queryParam": "cursor",
        "initialPageParam": null,
        "nextParam": "meta.next",
        "previousParam": ["meta", "previous"],
    })
}

#[test]
fn a_cursor_query_gets_an_infinite_key_and_factory_reading_the_cursor_from_the_response() {
    let file = &generate(PAGES, json!({ "infinite": cursor_paging() }))["hooks/listPets.ts"];
    assert!(file.starts_with(
        "import type { InfiniteData } from '@tanstack/react-query';
import type { Options, ResponseErrorOf, UnwrappedResult } from '../.specmint/client';
import type { ListPetsOptions, ListPetsResponses } from '../types';
import { queryOptions, infiniteQueryOptions } from '@tanstack/react-query';
"
    ));
    assert!(file.ends_with(
        "export const listPetsInfiniteQueryKey = (options: ListPetsOptions = {}) => [{ url: '/pets', infinite: true }, ...(options.query ? [options.query] : [])] as const;

export type ListPetsInfiniteQueryKey = ReturnType<typeof listPetsInfiniteQueryKey>;

export function listPetsInfiniteQueryOptions<TData = InfiniteData<UnwrappedResult<ListPetsResponses>, NonNullable<NonNullable<ListPetsOptions['query']>['cursor']> | null>>(options: Options<ListPetsOptions> = {}) {
  return infiniteQueryOptions<UnwrappedResult<ListPetsResponses>, ResponseErrorOf<ListPetsResponses> | Error, TData, ListPetsInfiniteQueryKey, NonNullable<NonNullable<ListPetsOptions['query']>['cursor']> | null>({
    queryKey: listPetsInfiniteQueryKey(options),
    queryFn: async ({ signal, pageParam }) => (await listPets({ ...options, query: { ...options.query, cursor: pageParam ?? undefined } as NonNullable<ListPetsOptions['query']>, signal, throwOnError: true })).data,
    initialPageParam: null,
    getNextPageParam: (lastPage) => lastPage?.['meta']?.['next'],
    getPreviousPageParam: (firstPage) => firstPage?.['meta']?.['previous'],
  });
}
"
    ));
    assert!(warnings(PAGES, json!({ "infinite": cursor_paging() })).is_empty());
}

#[test]
fn infinite_queries_default_to_counting_pages_until_an_empty_one() {
    let file =
        &generate(PAGES, json!({ "infinite": { "queryParam": "page" } }))["hooks/listTags.ts"];
    assert!(file.contains(
        "    queryFn: async ({ signal, pageParam }) => (await listTags({ ...options, query: { ...options.query, page: pageParam } as NonNullable<ListTagsOptions['query']>, signal, throwOnError: true })).data,
    initialPageParam: 0,
    getNextPageParam: (lastPage, _allPages, lastPageParam) => Array.isArray(lastPage) && lastPage.length === 0 ? undefined : lastPageParam + 1,
    getPreviousPageParam: (_firstPage, _allPages, firstPageParam) => firstPageParam <= 0 ? undefined : firstPageParam - 1,
"
    ));
    let from_one = &generate(
        PAGES,
        json!({ "infinite": { "queryParam": "page", "initialPageParam": 1 } }),
    )["hooks/listTags.ts"];
    assert!(from_one.contains("    initialPageParam: 1,\n"));
    assert!(from_one.contains("firstPageParam <= 1 ? undefined : firstPageParam - 1"));
}

#[test]
fn page_param_functions_are_written_as_given() {
    let file = &generate(
        PAGES,
        json!({ "infinite": {
            "queryParam": "page",
            "getNextPageParam": "(lastPage, allPages) => (lastPage.length ? allPages.length : undefined)",
            "getPreviousPageParam": " () => undefined ",
        } }),
    )["hooks/listTags.ts"];
    assert!(file.contains(
        "    getNextPageParam: (lastPage, allPages) => (lastPage.length ? allPages.length : undefined),\n    getPreviousPageParam: () => undefined,\n"
    ));
    let next_only = &generate(
        PAGES,
        json!({ "infinite": { "queryParam": "page", "getNextPageParam": "() => undefined" } }),
    )["hooks/listTags.ts"];
    assert!(!next_only.contains("getPreviousPageParam"));
}

#[test]
fn counting_pages_of_a_response_that_is_not_an_array_is_reported() {
    assert_eq!(
        warnings(PAGES, json!({ "infinite": { "queryParam": "page" } })),
        [
            "getSummary: the default infinite page params stop at an empty array, but its response is not an array, so its infinite query never runs out of pages; set plugins.reactQuery.infinite.nextParam or plugins.reactQuery.infinite.getNextPageParam to read the next page from the response",
        ]
    );
    assert!(
        generate(PAGES, json!({ "infinite": { "queryParam": "page" } }))["hooks/getSummary.ts"]
            .contains("getSummaryInfiniteQueryOptions")
    );
}

#[test]
fn infinite_queries_that_would_not_type_check_are_reported_and_left_out() {
    let cases = [
        (
            json!({ "queryParam": "cursor" }),
            "reactQuery writes no infinite query for listPets: its `cursor` query parameter is a string, which plugins.reactQuery.infinite.initialPageParam `0` is not",
        ),
        (
            json!({ "queryParam": "cursor", "initialPageParam": "" }),
            "reactQuery writes no infinite query for listPets: the default infinite page params count pages, but its `cursor` query parameter is a string; set plugins.reactQuery.infinite.nextParam or plugins.reactQuery.infinite.getNextPageParam",
        ),
        (
            json!({ "queryParam": "page", "initialPageParam": null, "previousParam": "x" }),
            "reactQuery writes no infinite query for listTags: the default infinite page params count pages from plugins.reactQuery.infinite.initialPageParam, which is `null`, not a number",
        ),
        (
            json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "meta.after" }),
            "reactQuery writes no infinite query for listPets: plugins.reactQuery.infinite.nextParam `meta.after` is not in its response",
        ),
        (
            json!({ "queryParam": "limit", "nextParam": "meta.next" }),
            "reactQuery writes no infinite query for listPets: plugins.reactQuery.infinite.nextParam `meta.next` is a string in its response, but the page query parameter is a number",
        ),
    ];
    for (infinite, warning) in cases {
        let found = warnings(PAGES, json!({ "infinite": infinite }));
        assert!(found.iter().any(|w| w == warning), "{infinite}: {found:#?}");
        let files = generate(PAGES, json!({ "infinite": infinite }));
        assert!(
            files
                .values()
                .all(|file| !file.contains("infiniteQueryOptions<")),
            "{infinite}"
        );
    }
}

#[test]
fn an_infinite_query_param_no_query_takes_is_reported() {
    assert_eq!(
        warnings(PAGES, json!({ "infinite": true })),
        [
            "no query operation takes the `id` query parameter that plugins.reactQuery.infinite.queryParam names, so reactQuery writes no infinite queries",
        ]
    );
}

#[test]
fn an_empty_infinite_setting_is_a_config_error() {
    let check = |infinite: serde_json::Value| {
        let cfg = config(json!({
            "plugins": { "ts": true, "client": true, "reactQuery": { "infinite": infinite } }
        }));
        ReactQueryPlugin
            .check_options(&cfg)
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        check(json!({ "queryParam": "" })),
        "config: plugins.reactQuery.infinite.queryParam is empty, but it names the query parameter that takes the page"
    );
    assert_eq!(
        check(json!({ "getNextPageParam": " " })),
        "config: plugins.reactQuery.infinite.getNextPageParam is empty, but it is a TypeScript function expression"
    );
}

#[test]
fn hooks_add_suspense_and_infinite_hooks_with_their_own_keys() {
    let files = generate(
        PAGES,
        json!({ "hooks": true, "suspense": {}, "infinite": cursor_paging() }),
    );
    let file = &files["hooks/listPets.ts"];
    assert!(file.starts_with(
        "import type { QueryClient, QueryKey, InfiniteData, UseQueryOptions, UseQueryResult, UseSuspenseQueryOptions, UseSuspenseQueryResult, UseInfiniteQueryOptions, UseInfiniteQueryResult, UseSuspenseInfiniteQueryOptions, UseSuspenseInfiniteQueryResult } from '@tanstack/react-query';
import type { Options, ResponseErrorOf, UnwrappedResult } from '../.specmint/client';
import type { ListPetsOptions, ListPetsResponses } from '../types';
import { queryOptions, infiniteQueryOptions, useQuery, useSuspenseQuery, useInfiniteQuery, useSuspenseInfiniteQuery } from '@tanstack/react-query';
"
    ));
    assert!(file.contains(
        "export const listPetsSuspenseQueryKey = (options: ListPetsOptions = {}) => [{ url: '/pets' }, ...(options.query ? [options.query] : [])] as const;"
    ));
    assert!(file.contains(
        "export function useListPetsSuspense<TData = UnwrappedResult<ListPetsResponses>, TQueryKey extends QueryKey = ListPetsSuspenseQueryKey>(
  options: Options<ListPetsOptions> = {},
  hookOptions: {
    query?: Partial<Omit<UseSuspenseQueryOptions<UnwrappedResult<ListPetsResponses>, ResponseErrorOf<ListPetsResponses> | Error, TData, TQueryKey>, 'queryFn'>> & { client?: QueryClient };
    client?: Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>;
  } = {},
): UseSuspenseQueryResult<TData, ResponseErrorOf<ListPetsResponses> | Error> & { queryKey: TQueryKey } {
  const { query: { client: queryClient, ...queryConfig } = {}, client: config } = hookOptions;
  const factory = listPetsSuspenseQueryOptions<TData, TQueryKey>({ ...config, ...options });
  const queryKey = (queryConfig.queryKey ?? factory.queryKey) as TQueryKey;
  return Object.assign(useSuspenseQuery({ ...factory, ...queryConfig, queryKey } as UseSuspenseQueryOptions<UnwrappedResult<ListPetsResponses>, ResponseErrorOf<ListPetsResponses> | Error, TData, TQueryKey>, queryClient), { queryKey });
}
"
    ));
    let page = "NonNullable<NonNullable<ListPetsOptions['query']>['cursor']> | null";
    assert!(file.ends_with(&format!(
        "export function useListPetsSuspenseInfinite<TData = InfiniteData<UnwrappedResult<ListPetsResponses>, {page}>, TQueryKey extends QueryKey = ListPetsSuspenseInfiniteQueryKey>(
  options: Options<ListPetsOptions> = {{}},
  hookOptions: {{
    query?: Partial<Omit<UseSuspenseInfiniteQueryOptions<UnwrappedResult<ListPetsResponses>, ResponseErrorOf<ListPetsResponses> | Error, TData, TQueryKey, {page}>, 'queryFn'>> & {{ client?: QueryClient }};
    client?: Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>;
  }} = {{}},
): UseSuspenseInfiniteQueryResult<TData, ResponseErrorOf<ListPetsResponses> | Error> & {{ queryKey: TQueryKey }} {{
  const {{ query: {{ client: queryClient, ...queryConfig }} = {{}}, client: config }} = hookOptions;
  const factory = listPetsSuspenseInfiniteQueryOptions<TData, TQueryKey>({{ ...config, ...options }});
  const queryKey = (queryConfig.queryKey ?? factory.queryKey) as TQueryKey;
  return Object.assign(useSuspenseInfiniteQuery({{ ...factory, ...queryConfig, queryKey }} as UseSuspenseInfiniteQueryOptions<UnwrappedResult<ListPetsResponses>, ResponseErrorOf<ListPetsResponses> | Error, TData, TQueryKey, {page}>, queryClient), {{ queryKey }});
}}
"
    )));
    assert!(file.contains("export function useListPetsInfinite<"));
    assert!(file.contains("export const listPetsSuspenseInfiniteQueryKey = (options: ListPetsOptions = {}) => [{ url: '/pets', infinite: true }"));
    assert!(files["hooks/index.ts"].contains(
        "export { listPetsQueryKey, listPetsQueryOptions, useListPets, listPetsSuspenseQueryKey, listPetsSuspenseQueryOptions, useListPetsSuspense, listPetsInfiniteQueryKey, listPetsInfiniteQueryOptions, useListPetsInfinite, listPetsSuspenseInfiniteQueryKey, listPetsSuspenseInfiniteQueryOptions, useListPetsSuspenseInfinite } from './listPets';
export type { ListPetsQueryKey, ListPetsSuspenseQueryKey, ListPetsInfiniteQueryKey, ListPetsSuspenseInfiniteQueryKey } from './listPets';
"
    ));
    assert!(!files["hooks/listTags.ts"].contains("Infinite"));
}

#[test]
fn suspense_without_hooks_writes_nothing_and_says_so() {
    let files = generate(PETSTORE, json!({ "suspense": true }));
    assert!(files.values().all(|file| !file.contains("Suspense")));
    assert_eq!(
        warnings(PETSTORE, json!({ "suspense": true })),
        [
            "plugins.reactQuery.suspense needs plugins.reactQuery.hooks, since suspense queries are read through hooks, so reactQuery writes no suspense hooks; switch on hooks",
        ]
    );
    assert!(warnings(PETSTORE, json!({ "suspense": true, "hooks": true })).is_empty());
}

#[test]
fn a_full_return_type_resolves_to_the_whole_result_with_typed_headers() {
    let files = generate(PETSTORE, json!({ "returnType": "full", "hooks": true }));
    let login = &files["hooks/loginUser.ts"];
    assert!(login.starts_with(
        "import type { QueryClient, QueryKey, UseQueryOptions, UseQueryResult } from '@tanstack/react-query';
import type { Options, ResponseErrorOf, RequestResult } from '../.specmint/client';
import type { LoginUserOptions, LoginUserResponses, LoginUserStatus200Headers } from '../types';
"
    ));
    assert!(login.contains(
        "  return queryOptions<RequestResult<LoginUserResponses, true, { '200': LoginUserStatus200Headers }>, ResponseErrorOf<LoginUserResponses> | Error, TData, TQueryKey>({
    queryKey: loginUserQueryKey(options) as QueryKey as TQueryKey,
    queryFn: ({ signal }) => loginUser({ ...options, signal, throwOnError: true }),
"
    ));
    assert!(files["hooks/addPet.ts"].contains(
        "  return mutationOptions<RequestResult<AddPetResponses, true>, ResponseErrorOf<AddPetResponses> | Error, AddPetOptions, TContext>({
    mutationKey: addPetMutationKey(),
    mutationFn: (variables) => addPet({ ...config, ...variables, throwOnError: true }),
"
    ));
    let plain = &generate_with(
        PETSTORE,
        json!({ "returnType": "plain" }),
        json!({ "returnType": "full" }),
    )["hooks/getPetById.ts"];
    assert!(plain.contains(
        "    queryFn: ({ signal }) => getPetById({ ...options, signal, throwOnError: true }),\n"
    ));
}

#[test]
fn a_full_return_type_pages_through_the_result_data() {
    let file = &generate(
        PAGES,
        json!({ "returnType": "full", "infinite": cursor_paging() }),
    )["hooks/listPets.ts"];
    assert!(file.contains(
        "import type { ListPetsOptions, ListPetsResponses, ListPetsStatus200Headers } from '../types';"
    ));
    assert!(
        file.contains("    getNextPageParam: (lastPage) => lastPage.data?.['meta']?.['next'],\n")
    );
    let count = &generate(
        PAGES,
        json!({ "returnType": "full", "infinite": { "queryParam": "page" } }),
    )["hooks/listTags.ts"];
    assert!(count.contains(
        "Array.isArray(lastPage.data) && lastPage.data.length === 0 ? undefined : lastPageParam + 1"
    ));
}

#[test]
fn a_full_return_type_with_a_data_client_is_a_config_error() {
    let cfg = config(json!({
        "plugins": { "ts": true, "client": { "returnType": "data" }, "reactQuery": { "returnType": "full" } }
    }));
    assert_eq!(
        ReactQueryPlugin
            .check_options(&cfg)
            .unwrap_err()
            .to_string(),
        "config: plugins.reactQuery.returnType `full` needs the client's whole result, but plugins.client.returnType is `data`, which resolves to the body alone. Set plugins.client.returnType to `full` or `plain`, or plugins.reactQuery.returnType to `data`."
    );
}

#[test]
fn a_falsy_body_stays_in_the_query_key() {
    let files = generate(METHODS, json!({ "query": { "methods": ["GET", "POST"] } }));
    assert!(
        files["hooks/createThing.ts"]
            .contains("...(options.body !== undefined ? [options.body] : [])")
    );
}

#[test]
fn a_page_parameter_and_cursor_behind_refs_are_followed() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /items:
    get:
      operationId: listItems
      parameters: [{ name: after, in: query, schema: { $ref: '#/components/schemas/Cursor' } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: '#/components/schemas/Page' } } } }
components:
  schemas:
    Cursor: { type: string }
    Links:
      type: object
      properties:
        next: { $ref: '#/components/schemas/Cursor' }
    Page:
      allOf:
        - type: object
          properties:
            items: { type: array, items: { type: string } }
        - type: object
          properties:
            links: { $ref: '#/components/schemas/Links' }
"##;
    let infinite = json!({ "infinite": { "queryParam": "after", "initialPageParam": "", "nextParam": "links.next" } });
    assert!(warnings(yaml, infinite.clone()).is_empty());
    assert!(generate(yaml, infinite)["hooks/listItems.ts"].contains(
        "    initialPageParam: '',\n    getNextPageParam: (lastPage) => lastPage?.['links']?.['next'],\n"
    ));
}

const LEAVES: &str = r##"
openapi: 3.0.3
info: { title: leaves, version: "1" }
paths:
  /optional:
    get:
      operationId: optionalString
      parameters: [{ name: cursor, in: query, schema: { type: string } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { next: { type: string } } } } } }
  /nullable:
    get:
      operationId: nullableString
      parameters: [{ name: cursor, in: query, schema: { type: string } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, required: [next], properties: { next: { type: string, nullable: true } } } } } }
  /object:
    get:
      operationId: objectLeaf
      parameters: [{ name: cursor, in: query, schema: { type: string } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { next: { type: object, properties: { id: { type: string } } } } } } } }
  /array:
    get:
      operationId: arrayLeaf
      parameters: [{ name: cursor, in: query, schema: { type: string } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { next: { type: array, items: { type: string } } } } } } }
  /union:
    get:
      operationId: unionLeaf
      parameters: [{ name: cursor, in: query, schema: { type: string } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { next: { oneOf: [{ type: string }, { type: integer }] } } } } } }
  /wide:
    get:
      operationId: enumParam
      parameters: [{ name: cursor, in: query, schema: { type: string, enum: [a, b] } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { next: { type: string } } } } } }
  /subset:
    get:
      operationId: enumSubset
      parameters: [{ name: cursor, in: query, schema: { type: string, enum: [a, b, c] } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { next: { type: string, enum: [a, b] } } } } } }
  /named:
    get:
      operationId: namedEnum
      parameters: [{ name: cursor, in: query, schema: { $ref: "#/components/schemas/Status" } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { next: { $ref: "#/components/schemas/Status" } } } } } }
  /indexed:
    get:
      operationId: indexSignature
      parameters: [{ name: cursor, in: query, schema: { type: string } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { count: { type: integer } }, additionalProperties: { type: string } } } } }
  /text:
    get:
      operationId: textBody
      parameters: [{ name: cursor, in: query, schema: { type: string } }]
      responses:
        "200": { description: ok, content: { text/plain: { schema: { type: object, properties: { next: { type: string } } } } } }
  /empty:
    get:
      operationId: noContent
      parameters: [{ name: cursor, in: query, schema: { type: string } }]
      responses:
        "200": { description: ok }
components:
  schemas:
    Status: { type: string, enum: [a, b] }
"##;

fn infinite_ids(files: &BTreeMap<String, String>) -> Vec<&str> {
    files
        .iter()
        .filter(|(_, file)| file.contains("infiniteQueryOptions<"))
        .filter_map(|(path, _)| path.strip_prefix("hooks/")?.strip_suffix(".ts"))
        .collect()
}

#[test]
fn a_page_param_path_is_written_only_where_its_type_fits_the_query_parameter() {
    for option in ["nextParam", "previousParam"] {
        let mut infinite = json!({ "queryParam": "cursor", "initialPageParam": null, "getNextPageParam": "() => undefined" });
        if option == "nextParam" {
            infinite = json!({ "queryParam": "cursor", "initialPageParam": null });
        }
        infinite[option] = json!("next");
        for return_type in ["data", "full"] {
            let settings = json!({ "infinite": infinite, "returnType": return_type });
            let files = generate_with(LEAVES, json!({ "returnType": "full" }), settings.clone());
            assert_eq!(
                infinite_ids(&files),
                [
                    "enumSubset",
                    "namedEnum",
                    "nullableString",
                    "optionalString"
                ],
                "{settings}"
            );
        }
        let skip = |id: &str, problem: &str| {
            format!(
                "reactQuery writes no infinite query for {id}: plugins.reactQuery.infinite.{option} `next` {problem}"
            )
        };
        let string = "in its response, but the page query parameter is a string";
        assert_eq!(
            warnings(LEAVES, json!({ "infinite": infinite })),
            [
                skip("objectLeaf", &format!("is an object {string}")),
                skip("arrayLeaf", &format!("is an array {string}")),
                skip("unionLeaf", &format!("is a union {string}")),
                skip(
                    "enumParam",
                    "is a string in its response, but the page query parameter is an enum"
                ),
                skip("indexSignature", &format!("is a union {string}")),
                skip("textBody", "is not in its response"),
                skip(
                    "noContent",
                    "reads the response, but the operation's success response has no content"
                ),
            ]
        );
    }
}

#[test]
fn a_path_that_a_page_param_function_replaces_is_reported_and_not_checked() {
    let infinite = json!({
        "queryParam": "cursor",
        "initialPageParam": null,
        "nextParam": "nowhere",
        "previousParam": "nowhere",
        "getNextPageParam": "() => undefined",
        "getPreviousPageParam": "() => undefined",
    });
    assert_eq!(
        warnings(PAGES, json!({ "infinite": infinite })),
        [
            "plugins.reactQuery.infinite.nextParam is ignored, since plugins.reactQuery.infinite.getNextPageParam is set and is written instead; remove one of the two",
            "plugins.reactQuery.infinite.previousParam is ignored, since plugins.reactQuery.infinite.getPreviousPageParam is set and is written instead; remove one of the two",
        ]
    );
    let file = &generate(PAGES, json!({ "infinite": infinite }))["hooks/listPets.ts"];
    assert!(file.contains("getNextPageParam: () => undefined,"));
    assert!(!file.contains("nowhere"));
}

#[test]
fn paging_over_a_response_with_no_content_is_reported() {
    let only_empty = |yaml: &str, infinite: serde_json::Value| {
        warnings(yaml, json!({ "infinite": infinite }))
            .into_iter()
            .filter(|warning| warning.starts_with("noContent:"))
            .collect::<Vec<_>>()
    };
    let counted = LEAVES.replace(
        "operationId: noContent\n      parameters: [{ name: cursor, in: query, schema: { type: string } }]",
        "operationId: noContent\n      parameters: [{ name: cursor, in: query, schema: { type: integer } }]",
    );
    assert_eq!(
        only_empty(&counted, json!({ "queryParam": "cursor" })),
        [
            "noContent: its success response has no content, so its infinite query pages over nothing and, counting pages, never runs out of them"
        ]
    );
    assert_eq!(
        only_empty(
            LEAVES,
            json!({ "queryParam": "cursor", "initialPageParam": null, "getNextPageParam": "() => undefined" })
        ),
        [
            "noContent: its success response has no content, so its infinite query pages over nothing"
        ]
    );
}

#[test]
fn a_typescript_enum_page_param_starts_from_its_member() {
    let files = files(
        &[&ClientPlugin, &ReactQueryPlugin],
        &spec(LEAVES),
        &config(json!({ "plugins": {
            "ts": { "enum": { "type": "enum" } },
            "client": true,
            "reactQuery": { "infinite": { "queryParam": "cursor", "initialPageParam": "a", "getNextPageParam": "() => undefined" } },
        } })),
    );
    let named = &files["hooks/namedEnum.ts"];
    assert!(
        named.contains("import { Status } from '../types';"),
        "{named}"
    );
    assert!(named.contains("initialPageParam: Status.a,"), "{named}");
    let inline = &files["hooks/enumParam.ts"];
    assert!(
        inline.contains("import { EnumParamQueryCursor } from '../types';"),
        "{inline}"
    );
    assert!(
        inline.contains("initialPageParam: EnumParamQueryCursor.a,"),
        "{inline}"
    );
}

#[test]
fn inline_operation_types_are_declared_in_each_hook_file() {
    let files = files(
        &[&ClientPlugin, &ReactQueryPlugin],
        &spec(PAGES),
        &config(json!({ "plugins": {
            "ts": { "operations": "inline" },
            "client": { "returnType": "full" },
            "reactQuery": { "hooks": true, "suspense": true, "returnType": "full", "infinite": cursor_paging() },
        } })),
    );
    let file = &files["hooks/listPets.ts"];
    assert!(file.contains("\ntype ListPetsOptions = {"), "{file}");
    assert!(file.contains("\ntype ListPetsResponses = {"), "{file}");
    assert!(
        file.contains("\ntype ListPetsStatus200Headers = {"),
        "{file}"
    );
    assert!(
        file.contains("import type * as types from '../types';"),
        "{file}"
    );
    assert!(!file.contains("import type { ListPets"), "{file}");
}

fn paged_spec(operations: &[(&str, &str, &str)]) -> String {
    let mut yaml = String::from(
        "openapi: 3.0.3\ninfo: { title: paged, version: \"1\" }\ncomponents:\n  schemas:\n    Int: { type: integer }\n    Level: { type: integer, enum: [1, 2] }\npaths:\n",
    );
    for (id, parameter, body) in operations {
        yaml.push_str(&format!(
            "  /{id}:\n    get:\n      operationId: {id}\n      parameters: [{{ name: cursor, in: query, {parameter} }}]\n      responses:\n        \"200\": {{ description: ok, content: {{ application/json: {{ schema: {body} }} }} }}\n"
        ));
    }
    yaml
}

fn paged(
    yaml: &str,
    ts: &serde_json::Value,
    adapter: &serde_json::Value,
    infinite: &serde_json::Value,
) -> (BTreeMap<String, String>, Vec<String>) {
    let parsed = spec(yaml);
    let cfg = config(json!({
        "adapter": adapter,
        "plugins": { "ts": ts, "client": true, "reactQuery": { "infinite": infinite } },
    }));
    let naming = Naming::new(cfg.naming.clone()).unwrap();
    let ctx = PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    let warnings = ReactQueryPlugin
        .warnings(&ctx, &["ts", "client", "reactQuery"])
        .unwrap();
    (
        files(&[&ClientPlugin, &ReactQueryPlugin], &parsed, &cfg),
        warnings,
    )
}

const TEXT_PAGE: &str = "{ type: object, properties: { next: { type: string }, maybe: { type: string, nullable: true } } }";

#[test]
fn a_required_page_param_is_never_sent_as_undefined() {
    let yaml = paged_spec(&[
        (
            "strict",
            "required: true, schema: { type: string }",
            TEXT_PAGE,
        ),
        (
            "loose",
            "required: true, schema: { type: string, nullable: true }",
            TEXT_PAGE,
        ),
    ]);
    for next in ["next", "maybe"] {
        let infinite =
            json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": next });
        let (files, warnings) = paged(&yaml, &json!(true), &json!({}), &infinite);
        assert_eq!(infinite_ids(&files), ["loose"]);
        assert_eq!(
            warnings,
            [
                "reactQuery writes no infinite query for strict: its `cursor` query parameter is required, so no page can be asked for without it; set plugins.reactQuery.infinite.initialPageParam to a value"
            ]
        );
        assert!(
            files["hooks/loose.ts"].contains("cursor: pageParam } as NonNullable<"),
            "{}",
            files["hooks/loose.ts"]
        );
        let infinite = json!({ "queryParam": "cursor", "initialPageParam": "", "nextParam": next });
        let (files, warnings) = paged(&yaml, &json!(true), &json!({}), &infinite);
        assert_eq!(infinite_ids(&files), ["loose", "strict"]);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(files["hooks/strict.ts"].contains("cursor: pageParam } as NonNullable<"));
    }
}

#[test]
fn a_required_page_param_behind_an_all_of_holds_null_only_if_every_part_does() {
    let yaml = paged_spec(&[
        (
            "described",
            "required: true, schema: { allOf: [{ type: string }, { description: page }] }",
            TEXT_PAGE,
        ),
        (
            "nullable",
            "required: true, schema: { allOf: [{ type: string, nullable: true }, { description: page }] }",
            TEXT_PAGE,
        ),
    ]);
    let infinite = json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "next" });
    let (files, warnings) = paged(&yaml, &json!(true), &json!({}), &infinite);
    assert_eq!(infinite_ids(&files), ["nullable"]);
    assert_eq!(
        warnings,
        [
            "reactQuery writes no infinite query for described: its `cursor` query parameter is required, so no page can be asked for without it; set plugins.reactQuery.infinite.initialPageParam to a value"
        ]
    );
    let infinite = json!({ "queryParam": "cursor", "initialPageParam": "", "nextParam": "next" });
    let (files, warnings) = paged(&yaml, &json!(true), &json!({}), &infinite);
    assert_eq!(infinite_ids(&files), ["described", "nullable"]);
    assert!(warnings.is_empty(), "{warnings:?}");
}

const WRAPPED: &str = r##"
    NullableText: { type: string, nullable: true }
    NullableLevel: { type: string, nullable: true, enum: [a, b, null] }
    NullableUnion: { nullable: true, oneOf: [{ type: string }, { type: integer }] }
    NullableTree: { nullable: true, oneOf: [{ type: string }, { type: array, items: { $ref: "#/components/schemas/NullableTree" } }] }
    Key: { type: object, properties: { k: { type: string } } }
    LooseKey: { type: object, properties: { k: { type: string, nullable: true } } }
    Extra: { type: object, properties: { j: { type: integer } } }
    Filter: { type: object, nullable: true, properties: { k: { type: string } } }
    Cat: { type: object, required: [t], properties: { t: { type: string } } }
    Dog: { type: object, required: [t], properties: { t: { type: string } } }
    NullablePet:
      nullable: true
      oneOf: [{ $ref: "#/components/schemas/Cat" }, { $ref: "#/components/schemas/Dog" }]
      discriminator: { propertyName: t }
"##;

fn wrapped_spec(operations: &[(&str, &str, &str)]) -> String {
    paged_spec(operations).replacen("\npaths:\n", &format!("{WRAPPED}paths:\n"), 1)
}

#[test]
fn a_next_value_of_the_same_type_as_the_page_parameter_fits_it() {
    let described = |name: &str| {
        format!("{{ allOf: [{{ $ref: '#/components/schemas/{name}' }}, {{ description: page }}] }}")
    };
    let shapes = [
        ("nullableEnum", described("NullableLevel")),
        ("nullableUnion", described("NullableUnion")),
        ("nullablePet", described("NullablePet")),
        ("nullableTree", described("NullableTree")),
        (
            "list",
            format!("{{ type: array, items: {} }}", described("NullableText")),
        ),
        (
            "map",
            format!(
                "{{ type: object, additionalProperties: {} }}",
                described("NullableText")
            ),
        ),
        (
            "field",
            format!(
                "{{ type: object, properties: {{ k: {} }} }}",
                described("NullableText")
            ),
        ),
        (
            "merged",
            "{ allOf: [{ $ref: '#/components/schemas/Cat' }, { type: object, required: [k], properties: { k: { type: string } } }, { description: page }] }".to_string(),
        ),
    ];
    let same: Vec<(&str, String, String)> = shapes
        .iter()
        .map(|(id, schema)| {
            (
                *id,
                format!("schema: {schema}"),
                format!("{{ type: object, properties: {{ next: {schema} }} }}"),
            )
        })
        .collect();
    let operations: Vec<(&str, &str, &str)> = same
        .iter()
        .map(|(id, parameter, page)| (*id, parameter.as_str(), page.as_str()))
        .collect();
    let yaml = wrapped_spec(&operations);
    let infinite = json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "next" });
    let (files, warnings) = paged(&yaml, &json!(true), &json!({}), &infinite);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(infinite_ids(&files).len(), shapes.len());
}

#[test]
fn a_next_value_behind_an_all_of_that_does_not_fit_is_still_skipped() {
    let described = |name: &str| {
        format!("{{ allOf: [{{ $ref: '#/components/schemas/{name}' }}, {{ description: page }}] }}")
    };
    let page = |schema: &str| format!("{{ type: object, properties: {{ next: {schema} }} }}");
    let list = |schema: &str| format!("{{ type: array, items: {schema} }}");
    let nullable_items = page(&list(&described("NullableText")));
    let union = page(&described("NullableUnion"));
    let cat = page("{ allOf: [{ $ref: '#/components/schemas/Cat' }, { description: page }] }");
    let yaml = wrapped_spec(&[
        (
            "nullItems",
            "schema: { type: array, items: { type: string } }",
            &nullable_items,
        ),
        ("wideUnion", "schema: { type: string }", &union),
        (
            "missingField",
            "schema: { type: object, required: [t, k], properties: { t: { type: string }, k: { type: string } } }",
            &cat,
        ),
    ]);
    let infinite = json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "next" });
    let (files, warnings) = paged(&yaml, &json!(true), &json!({}), &infinite);
    assert_eq!(infinite_ids(&files), Vec::<&str>::new());
    assert_eq!(warnings.len(), 3, "{warnings:?}");
}

#[test]
fn a_next_value_with_a_part_that_conflicts_with_the_page_parameter_is_skipped() {
    let part = |name: &str| format!("{{ $ref: '#/components/schemas/{name}' }}");
    for (first, second) in [("LooseKey", "Extra"), ("Extra", "LooseKey")] {
        let page = format!(
            "{{ type: object, properties: {{ next: {{ allOf: [{}, {}] }} }} }}",
            part(first),
            part(second)
        );
        let filter = format!("schema: {}", part("Filter"));
        let either = format!(
            "schema: {{ oneOf: [{}, {{ type: integer }}] }}",
            part("Key")
        );
        let yaml = wrapped_spec(&[("filter", &filter, &page), ("either", &either, &page)]);
        let infinite =
            json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "next" });
        let (files, warnings) = paged(&yaml, &json!(true), &json!({}), &infinite);
        assert_eq!(infinite_ids(&files), Vec::<&str>::new(), "{page}");
        assert_eq!(warnings.len(), 2, "{warnings:?}");
    }
}

#[test]
fn an_all_of_that_only_adds_constraints_is_paged_as_its_type() {
    let yaml = paged_spec(&[
        (
            "described",
            "schema: { allOf: [{ $ref: '#/components/schemas/Int' }, { description: page }] }",
            "{ type: array, items: { type: string } }",
        ),
        (
            "bounded",
            "schema: { allOf: [{ $ref: '#/components/schemas/Int' }, { minimum: 0 }] }",
            "{ type: array, items: { type: string } }",
        ),
    ]);
    for unknown in ["unknown", "any"] {
        let adapter = json!({ "unknownType": unknown, "emptySchemaType": unknown });
        let (files, warnings) = paged(
            &yaml,
            &json!(true),
            &adapter,
            &json!({ "queryParam": "cursor" }),
        );
        assert!(warnings.is_empty(), "{unknown}: {warnings:?}");
        assert_eq!(infinite_ids(&files), ["bounded", "described"], "{unknown}");
    }
}

#[test]
fn a_number_fits_a_numeric_typescript_enum_and_the_other_way_round() {
    let next = |schema: &str| format!("{{ type: object, properties: {{ next: {schema} }} }}");
    let named = next("{ $ref: '#/components/schemas/Level' }");
    let literals = next("{ type: integer, enum: [1, 2] }");
    let other = next("{ type: integer, enum: [1, 3] }");
    let inline = "schema: { type: integer, enum: [1, 2] }";
    let yaml = paged_spec(&[
        (
            "literalsIntoEnum",
            "schema: { $ref: '#/components/schemas/Level' }",
            &literals,
        ),
        ("enumIntoLiterals", inline, &named),
        ("unlisted", inline, &other),
    ]);
    let infinite = json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "next" });
    for style in ["enum", "constEnum", "asConst", "literal"] {
        for operations in ["export", "inline"] {
            let ts = json!({ "enum": { "type": style }, "operations": operations });
            let (files, warnings) = paged(&yaml, &ts, &json!({}), &infinite);
            let two_enums = operations == "export" && matches!(style, "enum" | "constEnum");
            let written: &[&str] = if two_enums {
                &["literalsIntoEnum"]
            } else {
                &["enumIntoLiterals", "literalsIntoEnum"]
            };
            assert_eq!(infinite_ids(&files), written, "{ts}: {warnings:?}");
        }
    }
}

#[test]
fn a_page_param_path_reads_an_element_of_an_array() {
    let item = "{ type: object, required: [id], properties: { id: { type: string } } }";
    let wrapped = format!(
        "{{ type: object, required: [data], properties: {{ data: {{ type: array, items: {item} }} }} }}"
    );
    let strings = "{ type: array, items: { type: string } }";
    let text = "schema: { type: string }";
    for (path, id, body) in [
        ("data.0.id", "nested", wrapped.as_str()),
        ("0", "root", strings),
    ] {
        let yaml = paged_spec(&[(id, text, body)]);
        let infinite =
            json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": path });
        let (files, warnings) = paged(&yaml, &json!(true), &json!({}), &infinite);
        assert!(warnings.is_empty(), "{path}: {warnings:?}");
        assert_eq!(infinite_ids(&files), [id]);
        for wrong in ["01", "-1", "first"] {
            let path = path.replace('0', wrong);
            let infinite =
                json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": path });
            let (files, _) = paged(&yaml, &json!(true), &json!({}), &infinite);
            assert!(infinite_ids(&files).is_empty(), "{path}");
        }
    }
}

#[test]
fn a_bigint_page_param_counts_in_bigints() {
    let strings = "{ type: array, items: { type: string } }";
    let next = "{ type: object, properties: { small: { type: integer, format: int32 }, big: { type: integer, format: int64 } } }";
    let adapter = json!({ "integerType": "bigint" });
    let counted = paged_spec(&[(
        "counted",
        "schema: { type: integer, format: int64 }",
        strings,
    )]);
    let (files, warnings) = paged(
        &counted,
        &json!(true),
        &adapter,
        &json!({ "queryParam": "cursor" }),
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    let file = &files["hooks/counted.ts"];
    for line in [
        "initialPageParam: BigInt(0),",
        "lastPageParam + BigInt(1)",
        "firstPageParam <= BigInt(0) ? undefined : firstPageParam - BigInt(1)",
    ] {
        assert!(file.contains(line), "{line} is not in\n{file}");
    }
    let read = paged_spec(&[("read", "schema: { type: integer, format: int64 }", next)]);
    let infinite = json!({ "queryParam": "cursor", "nextParam": "big" });
    let (files, warnings) = paged(&read, &json!(true), &adapter, &infinite);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(files["hooks/read.ts"].contains("initialPageParam: BigInt(0),"));
    let infinite = json!({ "queryParam": "cursor", "nextParam": "small" });
    let (_, warnings) = paged(&read, &json!(true), &adapter, &infinite);
    assert_eq!(
        warnings,
        [
            "reactQuery writes no infinite query for read: plugins.reactQuery.infinite.nextParam `small` is a number in its response, but the page query parameter is a bigint"
        ]
    );
}

#[test]
fn a_date_page_param_is_read_from_a_date_and_not_counted() {
    let next = "{ type: object, properties: { until: { type: string, format: date-time }, label: { type: string } } }";
    let yaml = paged_spec(&[("dated", "schema: { type: string, format: date-time }", next)]);
    let adapter = json!({ "dateType": "date" });
    let infinite =
        json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "until" });
    let (files, warnings) = paged(&yaml, &json!(true), &adapter, &infinite);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(infinite_ids(&files), ["dated"]);
    let infinite =
        json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "label" });
    let (_, warnings) = paged(&yaml, &json!(true), &adapter, &infinite);
    assert_eq!(
        warnings,
        [
            "reactQuery writes no infinite query for dated: plugins.reactQuery.infinite.nextParam `label` is a string in its response, but the page query parameter is a Date"
        ]
    );
    let (files, _) = paged(
        &yaml,
        &json!(true),
        &adapter,
        &json!({ "queryParam": "cursor" }),
    );
    assert!(infinite_ids(&files).is_empty());
    let required = paged_spec(&[(
        "dated",
        "required: true, schema: { type: string, format: date-time }",
        next,
    )]);
    let infinite =
        json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "until" });
    let (_, warnings) = paged(&required, &json!(true), &adapter, &infinite);
    assert_eq!(
        warnings,
        [
            "reactQuery writes no infinite query for dated: its `cursor` query parameter is required, so no page can be asked for without it, and plugins.reactQuery.infinite.initialPageParam cannot hold a Date"
        ]
    );
}

#[test]
fn hooks_differ_only_in_where_the_client_types_come_from_whichever_runtime_sends() {
    let fetch = generate_with(PETSTORE, json!(true), json!({ "hooks": true }));
    assert_eq!(
        generate_with(
            PETSTORE,
            json!({ "transport": "axios" }),
            json!({ "hooks": true })
        ),
        fetch
    );
    let custom = generate_with(
        PETSTORE,
        json!({ "importPath": "../../client" }),
        json!({ "hooks": true }),
    );
    assert_eq!(
        custom["hooks/getPetById.ts"],
        fetch["hooks/getPetById.ts"].replace("'../.specmint/client'", "'../../client'")
    );
}

#[test]
fn a_relative_import_path_is_rewritten_for_hooks_in_a_folder_of_another_depth() {
    for (import_path, hooks_folder, expected) in [
        ("../../client.ts", "hooks", "../../client.ts"),
        (
            "../../client.ts",
            "api/react/hooks",
            "../../../../client.ts",
        ),
        ("../http/client", "http/hooks", "../client"),
        ("./http", "hooks", "../clients/http"),
        ("..", "api/hooks", "../.."),
        (".", "api/hooks", "../../clients"),
        ("..", "hooks", ".."),
        (".", "hooks", "../clients"),
        ("../../client", "../sib/hooks", "../../client"),
        ("../local", "../sib/hooks", "../../gen/local"),
        ("@app/client", "api/react/hooks", "@app/client"),
    ] {
        let files = files(
            &[&ClientPlugin, &ReactQueryPlugin],
            &spec(PETSTORE),
            &rooted(json!({ "plugins": {
                "ts": true,
                "client": { "importPath": import_path },
                "reactQuery": { "hooks": true, "output": { "path": hooks_folder } },
            } })),
        );
        let hook = &files[&format!("{hooks_folder}/getPetById.ts")];
        assert!(
            hook.contains(&format!(
                "import type {{ Options, ResponseErrorOf, UnwrappedResult }} from '{expected}';"
            )),
            "{import_path} from {hooks_folder}: {hook}"
        );
    }
}

#[test]
fn hooks_outside_the_output_root_import_back_into_it() {
    for (folder, up) in [
        ("../sib/hooks", "../../gen"),
        ("../../hooks", "../src/gen"),
        ("../gen/hooks", ".."),
        ("inner/../hooks", ".."),
    ] {
        let files = files(
            &[&ClientPlugin, &ReactQueryPlugin],
            &spec(PETSTORE),
            &rooted(json!({ "plugins": {
                "ts": true,
                "client": true,
                "reactQuery": { "output": { "path": folder } },
            } })),
        );
        let hook = &files[&format!("{folder}/getPetById.ts")];
        for file in ["types", ".specmint/client", "clients/getPetById"] {
            assert!(
                hook.contains(&format!("from '{up}/{file}';")),
                "{folder} {file}: {hook}"
            );
        }
    }
}

#[test]
fn object_page_params_are_written_only_where_typescript_accepts_the_next_value() {
    let object =
        |name: &str| format!("{{ type: object, properties: {{ {name}: {{ type: string }} }} }}");
    let map = "{ type: object, additionalProperties: { type: string } }".to_string();
    let page = |next: &str| format!("{{ type: object, properties: {{ next: {next} }} }}");
    let shapes = [
        ("disjoint", object("k"), object("j")),
        ("same", object("k"), object("k")),
        ("objectNextForMap", map.clone(), object("k")),
        ("mapNextForObject", object("k"), map.clone()),
        (
            "fewerKeys",
            "{ type: object, properties: { k: { type: string }, j: { type: string } } }".to_string(),
            object("k"),
        ),
        (
            "unionWithObject",
            map,
            "{ allOf: [{ oneOf: [{ type: string }, { type: integer }] }, { type: object, properties: { k: { type: string } } }] }".to_string(),
        ),
    ];
    let shapes: Vec<(&str, String, String)> = shapes
        .iter()
        .map(|(id, parameter, next)| (*id, format!("schema: {parameter}"), page(next)))
        .collect();
    let operations: Vec<(&str, &str, &str)> = shapes
        .iter()
        .map(|(id, parameter, body)| (*id, parameter.as_str(), body.as_str()))
        .collect();
    let yaml = paged_spec(&operations);
    let infinite = json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "next" });
    for (optional_type, written) in [
        (
            "questionToken",
            vec!["fewerKeys", "mapNextForObject", "objectNextForMap", "same"],
        ),
        ("undefined", vec!["same"]),
        (
            "questionTokenAndUndefined",
            vec!["fewerKeys", "mapNextForObject", "same"],
        ),
    ] {
        let (files, warnings) = paged(
            &yaml,
            &json!({ "optionalType": optional_type }),
            &json!({}),
            &infinite,
        );
        let mut ids = infinite_ids(&files);
        ids.sort_unstable();
        assert_eq!(ids, written, "{optional_type}");
        assert_eq!(warnings.len(), shapes.len() - written.len(), "{warnings:?}");
    }
}

#[test]
fn a_next_value_behind_an_all_of_of_two_types_fits_the_same_page_parameter() {
    let all_of = |first: &str, second: &str| {
        format!(
            "{{ allOf: [{{ $ref: '#/components/schemas/{first}' }}, {{ $ref: '#/components/schemas/{second}' }}] }}"
        )
    };
    let shapes = [
        ("textAndEnum", all_of("NullableText", "NullableLevel")),
        ("unionAndObject", all_of("NullableUnion", "Key")),
        ("unionTwice", all_of("NullableUnion", "NullableUnion")),
    ];
    let shapes: Vec<(&str, String, String)> = shapes
        .iter()
        .map(|(id, schema)| {
            (
                *id,
                format!("schema: {schema}"),
                format!("{{ type: object, properties: {{ next: {schema} }} }}"),
            )
        })
        .collect();
    let operations: Vec<(&str, &str, &str)> = shapes
        .iter()
        .map(|(id, parameter, body)| (*id, parameter.as_str(), body.as_str()))
        .collect();
    let infinite = json!({ "queryParam": "cursor", "initialPageParam": null, "nextParam": "next" });
    let (files, warnings) = paged(
        &wrapped_spec(&operations),
        &json!(true),
        &json!({}),
        &infinite,
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(infinite_ids(&files).len(), shapes.len());
}

#[test]
fn an_initial_page_param_object_names_every_key_that_may_not_be_left_out() {
    let yaml = paged_spec(&[(
        "filtered",
        "schema: { type: object, properties: { k: { type: string } } }",
        TEXT_PAGE,
    )]);
    let infinite = json!({ "queryParam": "cursor", "initialPageParam": {}, "getNextPageParam": "() => undefined" });
    for (optional_type, written) in [("questionToken", 1), ("undefined", 0)] {
        let (files, _) = paged(
            &yaml,
            &json!({ "optionalType": optional_type }),
            &json!({}),
            &infinite,
        );
        assert_eq!(infinite_ids(&files).len(), written, "{optional_type}");
    }
}
