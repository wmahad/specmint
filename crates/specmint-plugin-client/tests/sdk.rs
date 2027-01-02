use std::collections::BTreeMap;

use serde_json::json;
use specmint::plugin::{Plugin, PluginContext, naming_for};
use specmint::testing::{PETSTORE, config, files, spec};
use specmint_plugin_client::ClientPlugin;

fn generate(yaml: &str, client: serde_json::Value) -> BTreeMap<String, String> {
    files(
        &[&ClientPlugin],
        &spec(yaml),
        &config(json!({ "plugins": { "ts": true, "client": client } })),
    )
}

fn config_error(client: serde_json::Value) -> String {
    ClientPlugin
        .check_options(&config(
            json!({ "plugins": { "ts": true, "client": client } }),
        ))
        .unwrap_err()
        .to_string()
}

fn collisions(yaml: &str, client: serde_json::Value) -> Vec<String> {
    let config = config(json!({ "plugins": { "ts": true, "client": client } }));
    naming_for([&ClientPlugin as &dyn Plugin], &config, &spec(yaml))
        .unwrap()
        .collisions()
        .iter()
        .map(|collision| collision.message())
        .collect()
}

fn warnings(yaml: &str, client: serde_json::Value) -> Vec<String> {
    let config = config(json!({ "plugins": { "ts": true, "client": client } }));
    let spec = spec(yaml);
    let naming = naming_for([&ClientPlugin as &dyn Plugin], &config, &spec).unwrap();
    let ctx = PluginContext {
        config: &config,
        naming: &naming,
        spec: &spec,
    };
    ClientPlugin.warnings(&ctx, &["ts", "client"]).unwrap()
}

fn paths(files: &BTreeMap<String, String>) -> Vec<&str> {
    files
        .keys()
        .map(String::as_str)
        .filter(|path| !path.starts_with(".specmint/"))
        .collect()
}

fn operations(list: &[(&str, &str, &str)]) -> String {
    let mut yaml = "openapi: 3.0.3\ninfo: { title: t, version: \"1\" }\npaths:\n".to_string();
    for (index, (method, id, tags)) in list.iter().enumerate() {
        yaml.push_str(&format!(
            "  /p{index}:\n    {method}: {{ operationId: {id}, tags: [{tags}], responses: {{ \"204\": {{ description: none }} }} }}\n"
        ));
    }
    yaml
}

#[test]
fn tag_mode_writes_a_class_per_tag_and_a_root_class_in_place_of_the_functions() {
    let yaml = operations(&[("get", "getPet", "pet"), ("get", "getOrder", "store")]);
    let files = generate(&yaml, json!({ "sdk": { "name": "petStore" } }));
    assert_eq!(
        paths(&files),
        [
            "clients/index.ts",
            "clients/petClient.ts",
            "clients/petStore.ts",
            "clients/storeClient.ts"
        ]
    );
    assert_eq!(
        files["clients/petClient.ts"],
        "import type { ClientConfig, ClientInstance, Options, RequestResult, Unwrappable } from '../.specmint/client';
import type { GetPetOptions, GetPetResponses } from '../types';
import { createClient, resolveThrowOnError, withUnwrap } from '../.specmint/client';

export class PetClient {
  private readonly client: ClientInstance;

  constructor(config: ClientConfig = {}) {
    this.client = createClient(config);
  }

  getPet<ThrowOnError extends boolean = true>(
    options: Options<GetPetOptions, ThrowOnError> = {},
  ): Unwrappable<RequestResult<GetPetResponses, ThrowOnError>> {
    const { client: apiClient = this.client, ...config } = options;

    return withUnwrap<RequestResult<GetPetResponses, ThrowOnError>>(
      apiClient<GetPetResponses, ThrowOnError>({
        method: 'GET',
        url: '/p0',
        ...config,
        throwOnError: resolveThrowOnError(config.throwOnError, true),
      }),
    );
  }
}
"
    );
    assert_eq!(
        files["clients/petStore.ts"],
        "import type { ClientConfig } from '../.specmint/client';
import { PetClient } from './petClient';
import { StoreClient } from './storeClient';

export class PetStore {
  readonly pet: PetClient;
  readonly store: StoreClient;

  constructor(config: ClientConfig = {}) {
    this.pet = new PetClient(config);
    this.store = new StoreClient(config);
  }
}
"
    );
    assert!(files["clients/index.ts"].contains("export { PetStore } from './petStore';"));
}

