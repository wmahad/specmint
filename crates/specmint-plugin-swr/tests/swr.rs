use std::collections::BTreeMap;

use serde_json::{Value, json};
use specmint::naming::Naming;
use specmint::plugin::{Plugin, PluginContext, PluginRegistry};
use specmint::testing::{PETSTORE, config, files, spec};
use specmint_plugin_client::ClientPlugin;
use specmint_plugin_swr::SwrPlugin;
use specmint_plugin_ts::TsPlugin;
use specmint_plugin_zod::ZodPlugin;

fn generate(yaml: &str, swr: Value) -> BTreeMap<String, String> {
    generate_with(yaml, json!({ "ts": true, "client": true, "swr": swr }))
}

fn generate_with(yaml: &str, plugins: Value) -> BTreeMap<String, String> {
    files(
        &[&ClientPlugin, &SwrPlugin],
        &spec(yaml),
        &config(json!({ "plugins": plugins })),
    )
    .into_iter()
    .filter(|(path, _)| path.starts_with("hooks/"))
    .collect()
}

fn warnings(yaml: &str, swr: Value) -> Vec<String> {
    let parsed = spec(yaml);
    let cfg = config(json!({ "plugins": { "ts": true, "client": true, "swr": swr } }));
    let naming = Naming::new(cfg.naming.clone()).unwrap();
    let ctx = PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    SwrPlugin.warnings(&ctx, &["ts", "client", "swr"]).unwrap()
}

fn option_error(plugins: Value) -> String {
    SwrPlugin
        .check_options(&config(json!({ "plugins": plugins })))
        .unwrap_err()
        .to_string()
}

const THINGS: &str = r##"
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
  /things/{id}:
    get:
      operationId: getThing
      parameters: [{ name: id, in: path, required: true, schema: { type: integer, format: int64 } }]
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
  /photo:
    get:
      operationId: getPhoto
      responses:
        "200": { description: ok, content: { image/png: {} } }
        "404": { description: missing, content: { application/json: { schema: { type: string } } } }
  /report:
    get:
      operationId: getReport
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
        "400": { description: bad, content: { application/pdf: {} } }
"##;

#[test]
fn a_query_gets_a_key_helper_an_options_factory_and_a_hook() {
    assert_eq!(
        generate(PETSTORE, json!(true))["hooks/getPetById.ts"],
        "import type { SWRConfiguration, SWRResponse } from 'swr';
import type { Options, ResponseErrorOf, UnwrappedResult } from '../.specmint/client';
import type { GetPetByIdOptions, GetPetByIdResponses } from '../types';
import useSWR from 'swr';
import { getPetById } from '../clients/getPetById';

export const getPetByIdQueryKey = (options: GetPetByIdOptions) => [{ url: '/pet/:petId', params: options.path }] as const;

export type GetPetByIdQueryKey = ReturnType<typeof getPetByIdQueryKey>;

export function getPetByIdQueryOptions(options: Options<GetPetByIdOptions>) {
  return {
    fetcher: async (): Promise<UnwrappedResult<GetPetByIdResponses>> => (await getPetById({ ...options, throwOnError: true })).data,
  };
}

export function useGetPetById(
  options: Options<GetPetByIdOptions>,
  hookOptions: {
    query?: Omit<SWRConfiguration<UnwrappedResult<GetPetByIdResponses>, ResponseErrorOf<GetPetByIdResponses> | Error>, 'fetcher'>;
    client?: Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>;
    shouldFetch?: boolean;
    immutable?: boolean;
  } = {},
): SWRResponse<UnwrappedResult<GetPetByIdResponses>, ResponseErrorOf<GetPetByIdResponses> | Error> {
  const { query: queryConfig, client: config, shouldFetch = true, immutable = false } = hookOptions;
  return useSWR<UnwrappedResult<GetPetByIdResponses>, ResponseErrorOf<GetPetByIdResponses> | Error, GetPetByIdQueryKey | null>(shouldFetch ? getPetByIdQueryKey(options) : null, {
    ...(immutable ? { revalidateIfStale: false, revalidateOnFocus: false, revalidateOnReconnect: false, refreshInterval: 0 } : {}),
    ...queryConfig,
    ...getPetByIdQueryOptions({ ...config, ...options }),
  });
}
"
    );
}

