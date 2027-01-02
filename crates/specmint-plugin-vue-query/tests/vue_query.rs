use std::collections::BTreeMap;

use serde_json::{Value, json};
use specmint::config::Config;
use specmint::naming::Naming;
use specmint::plugin::{Plugin, PluginContext};
use specmint::testing::{PETSTORE, config, files, spec};
use specmint_plugin_client::ClientPlugin;
use specmint_plugin_vue_query::VueQueryPlugin;

fn vue_config(client: Value, vue_query: Value) -> Config {
    config(json!({ "plugins": { "ts": true, "client": client, "vueQuery": vue_query } }))
}

fn generate_with(yaml: &str, config: &Config) -> BTreeMap<String, String> {
    files(&[&ClientPlugin, &VueQueryPlugin], &spec(yaml), config)
}

fn generate(yaml: &str, vue_query: Value) -> BTreeMap<String, String> {
    generate_with(yaml, &vue_config(json!({}), vue_query))
        .into_iter()
        .filter(|(path, _)| path.starts_with("hooks/"))
        .collect()
}

fn warnings(yaml: &str, vue_query: Value) -> Vec<String> {
    let parsed = spec(yaml);
    let cfg = vue_config(json!({}), vue_query);
    let naming = Naming::new(cfg.naming.clone()).unwrap();
    let ctx = PluginContext {
        config: &cfg,
        naming: &naming,
        spec: &parsed,
    };
    VueQueryPlugin
        .warnings(&ctx, &["ts", "client", "vueQuery"])
        .unwrap()
}

fn config_error(client: Value, vue_query: Value) -> String {
    VueQueryPlugin
        .check_options(&vue_config(client, vue_query))
        .unwrap_err()
        .to_string()
}

const PAGES: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      parameters:
        - { name: page, in: query, schema: { type: integer } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: array, items: { type: string } } } } }
    post:
      operationId: searchPets
      requestBody: { content: { application/json: { schema: { type: string } } } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: array, items: { type: string } } } } }
  /events:
    get:
      operationId: streamEvents
      responses:
        "200": { description: events, content: { text/event-stream: { schema: { type: string } } } }
"##;

#[test]
fn writes_one_file_per_operation_a_barrel_and_the_helpers_into_their_own_places() {
    let files = generate_with(PETSTORE, &vue_config(json!({}), json!(true)));
    let hooks: Vec<&str> = files
        .keys()
        .filter_map(|path| path.strip_prefix("hooks/"))
        .collect();
    assert_eq!(
        hooks,
        [
            "addPet.ts",
            "deletePet.ts",
            "findPetsByStatus.ts",
            "findPetsByTags.ts",
            "getInventory.ts",
            "getPetById.ts",
            "getUserByName.ts",
            "index.ts",
            "loginUser.ts",
        ]
    );
    assert!(files[".specmint/vueQuery.ts"].contains("export function resolveOptions<"));
    assert!(!files["clients/index.ts"].contains("vueQuery"));
}

#[test]
fn a_query_factory_resolves_its_reactive_options_once_for_the_key_and_the_query_function() {
    assert_eq!(
        generate(PETSTORE, json!(true))["hooks/getPetById.ts"],
        "import { computed } from 'vue';
import type { MaybeReactive } from '../.specmint/vueQuery';
import { reactiveOption, resolveOptions } from '../.specmint/vueQuery';
import type { Options, ResponseErrorOf, UnwrappedResult } from '../.specmint/client';
import type { GetPetByIdOptions, GetPetByIdResponses } from '../types';
import { queryOptions } from '@tanstack/vue-query';
import { getPetById } from '../clients/getPetById';

export const getPetByIdQueryKey = (options: GetPetByIdOptions) => [{ url: '/pet/:petId', params: options.path }] as const;

export type GetPetByIdQueryKey = ReturnType<typeof getPetByIdQueryKey>;

export function getPetByIdQueryOptions<TData = UnwrappedResult<GetPetByIdResponses>>(options: MaybeReactive<Options<GetPetByIdOptions>>) {
  const request = computed(() => resolveOptions<Options<GetPetByIdOptions>>(options));
  return queryOptions<UnwrappedResult<GetPetByIdResponses>, ResponseErrorOf<GetPetByIdResponses> | Error, TData, GetPetByIdQueryKey>({
    queryKey: reactiveOption(() => getPetByIdQueryKey(request.value)),
    queryFn: reactiveOption(() => {
      const current = request.value;
      return async ({ signal }) => (await getPetById({ ...current, signal, throwOnError: true })).data;
    }),
  });
}
"
    );
}

