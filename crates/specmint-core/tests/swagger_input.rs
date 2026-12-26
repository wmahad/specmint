use serde_json::{Value, json};
use specmint::adapter::{
    MediaContent, OperationNode, ParameterLocation, ParsedSpec, SchemaNode, parse_and_validate,
    parse_openapi,
};
use specmint::config::Validation;

const PETSTORE: &[u8] = include_bytes!("fixtures/petstore.swagger.json");

fn operation<'a>(spec: &'a ParsedSpec, id: &str) -> &'a OperationNode {
    spec.operations
        .iter()
        .find(|operation| operation.operation_id == id)
        .unwrap_or_else(|| panic!("no operation {id}"))
}

fn content_types(content: &[MediaContent]) -> Vec<&str> {
    content
        .iter()
        .map(|media| media.content_type.as_str())
        .collect()
}

fn reference(name: &str) -> SchemaNode {
    SchemaNode::Ref { name: name.into() }
}

#[test]
fn the_swagger_petstore_converts_without_a_spec_problem_or_a_note() {
    let (spec, findings) = parse_and_validate(PETSTORE, Validation::Warn).unwrap();

    assert_eq!(findings.problems, vec![]);
    assert_eq!(findings.notes, vec![]);
    assert_eq!(
        spec.schemas.keys().collect::<Vec<_>>(),
        ["Category", "Pet", "Tag", "ApiResponse", "Order", "User"]
    );
    assert_eq!(spec.operations.len(), 20);
}

#[test]
fn a_body_parameter_becomes_a_request_body_in_every_type_the_operation_consumes() {
    let spec = parse_openapi(PETSTORE).unwrap();
    let add_pet = operation(&spec, "addPet");

    assert_eq!(add_pet.request_body, Some(reference("Pet")));
    assert!(add_pet.request_body_required);
    assert_eq!(
        content_types(&add_pet.request_content),
        ["application/json", "application/xml"]
    );
    assert!(add_pet.parameters.is_empty());
}

#[test]
fn form_data_parameters_become_one_form_body_with_a_binary_file_field() {
    let spec = parse_openapi(PETSTORE).unwrap();

    let upload = operation(&spec, "uploadFile");
    assert_eq!(
        content_types(&upload.request_content),
        ["multipart/form-data"]
    );
    let Some(SchemaNode::Object {
        properties,
        required,
        ..
    }) = &upload.request_body
    else {
        panic!("{:?}", upload.request_body);
    };
    assert_eq!(
        properties.keys().collect::<Vec<_>>(),
        ["additionalMetadata", "file"]
    );
    assert!(required.is_empty());
    assert!(matches!(
        &properties["file"],
        SchemaNode::Primitive { format: Some(format), .. } if format == "binary"
    ));
    assert_eq!(
        upload
            .parameters
            .iter()
            .map(|parameter| (parameter.name.as_str(), parameter.location))
            .collect::<Vec<_>>(),
        [("petId", ParameterLocation::Path)]
    );

    let with_form = operation(&spec, "updatePetWithForm");
    assert_eq!(
        content_types(&with_form.request_content),
        ["application/x-www-form-urlencoded"]
    );
}

#[test]
fn produces_gives_each_response_with_a_schema_one_content_entry_per_type() {
    let spec = parse_openapi(PETSTORE).unwrap();

    let get_pet = operation(&spec, "getPetById");
    assert_eq!(get_pet.responses["200"], reference("Pet"));
    assert_eq!(
        content_types(&get_pet.response_content["200"]),
        ["application/json", "application/xml"]
    );
    assert!(!get_pet.response_content.contains_key("400"));

    let inventory = operation(&spec, "getInventory");
    assert_eq!(
        content_types(&inventory.response_content["200"]),
        ["application/json"]
    );
}

#[test]
fn a_multi_array_query_parameter_keeps_its_item_enum() {
    let spec = parse_openapi(PETSTORE).unwrap();
    let status = &operation(&spec, "findPetsByStatus").parameters[0];

    assert_eq!(status.name, "status");
    assert!(status.required);
    let SchemaNode::Array { items, .. } = &status.schema else {
        panic!("{:?}", status.schema);
    };
    assert!(matches!(**items, SchemaNode::Enum { .. }));
}

fn without_meta(spec: ParsedSpec) -> Value {
    let mut value = serde_json::to_value(spec).unwrap();
    value.as_object_mut().unwrap().shift_remove("meta");
    value
}

#[test]
fn the_swagger_petstore_parses_like_the_openapi_3_petstore_where_the_two_specs_match() {
    let swagger = parse_openapi(include_bytes!("fixtures/petstore-oai.swagger.json")).unwrap();

    let mut openapi: Value =
        serde_yaml::from_slice(include_bytes!("fixtures/petstore-oai.openapi.yaml")).unwrap();
    let differences = [
        "/paths/~1pets/get/parameters/0/schema/maximum",
        "/paths/~1pets/post/requestBody",
        "/components/schemas/Pets/maxItems",
    ];
    for pointer in differences {
        let (parent, key) = pointer.rsplit_once('/').unwrap();
        let removed = openapi
            .pointer_mut(parent)
            .and_then(Value::as_object_mut)
            .and_then(|map| map.shift_remove(key));
        assert!(removed.is_some(), "{pointer}");
    }
    *openapi
        .pointer_mut("/paths/~1pets~1{petId}/get/responses/200/content/application~1json/schema")
        .unwrap() = json!({ "$ref": "#/components/schemas/Pets" });
    let openapi = parse_openapi(&serde_json::to_vec(&openapi).unwrap()).unwrap();

    assert_eq!(without_meta(swagger), without_meta(openapi));
}