#[test]
fn a_mutation_gets_a_key_helper_its_types_and_a_hook() {
    assert_eq!(
        generate(PETSTORE, json!(true))["hooks/addPet.ts"],
        "import type { SWRMutationConfiguration, SWRMutationResponse } from 'swr/mutation';
import type { Options, ResponseErrorOf, UnwrappedResult } from '../.specmint/client';
import type { AddPetOptions, AddPetResponses } from '../types';
import useSWRMutation from 'swr/mutation';
import { addPet } from '../clients/addPet';

export const addPetMutationKey = () => [{ url: '/pet' }] as const;

export type AddPetMutationKey = ReturnType<typeof addPetMutationKey>;

export type AddPetMutationArg = AddPetOptions;

export function useAddPet<TThrowOnError extends boolean = true>(
  hookOptions: {
    mutation?: Omit<SWRMutationConfiguration<UnwrappedResult<AddPetResponses>, ResponseErrorOf<AddPetResponses> | Error, AddPetMutationKey | null, AddPetMutationArg>, 'fetcher'> & { throwOnError?: TThrowOnError };
    client?: Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>;
    shouldFetch?: boolean;
  } = {},
): SWRMutationResponse<TThrowOnError extends true ? UnwrappedResult<AddPetResponses> : UnwrappedResult<AddPetResponses> | undefined, ResponseErrorOf<AddPetResponses> | Error, AddPetMutationKey | null, AddPetMutationArg> {
  const { mutation: mutationConfig, client: config, shouldFetch = true } = hookOptions;
  return useSWRMutation<UnwrappedResult<AddPetResponses>, ResponseErrorOf<AddPetResponses> | Error, AddPetMutationKey | null, AddPetMutationArg, any>(
    shouldFetch ? addPetMutationKey() : null,
    async (_key, { arg }) => (await addPet({ ...config, ...arg, throwOnError: true })).data,
    { ...mutationConfig },
  ) as SWRMutationResponse<TThrowOnError extends true ? UnwrappedResult<AddPetResponses> : UnwrappedResult<AddPetResponses> | undefined, ResponseErrorOf<AddPetResponses> | Error, AddPetMutationKey | null, AddPetMutationArg>;
}
"
    );
}

#[test]
fn a_mutation_that_requires_nothing_can_be_triggered_without_an_argument() {
    assert!(
        generate(THINGS, json!(true))["hooks/createThing.ts"]
            .contains("export type CreateThingMutationArg = CreateThingOptions | undefined;\n")
    );
}

#[test]
fn a_query_that_takes_nothing_has_a_key_helper_without_an_argument() {
    let file = &generate(THINGS, json!(true))["hooks/listThings.ts"];
    assert!(file.contains("listThingsQueryKey = () => [{ url: '/things' }] as const;"));
    assert!(file.contains("(shouldFetch ? listThingsQueryKey() : null, {"));
    assert!(file.contains("  options: Options<ListThingsOptions> = {},\n"));
}

#[test]
fn the_barrel_exports_what_each_file_exports() {
    let barrel = &generate(THINGS, json!(true))["hooks/index.ts"];
    assert!(barrel.contains(
        "export { createThingMutationKey, useCreateThing } from './createThing';
export type { CreateThingMutationKey, CreateThingMutationArg } from './createThing';
"
    ));
    assert!(barrel.contains(
        "export { getThingQueryKey, getThingQueryOptions, useGetThing } from './getThing';
export type { GetThingQueryKey } from './getThing';
"
    ));
}

#[test]
fn methods_and_import_paths_are_configurable() {
    let files = generate(
        THINGS,
        json!({
            "query": { "methods": ["get", "post"], "importPath": "./query" },
            "mutation": { "methods": ["HEAD"], "importPath": "./mutation" },
        }),
    );
    assert!(files["hooks/createThing.ts"].contains("import useSWR from './query';"));
    assert!(files["hooks/headThings.ts"].contains("import useSWRMutation from './mutation';"));
    let methods_only = generate(THINGS, json!({ "mutation": { "methods": ["POST"] } }));
    assert!(
        methods_only["hooks/createThing.ts"].contains("import useSWRMutation from 'swr/mutation';")
    );
    let off = generate(THINGS, json!({ "mutation": false }));
    assert!(!off.contains_key("hooks/createThing.ts"));
    assert!(off.contains_key("hooks/listThings.ts"));
}

