use specmint::adapter::{ParameterLocation, ParsedSpec, parse_openapi};
use specmint::config::NamingConfig;
use specmint::naming::Naming;
use specmint_plugin_faker::FakerOptions;
use specmint_plugin_ts::{OperationTypes, TsOptions};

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

#[test]
fn an_operation_names_its_status_types_success_alias_and_parameter_groups_as_kubb_v5_does() {
    let spec = spec();
    let naming = default_naming();
    let types = OperationTypes::new(&naming, &spec);
    let names = types.of("getPet").unwrap();

    assert_eq!(names.response("200"), "GetPetStatus200");
    assert_eq!(names.response("404"), "GetPetStatus404");
    assert_eq!(names.response("5XX"), "GetPetStatus5XX");
    assert_eq!(names.success_status(), Some("200"));
    assert_eq!(names.success_response().as_deref(), Some("GetPetResponse"));
    assert_eq!(names.request(), None);
    assert_eq!(
        names.params(ParameterLocation::Query).as_deref(),
        Some("GetPetQuery")
    );
    assert_eq!(
        names.params(ParameterLocation::Path).as_deref(),
        Some("GetPetPath")
    );
    assert_eq!(
        names.params(ParameterLocation::Header).as_deref(),
        Some("GetPetHeaders")
    );
    assert_eq!(names.params(ParameterLocation::Cookie), None);
}

#[test]
fn a_mutation_names_its_success_alias_and_request_body_like_a_query() {
    let spec = spec();
    let naming = default_naming();
    let types = OperationTypes::new(&naming, &spec);
    let names = types.of("update_pet").unwrap();

    assert_eq!(names.success_status(), Some("201"));
    assert_eq!(
        names.success_response().as_deref(),
        Some("UpdatePetResponse")
    );
    assert_eq!(names.request().as_deref(), Some("UpdatePetBody"));
    assert_eq!(names.params(ParameterLocation::Query), None);
}

#[test]
fn a_get_with_a_body_names_it_body_and_has_no_success_alias_without_a_2xx() {
    let spec = spec();
    let naming = default_naming();
    let types = OperationTypes::new(&naming, &spec);
    let names = types.of("searchPets").unwrap();

    assert_eq!(names.request().as_deref(), Some("SearchPetsBody"));
    assert_eq!(names.success_status(), None);
    assert_eq!(names.success_response(), None);
    assert_eq!(names.success_type(), None);
    assert_eq!(names.response("default"), "SearchPetsStatusDefault");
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
    let names = types.of("getPet").unwrap();

    assert_eq!(names.response("200"), "FetchPetStatus200");
    assert_eq!(
        names.success_response().as_deref(),
        Some("FetchPetResponse")
    );
    assert_eq!(
        names.params(ParameterLocation::Path).as_deref(),
        Some("FetchPetPath")
    );
}

#[test]
fn a_success_alias_named_like_the_schema_its_response_references_is_left_out() {
    let spec = parse_openapi(COLLIDING_SPEC.as_bytes()).unwrap();
    let naming = default_naming();
    let types = OperationTypes::new(&naming, &spec);
    let names = types.of("getThing").unwrap();

    assert_eq!(names.success_response(), None);
    assert_eq!(names.success_type().as_deref(), Some("GetThingStatus200"));
}

#[test]
fn an_operation_type_named_like_an_unrelated_schema_gets_a_number_as_kubb_renames_it() {
    let spec = parse_openapi(COLLIDING_SPEC.as_bytes()).unwrap();
    let naming = default_naming();
    let types = OperationTypes::new(&naming, &spec);
    let names = types.of("addThing").unwrap();

    assert_eq!(names.request().as_deref(), Some("AddThingBody2"));
    assert_eq!(
        names.success_response().as_deref(),
        Some("AddThingResponse2")
    );
    assert_eq!(names.success_type().as_deref(), Some("AddThingResponse2"));
}

#[test]
fn plugins_expose_the_import_path_of_their_file() {
    let types = TsOptions {
        output: specmint::config::PluginOutput::new("models/api.ts"),
        ..TsOptions::default()
    };
    assert_eq!(types.import_path(), "./models/api");
    assert_eq!(TsOptions::default().import_path(), "./types");
    assert_eq!(FakerOptions::default().import_path(), "./factories");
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