#[test]
fn the_swagger_petstore_parses_exactly_like_its_swagger2openapi_conversion() {
    let converted =
        parse_openapi(include_bytes!("fixtures/petstore.swagger2openapi.json")).unwrap();

    assert_eq!(
        without_meta(parse_openapi(PETSTORE).unwrap()),
        without_meta(converted)
    );
}

fn swagger(doc: Value) -> Vec<u8> {
    serde_json::to_vec(&doc).unwrap()
}

fn shown<T: std::fmt::Display>(items: &[T]) -> Vec<String> {
    items.iter().map(ToString::to_string).collect()
}

#[test]
fn shared_parameters_responses_and_nullable_definitions_convert_to_their_openapi_3_forms() {
    let bytes = swagger(json!({
        "swagger": "2.0",
        "info": { "title": "t", "version": "1" },
        "consumes": ["application/json"],
        "parameters": {
            "Thing": { "name": "thing", "in": "body", "required": true, "schema": { "$ref": "#/definitions/Thing" } },
            "Ids": { "name": "ids", "in": "query", "type": "array", "items": { "type": "integer" } }
        },
        "responses": {
            "Made": { "description": "made", "schema": { "$ref": "#/definitions/Thing" } }
        },
        "paths": {
            "/things": {
                "post": {
                    "operationId": "make",
                    "parameters": [{ "$ref": "#/parameters/Thing" }, { "$ref": "#/parameters/Ids" }],
                    "responses": { "201": { "$ref": "#/responses/Made" } }
                }
            },
            "/forms": {
                "post": {
                    "operationId": "form",
                    "consumes": ["application/x-www-form-urlencoded"],
                    "parameters": [
                        { "name": "tags", "in": "formData", "required": true, "type": "array", "items": { "type": "string" } },
                        { "name": "piped", "in": "formData", "type": "array", "collectionFormat": "pipes", "items": { "type": "string" } }
                    ],
                    "responses": { "204": { "description": "none" } }
                }
            }
        },
        "definitions": {
            "Thing": {
                "type": "object",
                "properties": { "note": { "type": "string", "x-nullable": true } }
            }
        }
    }));
    let (spec, findings) = parse_and_validate(&bytes, Validation::Warn).unwrap();
    assert_eq!(findings.problems, vec![]);
    assert_eq!(findings.notes, vec![]);

    let make = operation(&spec, "make");
    assert_eq!(make.request_body, Some(reference("Thing")));
    assert!(make.request_body_required);
    assert_eq!(content_types(&make.request_content), ["application/json"]);
    assert_eq!(make.responses["201"], reference("Thing"));
    assert_eq!(content_types(&make.response_content["201"]), ["*/*"]);
    let ids = &make.parameters[0];
    assert_eq!(
        (
            ids.name.as_str(),
            ids.style.map(|s| s.as_str()),
            ids.explode
        ),
        ("ids", None, Some(false))
    );

    let Some(SchemaNode::Object { properties, .. }) = spec.schemas.get("Thing") else {
        panic!("{:?}", spec.schemas);
    };
    assert!(matches!(
        &properties["note"],
        SchemaNode::Primitive { nullable: true, .. }
    ));

    let form = operation(&spec, "form");
    assert!(form.request_body_required);
    let media = &form.request_content[0];
    assert_eq!(media.content_type, "application/x-www-form-urlencoded");
    assert_eq!(
        media
            .encoding
            .iter()
            .map(|(name, encoding)| (
                name.as_str(),
                encoding.style.map(|s| s.as_str()),
                encoding.explode
            ))
            .collect::<Vec<_>>(),
        [
            ("tags", Some("form"), Some(false)),
            ("piped", Some("pipeDelimited"), Some(false))
        ]
    );
}