#[test]
fn key_formats_reach_both_key_helpers() {
    let files = generate(
        THINGS,
        json!({
            "queryKey": { "preset": "operationId", "prefix": "app" },
            "mutationKey": { "template": ["{operationId}", "{default}"] },
        }),
    );
    assert!(
        files["hooks/getThing.ts"]
            .contains("=> ['app', { operationId: 'getThing', params: options.path }] as const;")
    );
    assert!(
        files["hooks/createThing.ts"].contains("=> ['createThing', { url: '/things' }] as const;")
    );
}

#[test]
fn a_bigint_stays_in_the_key_since_swr_hashes_it() {
    let files = files(
        &[&ClientPlugin, &SwrPlugin],
        &spec(THINGS),
        &config(json!({
            "adapter": { "integerType": "bigint" },
            "plugins": { "ts": true, "client": true, "swr": true },
        })),
    );
    let file = &files["hooks/getThing.ts"];
    assert!(file.contains("[{ url: '/things/:id', params: options.path }] as const"));
    assert!(!file.contains("bigintsAsText"));
}

#[test]
fn results_swr_cannot_compare_by_value_are_compared_by_identity() {
    let compares = |files: &BTreeMap<String, String>, name: &str| {
        files[&format!("hooks/{name}.ts")].contains("    compare: Object.is,\n")
    };
    let data = generate(THINGS, json!(true));
    assert!(compares(&data, "getPhoto"));
    assert!(!compares(&data, "getThing"));
    assert!(!compares(&data, "getReport"));
    let full = generate(THINGS, json!({ "returnType": "full" }));
    assert!(compares(&full, "getThing"));
    assert!(!compares(&full, "createThing"));
}

#[test]
fn a_response_of_any_media_type_is_compared_by_identity_when_it_can_be_a_blob() {
    let response = |content: &str| {
        let yaml = format!(
            r##"
openapi: 3.0.3
info: {{ title: t, version: "1" }}
paths:
  /a:
    get:
      operationId: getA
      responses:
        "200": {{ description: ok, content: {{ {content} }} }}
components:
  schemas:
    File: {{ type: string, format: binary }}
"##
        );
        generate(&yaml, json!(true))["hooks/getA.ts"].contains("compare: Object.is")
    };
    for content in [
        r#""*/*": { schema: { type: string, format: binary } }"#,
        r##""*/*": { schema: { $ref: "#/components/schemas/File" } }"##,
        r#""*/*": {}"#,
        r#"application/zip: { schema: { type: string, format: binary } }"#,
    ] {
        assert!(response(content), "{content}");
    }
    for content in [
        r#""*/*": { schema: { type: object, properties: { a: { type: string, format: binary } } } }"#,
        r#"application/json: { schema: { type: string, format: binary } }"#,
        "application/json: {}",
    ] {
        assert!(!response(content), "{content}");
    }
}

#[test]
fn a_data_client_is_returned_from_directly() {
    let files = generate_with(
        PETSTORE,
        json!({ "ts": true, "client": { "returnType": "data" }, "swr": true }),
    );
    assert!(files["hooks/getPetById.ts"].contains(
        "    fetcher: (): Promise<UnwrappedResult<GetPetByIdResponses>> => getPetById({ ...options, throwOnError: true }),\n"
    ));
    assert!(
        files["hooks/addPet.ts"].contains(
            "    (_key, { arg }) => addPet({ ...config, ...arg, throwOnError: true }),\n"
        )
    );
}

#[test]
fn a_full_return_type_resolves_to_the_whole_result_with_typed_headers() {
    let file = &generate(PETSTORE, json!({ "returnType": "full" }))["hooks/loginUser.ts"];
    assert!(file.contains(
        "fetcher: (): Promise<RequestResult<LoginUserResponses, true, { '200': LoginUserStatus200Headers }>> => loginUser({ ...options, throwOnError: true }),"
    ));
}

