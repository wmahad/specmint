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
  const factory = getPetByIdQueryOptions<TData>({ ...config, ...options });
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
    assert!(
        files["hooks/createThing.ts"]
            .contains("[{ url: '/things' }, ...(options.body ? [options.body] : [])] as const")
    );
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
            "readA and searchA have the same reactQuery query key for '/a', since keys carry no method, so they can share one cache entry",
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