#[test]
fn tag_mode_without_a_name_writes_no_root_class() {
    let yaml = operations(&[("get", "getPet", "pet")]);
    let files = generate(&yaml, json!({ "sdk": {} }));
    assert_eq!(paths(&files), ["clients/index.ts", "clients/petClient.ts"]);
}

#[test]
fn flat_mode_writes_one_class_with_every_operation() {
    let files = generate(
        PETSTORE,
        json!({ "sdk": { "mode": "flat", "name": "petStore" } }),
    );
    assert_eq!(paths(&files), ["clients/index.ts", "clients/petStore.ts"]);
    let class = &files["clients/petStore.ts"];
    assert!(class.contains("export class PetStore {"));
    for method in ["addPet", "getInventory", "loginUser"] {
        assert!(
            class.contains(&format!("  {method}<ThrowOnError")),
            "{method}"
        );
    }
    let unnamed = generate(PETSTORE, json!({ "sdk": { "mode": "flat" } }));
    assert!(unnamed["clients/sdk.ts"].contains("export class Sdk {"));
}

#[test]
fn flat_mode_can_write_one_file_which_gets_no_folder_barrel() {
    let sdk = json!({ "mode": "flat", "name": "petStore" });
    let files = generate(
        PETSTORE,
        json!({ "sdk": sdk, "output": { "path": "api/client.ts" } }),
    );
    assert_eq!(paths(&files), ["api/client.ts"]);
    assert!(files["api/client.ts"].contains("from '../.specmint/client';"));
    for path in ["client.ts", "client.mts"] {
        assert_eq!(
            config_error(json!({ "sdk": {}, "output": { "path": path } })),
            format!(
                "config: plugins.client.output.path is a directory, one file per class goes in it, but it is `{path}`; set plugins.client.sdk.mode to \"flat\" for one file"
            )
        );
    }
}

#[test]
fn an_instance_starts_from_the_generated_base_url() {
    let files = generate(
        PETSTORE,
        json!({ "sdk": {}, "baseURL": "https://pets.test" }),
    );
    let class = &files["clients/petClient.ts"];
    assert!(class.contains("import { defaultConfig } from '../.specmint/config';"));
    assert!(class.contains("this.client = createClient({ ...defaultConfig, ...config });"));
}

#[test]
fn an_operation_is_in_the_class_of_its_first_tag_and_one_without_a_tag_in_api_client() {
    let yaml = operations(&[("get", "both", "pet, store"), ("get", "health", "")]);
    let files = generate(&yaml, json!({ "sdk": { "name": "root" } }));
    assert_eq!(
        paths(&files),
        [
            "clients/apiClient.ts",
            "clients/index.ts",
            "clients/petClient.ts",
            "clients/root.ts"
        ]
    );
    assert!(files["clients/root.ts"].contains("readonly apiClient: ApiClient;"));
}

#[test]
fn tags_naming_one_class_share_it_and_are_reported() {
    let yaml = operations(&[("get", "a", "pet"), ("get", "b", "Pet")]);
    let sdk = json!({ "sdk": { "name": "root" } });
    let files = generate(&yaml, sdk.clone());
    let class = &files["clients/petClient.ts"];
    assert!(class.contains("  a<ThrowOnError") && class.contains("  b<ThrowOnError"));
    assert_eq!(files["clients/root.ts"].matches("new PetClient").count(), 1);
    assert_eq!(
        warnings(&yaml, sdk),
        [
            "the tags pet and Pet both name the class PetClient, so the client puts their operations in that one class"
        ]
    );
}

#[test]
fn a_method_or_property_named_after_a_built_in_member_gets_a_number() {
    let yaml = operations(&[
        ("get", "constructor", "pet"),
        ("get", "client", "pet"),
        ("get", "one", "constructor"),
    ]);
    let sdk = json!({ "sdk": { "name": "root" } });
    let files = generate(&yaml, sdk.clone());
    let class = &files["clients/petClient.ts"];
    assert!(class.contains("  constructor_2<ThrowOnError"));
    assert!(class.contains("  client_2<ThrowOnError"));
    assert!(files["clients/root.ts"].contains("readonly constructor_2: ConstructorClient;"));
    let collisions = collisions(&yaml, sdk);
    assert_eq!(collisions.len(), 3, "{collisions:?}");
    assert!(collisions.iter().any(|message| message
        == "the generated code's own `constructor` and the SDK property of tag `constructor` both name the identifier `constructor`; the latter is emitted as `constructor_2`"));
}