#[test]
fn a_full_return_type_with_a_data_client_is_a_config_error() {
    assert_eq!(
        option_error(
            json!({ "ts": true, "client": { "returnType": "data" }, "swr": { "returnType": "full" } })
        ),
        "config: plugins.swr.returnType `full` needs the client's whole result, but plugins.client.returnType is `data`, which resolves to the body alone. Set plugins.client.returnType to `full` or `plain`, or plugins.swr.returnType to `data`."
    );
}

#[test]
fn hooks_spread_the_custom_options_under_the_callers_options() {
    let files = generate(
        PETSTORE,
        json!({ "customOptions": { "importPath": "./useShared", "name": "useShared" } }),
    );
    let query = &files["hooks/getPetById.ts"];
    assert!(query.contains(
        "  const customOptions: HookOptions['useGetPetById'] | undefined = useShared({ hookName: 'useGetPetById', operationId: 'getPetById' });\n"
    ));
    let order: Vec<usize> = [
        "...customOptions,",
        "...(immutable",
        "...queryConfig,",
        "...getPetByIdQueryOptions(",
    ]
    .iter()
    .map(|part| query.find(part).unwrap())
    .collect();
    assert!(order.is_sorted());
    assert!(files["hooks/addPet.ts"].contains("    { ...customOptions, ...mutationConfig },\n"));
    let map = &files["hooks/HookOptions.ts"];
    assert!(map.contains("  useGetPetById: QueryHookOptions<typeof useGetPetById>;\n"));
    assert!(map.contains("  useAddPet: MutationHookOptions<typeof useAddPet>;\n"));
}

#[test]
fn a_custom_options_name_the_hooks_use_is_a_config_error() {
    for name in ["useSWR", "shouldFetch", "HookOptions", "UnwrappedResult"] {
        assert_eq!(
            option_error(json!({
                "ts": true, "client": true,
                "swr": { "customOptions": { "importPath": "./shared", "name": name } },
            })),
            format!(
                "config: plugins.swr.customOptions.name is `{name}`, which the generated hooks use themselves; rename your hook"
            )
        );
    }
}

#[test]
fn skipped_operations_and_shared_query_keys_are_reported() {
    assert_eq!(
        warnings(
            THINGS,
            json!({ "query": { "methods": ["GET", "POST"] }, "mutationKey": { "prefix": "a" } })
        ),
        [
            "swr writes nothing for headThings, since HEAD is in neither plugins.swr.query.methods nor plugins.swr.mutation.methods",
            "listThings and createThing have the same swr query key for '/things', since keys carry no method, so they can share one cache entry; set plugins.swr.queryKey.preset to `operationId` to keep them apart",
        ]
    );
    assert_eq!(warnings(PETSTORE, json!(true)), Vec::<String>::new());
}

#[test]
fn the_client_plugin_being_off_is_a_config_error_naming_the_fix() {
    let registry = PluginRegistry::new(vec![
        Box::new(TsPlugin),
        Box::new(ZodPlugin),
        Box::new(ClientPlugin),
        Box::new(SwrPlugin),
    ])
    .unwrap();
    let cfg = config(json!({ "plugins": { "ts": true, "swr": true } }));
    let error = registry.select(&cfg, None, None).err().unwrap().to_string();
    assert_eq!(
        error,
        "plugin[swr]: needs the `client` plugin, which is off. Switch on `client`."
    );
}

#[test]
fn an_unknown_option_is_a_config_error() {
    assert!(
        option_error(json!({ "ts": true, "client": true, "swr": { "hooks": true } }))
            .contains("unknown field `hooks`")
    );
}

#[test]
fn operation_types_can_be_declared_in_each_hook_file() {
    let files = generate_with(
        PETSTORE,
        json!({ "ts": { "operations": "inline" }, "client": true, "swr": true }),
    );
    let file = &files["hooks/addPet.ts"];
    assert!(file.contains("\ntype AddPetOptions = "));
    assert!(file.contains("export type AddPetMutationArg = AddPetOptions;\n"));
}