#[test]
fn a_query_with_nothing_in_its_key_has_a_plain_key() {
    let file = &generate(PETSTORE, json!(true))["hooks/getInventory.ts"];
    assert!(file.contains("    queryKey: getInventoryQueryKey(),\n"));
    assert!(file.contains("(options: MaybeReactive<Options<GetInventoryOptions>> = {}) {"));
}

#[test]
fn a_mutation_factory_needs_no_library_helper() {
    assert_eq!(
        generate(PETSTORE, json!(true))["hooks/addPet.ts"],
        "import type { MutationObserverOptions } from '@tanstack/vue-query';
import type { Options, ResponseErrorOf, UnwrappedResult } from '../.specmint/client';
import type { AddPetOptions, AddPetResponses } from '../types';
import { addPet } from '../clients/addPet';

export const addPetMutationKey = () => [{ url: '/pet' }] as const;

export function addPetMutationOptions<TContext = unknown>(config: Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'> = {}): MutationObserverOptions<UnwrappedResult<AddPetResponses>, ResponseErrorOf<AddPetResponses> | Error, AddPetOptions, TContext> & { mutationKey: ReturnType<typeof addPetMutationKey> } {
  return {
    mutationKey: addPetMutationKey(),
    mutationFn: async (variables) => (await addPet({ ...config, ...variables, throwOnError: true })).data,
  };
}
"
    );
}

#[test]
fn hooks_wrap_the_factories_and_return_the_key_as_a_computed() {
    let files = generate(PETSTORE, json!({ "hooks": true }));
    let query = &files["hooks/getPetById.ts"];
    assert!(query.starts_with(
        "import type { ComputedRef, MaybeRefOrGetter } from 'vue';\nimport { computed, toValue } from 'vue';\n"
    ));
    assert!(query.ends_with(
        "export function useGetPetById<TData = UnwrappedResult<GetPetByIdResponses>, TQueryKey extends QueryKey = GetPetByIdQueryKey>(
  options: MaybeReactive<Options<GetPetByIdOptions>>,
  hookOptions: {
    query?: Partial<Omit<WithoutRefs<UseQueryOptions<UnwrappedResult<GetPetByIdResponses>, ResponseErrorOf<GetPetByIdResponses> | Error, TData, UnwrappedResult<GetPetByIdResponses>, TQueryKey>>, 'queryKey' | 'queryFn'>> & { queryKey?: MaybeRefOrGetter<TQueryKey>; client?: QueryClient };
    client?: Omit<Options<Record<never, never>>, 'throwOnError' | 'contentType'>;
  } = {},
): UseQueryReturnType<TData, ResponseErrorOf<GetPetByIdResponses> | Error> & { queryKey: ComputedRef<TQueryKey> } {
  const { query: { client: queryClient, ...queryConfig } = {}, client: config } = hookOptions;
  const factory = getPetByIdQueryOptions<TData>(() => ({ ...config, ...toValue(options) }));
  const queryKey = computed(() => (toValue(queryConfig.queryKey) ?? toValue(factory.queryKey)) as TQueryKey);
  return Object.assign(useQuery({ ...factory, ...queryConfig, queryKey } as UseQueryOptions<UnwrappedResult<GetPetByIdResponses>, ResponseErrorOf<GetPetByIdResponses> | Error, TData, UnwrappedResult<GetPetByIdResponses>, TQueryKey>, queryClient), { queryKey });
}
"
    ));
    assert!(files["hooks/addPet.ts"].ends_with(
        "  const { mutation: { client: queryClient, ...mutationConfig } = {}, client: config } = hookOptions;
  return useMutation({ ...addPetMutationOptions<TContext>(config), ...mutationConfig, mutationKey: mutationConfig.mutationKey ?? addPetMutationKey() }, queryClient);
}
"
    ));
    assert!(
        generate(PETSTORE, json!(true))
            .values()
            .all(|file| !file.contains("useQuery") && !file.contains("useMutation"))
    );
}

