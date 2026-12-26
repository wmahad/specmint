use specmint::adapter::{ParameterLocation, ParsedSpec, parse_openapi};
use specmint::config::NamingConfig;
use specmint::naming::Naming;
use specmint::plugin::{Plugin, naming_for};
use specmint_plugin_faker::FakerOptions;
use specmint_plugin_ts::{OperationTypeNames, OperationTypes, TsOptions, TsPlugin};

fn names_of<'t, 'a>(
    types: &'t OperationTypes<'a>,
    operation_id: &str,
) -> &'t OperationTypeNames<'a> {
    types
        .iter()
        .find(|names| names.operation().operation_id == operation_id)
        .unwrap_or_else(|| panic!("no operation {operation_id}"))
}

const SPEC: &str = r#"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets/{petId}:
    get:
      operationId: getPet
      parameters:
        - { name: petId, in: path, required: true, schema: { type: string } }
        - { name: expand, in: query, schema: { type: string } }
        - { name: X-Trace, in: header, schema: { type: string } }
      responses:
        "200": { description: ok, content: { application/json: { schema: { type: string } } } }
        "404": { description: missing }
        "5XX": { description: broken }
    post:
      operationId: update_pet
      requestBody:
        content: { application/json: { schema: { type: string } } }
      responses:
        "201": { description: ok, content: { application/json: { schema: { type: string } } } }
  /search:
    get:
      operationId: searchPets
      requestBody:
        content: { application/json: { schema: { type: string } } }
      responses:
        default: { description: error }
"#;

const COLLIDING_SPEC: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /things:
    get:
      operationId: getThing
      responses:
        "200":
          description: ok
          content: { application/json: { schema: { $ref: "#/components/schemas/GetThingResponse" } } }
    post:
      operationId: addThing
      requestBody:
        content: { application/json: { schema: { type: string } } }
      responses:
        "201": { description: ok, content: { application/json: { schema: { type: string } } } }
components:
  schemas:
    GetThingResponse: { type: object, properties: { id: { type: string } } }
    AddThingBody: { type: string }
    AddThingResponse: { type: string }
"##;

fn spec() -> ParsedSpec {
    parse_openapi(SPEC.as_bytes()).unwrap()
}

fn default_naming() -> Naming {
    Naming::new(NamingConfig::default()).unwrap()
}

fn resolved_naming(spec: &ParsedSpec) -> Naming {
    let config = specmint::testing::config(serde_json::json!({ "plugins": { "ts": true } }));
    naming_for([&TsPlugin as &dyn Plugin], &config, spec).unwrap()
}

#[test]
fn an_operation_names_its_status_types_success_alias_and_parameter_groups_as_kubb_v5_does() {
    let spec = spec();
    let naming = default_naming();
    let types = OperationTypes::new(&naming, &spec);
    let names = names_of(&types, "getPet");

    assert_eq!(names.status_type("200"), Some("GetPetStatus200"));
    assert_eq!(names.status_type("404"), Some("GetPetStatus404"));
    assert_eq!(names.status_type("5XX"), Some("GetPetStatus5xx"));
    assert_eq!(names.success_status(), Some("200"));
    assert_eq!(names.success_alias(), Some("GetPetResponse"));
    assert_eq!(names.body(), None);
    assert_eq!(names.params(ParameterLocation::Query), Some("GetPetQuery"));
    assert_eq!(names.params(ParameterLocation::Path), Some("GetPetPath"));
    assert_eq!(
        names.params(ParameterLocation::Header),
        Some("GetPetHeaders")
    );
    assert_eq!(names.params(ParameterLocation::Cookie), None);
}

#[test]
fn a_mutation_names_its_success_alias_and_request_body_like_a_query() {
    let spec = spec();
    let naming = default_naming();
    let types = OperationTypes::new(&naming, &spec);
    let names = names_of(&types, "update_pet");

    assert_eq!(names.success_status(), Some("201"));
    assert_eq!(names.success_alias(), Some("UpdatePetResponse"));
    assert_eq!(names.body(), Some("UpdatePetBody"));
    assert_eq!(names.params(ParameterLocation::Query), None);
}

#[test]
fn a_get_with_a_body_names_it_body_and_has_no_success_alias_without_a_2xx() {
    let spec = spec();
    let naming = default_naming();
    let types = OperationTypes::new(&naming, &spec);
    let names = names_of(&types, "searchPets");

    assert_eq!(names.body(), Some("SearchPetsBody"));
    assert_eq!(names.success_status(), None);
    assert_eq!(names.success_alias(), None);
    assert_eq!(names.success_data_type(), None);
    assert_eq!(
        names.status_type("default"),
        Some("SearchPetsStatusDefault")
    );
}

#[test]
fn an_operation_rename_changes_every_name() {
    let naming: NamingConfig = serde_json::from_value(serde_json::json!({
        "overrides": [{
            "match": { "kind": "operationId", "pattern": "^getPet$" },
            "rename": "FetchPet"
        }]
    }))
    .unwrap();
    let spec = spec();
    let naming = Naming::new(naming).unwrap();
    let types = OperationTypes::new(&naming, &spec);
    let names = names_of(&types, "getPet");

    assert_eq!(names.status_type("200"), Some("FetchPetStatus200"));
    assert_eq!(names.success_alias(), Some("FetchPetResponse"));
    assert_eq!(names.params(ParameterLocation::Path), Some("FetchPetPath"));
}

#[test]
fn a_success_alias_named_like_the_schema_its_response_references_is_left_out() {
    let spec = parse_openapi(COLLIDING_SPEC.as_bytes()).unwrap();
    let naming = resolved_naming(&spec);
    let types = OperationTypes::new(&naming, &spec);
    let names = names_of(&types, "getThing");

    assert_eq!(names.success_alias(), None);
    assert_eq!(names.success_data_type(), Some("GetThingStatus200"));
}

#[test]
fn an_operation_type_named_like_an_unrelated_schema_gets_a_number_as_kubb_renames_it() {
    let spec = parse_openapi(COLLIDING_SPEC.as_bytes()).unwrap();
    let naming = resolved_naming(&spec);
    let types = OperationTypes::new(&naming, &spec);
    let names = names_of(&types, "addThing");

    assert_eq!(names.body(), Some("AddThingBody_2"));
    assert_eq!(names.success_alias(), Some("AddThingResponse_2"));
    assert_eq!(names.success_data_type(), Some("AddThingResponse_2"));
}

#[test]
fn plugins_expose_the_import_path_of_their_file() {
    let types = TsOptions {
        output: specmint::config::PluginOutput::new("models/api.ts"),
        ..TsOptions::default()
    };
    let output = specmint::config::OutputConfig::new("gen");
    assert_eq!(types.import_path(&output, "handlers.ts"), "./models/api");
    assert_eq!(types.import_path(&output, "models/zod.ts"), "./api");
    assert_eq!(
        types.import_path(&output, "mocks/msw/handlers.ts"),
        "../../models/api"
    );
    assert_eq!(
        FakerOptions::default().import_path(&output, "handlers.ts"),
        "./factories"
    );
}

#[test]
fn the_factories_plugin_names_the_factory_for_a_type() {
    assert_eq!(
        FakerOptions::default()
            .names()
            .unwrap()
            .name("GetPetResponse"),
        "createGetPetResponse"
    );
}