#[test]
fn operations_sharing_a_method_name_are_numbered_only_within_one_class() {
    let yaml = operations(&[("get", "list-all", "pet"), ("get", "listAll", "store")]);
    let split = generate(&yaml, json!({ "sdk": {} }));
    assert!(split["clients/petClient.ts"].contains("  listAll<ThrowOnError"));
    assert!(split["clients/storeClient.ts"].contains("  listAll<ThrowOnError"));
    let flat = generate(&yaml, json!({ "sdk": { "mode": "flat" } }));
    assert!(flat["clients/sdk.ts"].contains("  listAll<ThrowOnError"));
    assert!(flat["clients/sdk.ts"].contains("  listAll_2<ThrowOnError"));
}

#[test]
fn a_tag_class_gives_way_to_the_root_class_and_to_the_runtime() {
    let yaml = operations(&[("get", "a", "pet"), ("get", "b", "transport")]);
    let root = generate(&yaml, json!({ "sdk": { "name": "petClient" } }));
    assert!(root["clients/petClient.ts"].contains("readonly pet: Pet_2Client;"));
    let bare = generate(
        &yaml,
        json!({ "sdk": { "naming": { "groupName": { "suffix": "" } } } }),
    );
    assert!(bare["clients/transport_2.ts"].contains("export class Transport_2 {"));
}

#[test]
fn class_and_property_names_follow_their_naming_rules() {
    let yaml = operations(&[("get", "a", "pet"), ("get", "b", "")]);
    let files = generate(
        &yaml,
        json!({ "sdk": { "name": "store", "naming": {
            "className": { "suffix": "Sdk" },
            "groupName": { "prefix": "My", "suffix": "Api" },
            "propertyName": { "suffix": "Api" }
        } } }),
    );
    let root = &files["clients/storeSdk.ts"];
    assert!(root.contains("export class StoreSdk {"));
    assert!(root.contains("readonly petApi: MyPetApi;"));
    assert!(root.contains("readonly apiClientApi: ApiClientSdk;"));
}

#[test]
fn a_root_name_the_generated_code_uses_is_a_config_error() {
    assert_eq!(
        config_error(json!({ "sdk": { "name": "transport" } })),
        "config: plugins.client.sdk.name gives the class `Transport`, a name the generated client already uses; pick another name"
    );
    assert!(config_error(json!({ "sdk": { "name": "promise" } })).contains("`Promise`"));
    assert!(config_error(json!({ "sdk": { "name": "index" } })).contains("`index.ts`"));
    assert!(config_error(json!({ "sdk": { "name": " " } })).contains("is empty"));
}

#[test]
fn an_import_path_client_is_made_by_the_modules_create_client() {
    let yaml = operations(&[("get", "getPet", "pet")]);
    let files = generate(
        &yaml,
        json!({ "sdk": { "name": "root" }, "importPath": "../../client", "returnType": "data" }),
    );
    let class = &files["clients/petClient.ts"];
    assert!(class.contains(
        "import { createClient, resolveThrowOnError, unwrapResult } from '../../client';"
    ));
    assert!(files["clients/root.ts"].contains("import type { ClientConfig } from '../../client';"));
    assert!(!files.keys().any(|path| path.starts_with(".specmint/")));
}

#[test]
fn a_spec_without_operations_still_writes_a_class_that_type_checks() {
    let yaml = "openapi: 3.0.3\ninfo: { title: t, version: \"1\" }\npaths: {}\n";
    for sdk in [
        json!({ "name": "root" }),
        json!({ "name": "root", "mode": "flat" }),
    ] {
        assert_eq!(
            generate(yaml, json!({ "sdk": sdk }))["clients/root.ts"],
            "import type { ClientConfig } from '../.specmint/client';

export class Root {
  constructor(_config: ClientConfig = {}) {}
}
"
        );
    }
}