#[test]
fn a_swagger_discriminator_names_the_property_its_children_are_tagged_with() {
    let bytes = swagger(json!({
        "swagger": "2.0",
        "info": { "title": "t", "version": "1" },
        "paths": {},
        "definitions": {
            "Pet": {
                "type": "object",
                "discriminator": "petType",
                "required": ["petType"],
                "properties": { "petType": { "type": "string" } }
            },
            "Cat": { "allOf": [{ "$ref": "#/definitions/Pet" }, { "type": "object", "properties": { "purrs": { "type": "boolean" } } }] }
        }
    }));
    let (spec, findings) = parse_and_validate(&bytes, Validation::Warn).unwrap();
    assert_eq!(findings.problems, vec![]);

    let openapi = parse_openapi(
        serde_yaml::to_string(&json!({
            "openapi": "3.0.3",
            "info": { "title": "t", "version": "1" },
            "paths": {},
            "components": { "schemas": {
                "Pet": {
                    "type": "object",
                    "discriminator": { "propertyName": "petType" },
                    "required": ["petType"],
                    "properties": { "petType": { "type": "string" } }
                },
                "Cat": { "allOf": [{ "$ref": "#/components/schemas/Pet" }, { "type": "object", "properties": { "purrs": { "type": "boolean" } } }] }
            } }
        }))
        .unwrap()
        .as_bytes(),
    )
    .unwrap();
    assert_eq!(without_meta(spec), without_meta(openapi));
}

#[test]
fn what_cannot_convert_is_reported_at_its_swagger_location() {
    let bytes = swagger(json!({
        "swagger": "2.0",
        "info": { "title": "t", "version": "1" },
        "basePath": "/v1",
        "paths": {
            "/a/{id}": {
                "get": {
                    "operationId": "a",
                    "produces": ["application/json"],
                    "parameters": [
                        { "name": "id", "in": "path", "required": true, "type": "array", "collectionFormat": "pipes", "items": { "type": "string" } },
                        { "name": "q", "in": "query", "type": "array", "collectionFormat": "tsv", "items": { "type": "string" } },
                        { "name": "X-Ids", "in": "header", "type": "array", "collectionFormat": "multi", "items": { "type": "string" } },
                        { "name": "f", "in": "query", "type": "file" }
                    ],
                    "responses": {
                        "200": {
                            "description": "ok",
                            "schema": { "$ref": "#/definitions/Missing" },
                            "examples": { "text/plain": "hi" }
                        }
                    }
                },
                "post": {
                    "operationId": "b",
                    "consumes": ["application/json"],
                    "parameters": [
                        { "name": "id", "in": "path", "required": true, "type": "string" },
                        { "name": "one", "in": "body", "schema": { "type": "string" } },
                        { "name": "two", "in": "body", "schema": { "type": "string" } },
                        { "name": "field", "in": "formData", "type": "string" }
                    ],
                    "responses": { "204": { "description": "none" } }
                },
                "put": {
                    "operationId": "c",
                    "consumes": ["application/json"],
                    "parameters": [
                        { "name": "id", "in": "path", "required": true, "type": "string" },
                        { "name": "field", "in": "formData", "type": "string" }
                    ],
                    "responses": { "204": { "description": "none" } }
                }
            }
        },
        "definitions": {
            "Base": { "type": "object", "discriminator": "kind", "properties": { "name": { "type": "string" } } }
        },
        "x-ok": true,
        "servers": []
    }));
    let (_, findings) = parse_and_validate(&bytes, Validation::Warn).unwrap();

    assert_eq!(
        shown(&findings.problems),
        [
            r#"collectionFormat `multi` is only valid for query and formData parameters; specmint keeps the header default (at paths["/a/{id}"].get.parameters[2].collectionFormat)"#,
            r#"a file parameter must be a formData parameter (at paths["/a/{id}"].get.parameters[3].type)"#,
            r#"an operation can have only one body parameter; specmint uses the first (at paths["/a/{id}"].post.parameters[2])"#,
            r#"an operation cannot have both body and formData parameters; specmint uses the body (at paths["/a/{id}"].post.parameters[3])"#,
            r#"unresolved $ref `#/definitions/Missing` (no definitions/Missing) (at paths["/a/{id}"].get.responses["200"].schema)"#,
            "`Base` does not declare its discriminator property `kind` (at definitions.Base.discriminator)",
        ]
    );
    assert_eq!(
        shown(&findings.notes),
        [
            r#"collectionFormat `pipes` has no OpenAPI 3 equivalent for a path parameter; specmint keeps the path default (at paths["/a/{id}"].get.parameters[0].collectionFormat)"#,
            r#"collectionFormat `tsv` has no OpenAPI 3 equivalent for a query parameter; specmint keeps the query default (at paths["/a/{id}"].get.parameters[1].collectionFormat)"#,
            r#"the example for `text/plain` matches no response content; specmint ignores it (at paths["/a/{id}"].get.responses["200"].examples["text/plain"])"#,
            r#"formData parameters need a form media type in `consumes`; specmint sends the form as application/x-www-form-urlencoded (at paths["/a/{id}"].put.consumes)"#,
            "`servers` is not a Swagger 2.0 field; specmint ignores it (at servers)",
        ]
    );
}

#[test]
fn a_swagger_version_other_than_2_0_is_a_spec_problem() {
    let bytes = swagger(json!({
        "swagger": "1.2",
        "info": { "title": "t", "version": "1" },
        "paths": {}
    }));
    let (_, findings) = parse_and_validate(&bytes, Validation::Warn).unwrap();

    assert_eq!(
        shown(&findings.problems),
        ["unsupported swagger version `1.2` (expected 2.0) (at swagger)"]
    );
    assert!(parse_and_validate(&bytes, Validation::Strict).is_err());
}