#[test]
fn infinite_queries_read_the_page_param_beside_the_resolved_query() {
    let files = generate(
        PAGES,
        json!({ "hooks": true, "infinite": { "queryParam": "page" } }),
    );
    let file = &files["hooks/listPets.ts"];
    assert!(file.contains(
        "    queryKey: reactiveOption(() => listPetsInfiniteQueryKey(request.value)),
    queryFn: reactiveOption(() => {
      const current = request.value;
      return async ({ signal, pageParam }) => (await listPets({ ...current, query: { ...current.query, page: pageParam } as NonNullable<ListPetsOptions['query']>, signal, throwOnError: true })).data;
    }),
    initialPageParam: 0,
"
    ));
    assert!(file.contains("export function useListPetsInfinite<"));
    assert!(!file.contains("Suspense"));
}

#[test]
fn hooks_spread_the_custom_options_between_the_factory_and_the_callers_options() {
    let files = generate(
        PAGES,
        json!({ "hooks": true, "customOptions": { "importPath": "./useCustomHookOptions" } }),
    );
    let query = &files["hooks/listPets.ts"];
    assert!(query.contains(
        "  const customOptions: HookOptions['useListPets'] | undefined = useCustomHookOptions({ hookName: 'useListPets', operationId: 'listPets' });\n"
    ));
    assert!(
        query.contains("useQuery({ ...factory, ...customOptions, ...queryConfig, queryKey } as ")
    );
    assert!(files["hooks/searchPets.ts"].contains(
        "useMutation({ ...searchPetsMutationOptions<TContext>(config), ...customOptions, ...mutationConfig,"
    ));
    assert!(
        files["hooks/HookOptions.ts"]
            .contains("  useSearchPets: MutationHookOptions<typeof useSearchPets>;\n")
    );
}

#[test]
fn keys_methods_and_import_paths_follow_the_shared_options() {
    let files = generate(
        PAGES,
        json!({
            "query": { "methods": ["GET", "POST"], "importPath": "./query" },
            "queryKey": { "preset": "operationId", "prefix": "app" },
        }),
    );
    let file = &files["hooks/searchPets.ts"];
    assert!(file.contains("import { queryOptions } from './query';"));
    assert!(file.contains(
        "['app', { operationId: 'searchPets' }, ...(options.body !== undefined ? [options.body] : [])] as const"
    ));
}

#[test]
fn skipped_operations_and_unused_options_are_reported_by_this_plugins_name() {
    assert_eq!(
        warnings(
            PAGES,
            json!({ "infinite": { "queryParam": "cursor" }, "mutation": false })
        ),
        [
            "vueQuery writes nothing for searchPets, since POST is in neither plugins.vueQuery.query.methods nor plugins.vueQuery.mutation.methods",
            "streamEvents streams its response as text/event-stream, which a query or mutation cannot hold as one value, so vueQuery writes nothing for it; call its client function instead",
            "no query operation takes the `cursor` query parameter that plugins.vueQuery.infinite.queryParam names, so vueQuery writes no infinite queries",
        ]
    );
}

#[test]
fn suspense_is_a_config_error_that_says_what_to_do() {
    for suspense in [json!(true), json!(false), json!({})] {
        assert_eq!(
            config_error(json!({}), json!({ "hooks": true, "suspense": suspense })),
            "config: plugins.vueQuery.suspense: Vue Query has no suspense hooks; remove it, and await the `suspense()` function that every query hook returns instead"
        );
    }
}

#[test]
fn a_full_return_type_with_a_data_client_is_a_config_error() {
    assert!(
        config_error(
            json!({ "returnType": "data" }),
            json!({ "returnType": "full" })
        )
        .starts_with("config: plugins.vueQuery.returnType `full` needs the client's whole result")
    );
    let full = generate(PETSTORE, json!({ "returnType": "full" }));
    assert!(full["hooks/getPetById.ts"].contains("RequestResult<GetPetByIdResponses, true>"));
}

#[test]
fn a_custom_options_hook_cannot_take_a_name_the_hooks_import() {
    for name in ["toValue", "resolveOptions", "useQuery"] {
        assert_eq!(
            config_error(
                json!({}),
                json!({ "customOptions": { "importPath": "./mine", "name": name } })
            ),
            format!(
                "config: plugins.vueQuery.customOptions.name is `{name}`, which the generated hooks use themselves; rename your hook"
            )
        );
    }
}

#[test]
fn a_client_function_named_like_an_import_is_renamed() {
    let yaml = PAGES
        .replace("listPets", "computed")
        .replace("searchPets", "toValue");
    let files = generate(
        &yaml,
        json!({ "hooks": true, "query": { "methods": ["GET", "POST"] } }),
    );
    assert!(
        files["hooks/computed.ts"].contains("import { computed_2 } from '../clients/computed_2';")
    );
    assert!(
        files["hooks/toValue.ts"].contains("import { toValue_2 } from '../clients/toValue_2';")
    );
}

#[test]
fn hooks_work_with_a_custom_client_and_in_the_output_root() {
    let files = generate_with(
        PETSTORE,
        &vue_config(
            json!({ "importPath": "../../client" }),
            json!({ "output": { "path": "" } }),
        ),
    );
    let file = &files["getPetById.ts"];
    assert!(
        file.contains(
            "import type { Options, ResponseErrorOf, UnwrappedResult } from '../client';"
        ),
        "{file}"
    );
    assert!(file.contains("from './.specmint/vueQuery';"));
    assert!(!files["index.ts"].contains(".specmint"));
}

const ENDLESS: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /tree:
    get:
      operationId: getTree
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: object, properties: { tree: { $ref: "#/components/schemas/Tree" } } } } } }
    put:
      operationId: saveTree
      requestBody: { content: { application/json: { schema: { $ref: "#/components/schemas/Tree" } } } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Tree" } } } }
  /forest:
    post:
      operationId: findForest
      requestBody: { content: { application/json: { schema: { type: array, items: { $ref: "#/components/schemas/Tree" } } } } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
  /wrapped:
    post:
      operationId: findWrapped
      requestBody: { content: { application/json: { schema: { type: object, properties: { tree: { $ref: "#/components/schemas/Tree" } } } } } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
  /node:
    get:
      operationId: getNode
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Node" } } } }
        "400": { description: bad, content: { application/json: { schema: { $ref: "#/components/schemas/Tree" } } } }
components:
  schemas:
    Tree: { oneOf: [{ type: string }, { type: array, items: { $ref: "#/components/schemas/Tree" } }] }
    Node: { type: object, properties: { children: { type: array, items: { $ref: "#/components/schemas/Node" } } } }
"##;

#[test]
fn a_query_type_vue_query_cannot_hold_warns_unless_the_files_are_not_checked() {
    let warning = |id: &str| {
        format!(
            "{id} takes or returns a type that contains itself through an array or a union, which Vue Query's types cannot hold, so type-checking the vueQuery files reports TS5115 or TS2589; set plugins.vueQuery.output.banner to `// @ts-nocheck`"
        )
    };
    let banner = |banner: &str| json!({ "output": { "path": "hooks", "banner": banner } });
    assert_eq!(warnings(ENDLESS, json!(true)), Vec::<String>::new());
    assert_eq!(
        warnings(ENDLESS, banner("// @ts-nocheck")),
        Vec::<String>::new()
    );
    assert_eq!(
        warnings(ENDLESS, banner("/* mine */")),
        [warning("getTree")]
    );
    assert_eq!(
        warnings(
            ENDLESS,
            json!({
                "output": { "path": "hooks", "banner": "" },
                "query": { "methods": ["GET", "POST"] },
            })
        ),
        [warning("getTree"), warning("findForest")]
    );
}
