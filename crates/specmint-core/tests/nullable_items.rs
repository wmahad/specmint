use serde_json::json;
use specmint::adapter::{SpecFindings, parse_and_validate};
use specmint::config::Validation;

fn findings(yaml: &str) -> SpecFindings {
    parse_and_validate(yaml.as_bytes(), Validation::Warn)
        .unwrap()
        .1
}

fn notes(yaml: &str) -> Vec<String> {
    let findings = findings(yaml);
    assert_eq!(findings.problems, []);
    findings.notes.iter().map(ToString::to_string).collect()
}

fn keyword_note(keyword: &str, location: &str) -> String {
    format!(
        "array items are nullable, so the array can hold `null` entries; if the array itself can be null, put `{keyword}: true` on the array instead of on its `items` (at {location})"
    )
}

fn nullable_note(location: &str) -> String {
    keyword_note("nullable", location)
}

fn type_note(location: &str) -> String {
    format!(
        "array items list `\"null\"` in their `type`, so the array can hold `null` entries; if the array itself can be null, move `\"null\"` from the items' `type` into the array's `type` (at {location})"
    )
}

fn union_note(keyword: &str, location: &str) -> String {
    format!(
        "array items allow `null` through a `{keyword}` member, so the array can hold `null` entries; if the array itself can be null, make the array nullable instead (at {location})"
    )
}

fn enum_note(location: &str) -> String {
    format!(
        "array items list `null` in their `enum`, so the array can hold `null` entries; if the array itself can be null, make the array nullable instead (at {location})"
    )
}

fn all_of_note(location: &str) -> String {
    format!(
        "array items allow `null` through every `allOf` member, so the array can hold `null` entries; if the array itself can be null, make the array nullable instead (at {location})"
    )
}

const COMPONENTS_30: &str = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tag:
      type: object
      properties:
        name: { type: string }
    Names:
      type: array
      items: { type: integer, nullable: true }
    Pet:
      type: object
      properties:
        tags:
          type: array
          items: { type: string, nullable: true }
        maybeNames:
          type: array
          nullable: true
          items: { type: string, nullable: true }
        wrapped:
          type: array
          items:
            allOf: [{ $ref: "#/components/schemas/Tag" }]
            nullable: true
"##;

#[test]
fn nullable_items_in_3_0_are_a_note_at_the_items() {
    assert_eq!(
        notes(COMPONENTS_30),
        [
            nullable_note("components.schemas.Names.items"),
            nullable_note("components.schemas.Pet.properties.tags.items"),
            nullable_note("components.schemas.Pet.properties.maybeNames.items"),
            nullable_note("components.schemas.Pet.properties.wrapped.items"),
        ]
    );
}

#[test]
fn items_with_null_in_a_3_1_type_list_are_a_note_at_the_items() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Pet:
      type: object
      properties:
        names:
          type: array
          items: { type: [string, "null"] }
        maybeNames:
          type: [array, "null"]
          items: { type: ["null", string] }
"##;
    assert_eq!(
        notes(yaml),
        [
            type_note("components.schemas.Pet.properties.names.items"),
            type_note("components.schemas.Pet.properties.maybeNames.items"),
        ]
    );
}

#[test]
fn a_nullable_array_with_items_that_are_not_nullable_has_no_note() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Pet:
      type: object
      properties:
        tags:
          type: array
          nullable: true
          items: { type: string }
        names:
          type: [array, "null"]
          items: { type: string, nullable: false }
        items:
          type: string
          nullable: true
"##;
    assert_eq!(notes(yaml), Vec::<String>::new());
}

#[test]
fn items_that_ref_a_nullable_schema_have_no_note_since_the_schema_declares_it() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tag:
      type: string
      nullable: true
    Pet:
      type: object
      properties:
        tags:
          type: array
          items: { $ref: "#/components/schemas/Tag" }
        more:
          type: array
          items: { $ref: "#/components/schemas/Tag" }
"##;
    assert_eq!(notes(yaml), Vec::<String>::new());
}

#[test]
fn a_union_with_a_null_member_as_items_is_a_note() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tag:
      type: object
      properties:
        name: { type: string }
    Pet:
      type: object
      properties:
        tags:
          type: array
          items:
            anyOf: [{ $ref: "#/components/schemas/Tag" }, { type: "null" }]
        anys:
          type: array
          items: { oneOf: [{ type: string }, { type: integer, nullable: true }] }
        plain:
          type: array
          items: { oneOf: [{ type: string }, { type: integer }] }
        listed:
          type: array
          items: { nullable: true, oneOf: [{ type: string }, { type: integer }] }
"##;
    assert_eq!(
        notes(yaml),
        [
            union_note("anyOf", "components.schemas.Pet.properties.tags.items"),
            union_note("oneOf", "components.schemas.Pet.properties.anys.items"),
            nullable_note("components.schemas.Pet.properties.listed.items"),
        ]
    );
}

#[test]
fn nested_arrays_get_a_note_for_each_level_whose_items_are_nullable() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Grid:
      type: array
      items:
        type: array
        nullable: true
        items: { type: string, nullable: true }
    Rows:
      type: array
      items:
        type: array
        items: { type: number, nullable: true }
"##;
    assert_eq!(
        notes(yaml),
        [
            nullable_note("components.schemas.Grid.items"),
            nullable_note("components.schemas.Grid.items.items"),
            nullable_note("components.schemas.Rows.items.items"),
        ]
    );
}

#[test]
fn nullable_items_in_parameters_bodies_responses_and_headers_are_notes_where_they_are() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    post:
      operationId: addPets
      parameters:
        - name: ids
          in: query
          schema:
            type: array
            items: { type: integer, nullable: true }
      requestBody:
        content:
          application/json:
            schema:
              type: array
              items: { type: string, nullable: true }
      responses:
        "200":
          description: ok
          headers:
            X-Tags:
              schema:
                type: array
                items: { type: string, nullable: true }
          content:
            application/json:
              schema:
                type: object
                properties:
                  names:
                    type: array
                    items: { type: [string, "null"] }
"##;
    assert_eq!(
        notes(yaml),
        [
            nullable_note(r#"paths["/pets"].post.parameters[0].schema.items"#),
            nullable_note(
                r#"paths["/pets"].post.requestBody.content["application/json"].schema.items"#
            ),
            nullable_note(r#"paths["/pets"].post.responses["200"].headers["X-Tags"].schema.items"#),
            type_note(
                r#"paths["/pets"].post.responses["200"].content["application/json"].schema.properties.names.items"#
            ),
        ]
    );
}

#[test]
fn items_inside_literal_data_and_extensions_are_not_schemas() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Pet:
      type: object
      x-shape:
        items: { type: string, nullable: true }
      example:
        items: { type: string, nullable: true }
      properties:
        name: { type: string }
"##;
    assert_eq!(notes(yaml), Vec::<String>::new());
}

#[test]
fn nullable_items_never_fail_strict_and_validation_off_reports_nothing() {
    let (_, strict) = parse_and_validate(COMPONENTS_30.as_bytes(), Validation::Strict).unwrap();
    assert_eq!(strict.problems, []);
    assert_eq!(strict.notes.len(), 4);

    let (_, off) = parse_and_validate(COMPONENTS_30.as_bytes(), Validation::Off).unwrap();
    assert_eq!(off.notes, []);
}

#[test]
fn the_parsed_spec_is_the_same_with_or_without_the_note() {
    let (warned, _) = parse_and_validate(COMPONENTS_30.as_bytes(), Validation::Warn).unwrap();
    let (off, _) = parse_and_validate(COMPONENTS_30.as_bytes(), Validation::Off).unwrap();
    assert_eq!(warned.content_hash(), off.content_hash());
}

#[test]
fn swagger_2_0_x_nullable_items_are_a_note_at_the_2_0_location() {
    let doc = json!({
        "swagger": "2.0",
        "info": { "title": "t", "version": "1" },
        "paths": {
            "/pets": {
                "get": {
                    "operationId": "listPets",
                    "parameters": [{
                        "name": "ids",
                        "in": "query",
                        "type": "array",
                        "items": { "type": "integer", "x-nullable": true }
                    }],
                    "responses": {
                        "200": {
                            "description": "ok",
                            "schema": {
                                "type": "array",
                                "items": { "$ref": "#/definitions/Pet", "x-nullable": true }
                            }
                        }
                    }
                }
            }
        },
        "definitions": {
            "Pet": {
                "type": "object",
                "properties": {
                    "tags": {
                        "type": "array",
                        "items": { "type": "string", "x-nullable": true }
                    }
                }
            }
        }
    });
    let bytes = serde_json::to_vec(&doc).unwrap();
    let (_, findings) = parse_and_validate(&bytes, Validation::Warn).unwrap();
    assert_eq!(findings.problems, []);
    let notes: Vec<String> = findings.notes.iter().map(ToString::to_string).collect();
    assert_eq!(
        notes,
        [
            keyword_note("x-nullable", r#"paths["/pets"].get.parameters[0].items"#),
            keyword_note(
                "x-nullable",
                r#"paths["/pets"].get.responses["200"].schema.items"#
            ),
            keyword_note("x-nullable", "definitions.Pet.properties.tags.items"),
        ]
    );
}

#[test]
fn nullable_beside_a_ref_is_ignored_in_3_0_so_it_has_no_note() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Tag:
      type: object
      properties:
        name: { type: string }
    Tags:
      type: array
      items: { $ref: "#/components/schemas/Tag", nullable: true }
    Mixed:
      type: array
      items:
        oneOf: [{ type: string }, { $ref: "#/components/schemas/Tag", nullable: true }]
"##;
    assert_eq!(notes(yaml), Vec::<String>::new());
}

#[test]
fn null_in_the_enum_or_const_of_items_is_a_note_unless_null_is_all_they_allow() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Sizes:
      type: array
      items: { type: string, enum: [small, null] }
    EnumMember:
      type: array
      items: { oneOf: [{ type: string }, { enum: [null] }] }
    ConstMember:
      type: array
      items: { anyOf: [{ type: string }, { const: null }] }
    OnlyNullEnum:
      type: array
      items: { enum: [null] }
    OnlyNullType:
      type: array
      items: { type: "null" }
"##;
    assert_eq!(
        notes(yaml),
        [
            enum_note("components.schemas.Sizes.items"),
            union_note("oneOf", "components.schemas.EnumMember.items"),
            union_note("anyOf", "components.schemas.ConstMember.items"),
        ]
    );
}

#[test]
fn all_of_items_are_a_note_only_when_every_member_allows_null() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    One:
      type: array
      items: { allOf: [{ type: string, nullable: true }] }
    Every:
      type: array
      items:
        allOf:
          - { type: object, nullable: true, properties: { a: { type: string } } }
          - { type: object, nullable: true, properties: { b: { type: string } } }
    Some:
      type: array
      items:
        allOf:
          - { type: object, nullable: true, properties: { a: { type: string } } }
          - { type: object, properties: { b: { type: string } } }
"##;
    assert_eq!(
        notes(yaml),
        [
            all_of_note("components.schemas.One.items"),
            all_of_note("components.schemas.Every.items"),
        ]
    );
}

#[test]
fn extensions_among_paths_and_responses_are_not_schemas() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  x-shared:
    items: { type: string, nullable: true }
    discriminator: { propertyName: kind, mapping: { a: Missing } }
  /pets:
    get:
      operationId: listPets
      responses:
        x-shared:
          items: { type: string, nullable: true }
        "200": { description: ok }
components:
  schemas:
    x-tags:
      type: array
      items: { type: string, nullable: true }
"##;
    assert_eq!(
        notes(yaml),
        [nullable_note(r#"components.schemas["x-tags"].items"#)]
    );
}

#[test]
fn swagger_2_0_shared_parts_and_bodies_are_noted_once_where_they_are_declared() {
    let yaml = r##"
swagger: "2.0"
info: { title: t, version: "1" }
consumes: [application/json]
produces: [application/json, application/xml]
paths:
  /pets:
    post:
      operationId: addPets
      parameters:
        - name: body
          in: body
          schema:
            type: array
            items: { type: string, x-nullable: true }
        - $ref: "#/parameters/Ids"
      responses:
        "200": { $ref: "#/responses/Pets" }
    get:
      operationId: listPets
      produces: [text/csv]
      responses:
        "200": { $ref: "#/responses/Pets" }
parameters:
  Ids:
    name: ids
    in: query
    type: array
    items:
      type: array
      items: { type: integer, x-nullable: true }
responses:
  Pets:
    description: ok
    headers:
      X-Tags:
        type: array
        items: { type: string, x-nullable: true }
    schema:
      type: array
      items: { type: [string, "null"] }
definitions:
  Tag: { type: string, x-nullable: true }
  Tags:
    type: array
    items: { $ref: "#/definitions/Tag" }
"##;
    let mut found = notes(yaml);
    found.sort();
    let mut expected = [
        keyword_note(
            "x-nullable",
            r#"paths["/pets"].post.parameters[0].schema.items"#,
        ),
        keyword_note("x-nullable", "parameters.Ids.items.items"),
        keyword_note("x-nullable", r#"responses.Pets.headers["X-Tags"].items"#),
        type_note("responses.Pets.schema.items"),
    ];
    expected.sort();
    assert_eq!(found, expected);
}

#[test]
fn a_component_response_named_x_is_a_response_in_3_0() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  responses:
    x-err:
      description: error
      content:
        application/json:
          schema:
            type: object
            properties:
              tags: { type: array, items: { type: string, nullable: true } }
              gone: { $ref: "#/components/schemas/Missing" }
              pet:
                oneOf: [{ $ref: "#/components/schemas/Cat" }]
                discriminator: { propertyName: kind, mapping: { a: Nothing } }
  schemas:
    Cat: { type: object, required: [kind], properties: { kind: { type: string } } }
"##;
    let schema = r#"components.responses["x-err"].content["application/json"].schema.properties"#;
    let found = findings(yaml);
    let problems: Vec<String> = found.problems.iter().map(ToString::to_string).collect();
    assert_eq!(
        problems,
        [
            format!(
                "unresolved $ref `#/components/schemas/Missing` (no components/schemas/Missing) (at {schema}.gone)"
            ),
            format!(
                "discriminator mapping `a` points at `Nothing`, which is not a schema (at {schema}.pet.discriminator.mapping.a)"
            ),
        ]
    );
    let notes: Vec<String> = found.notes.iter().map(ToString::to_string).collect();
    assert_eq!(notes, [nullable_note(&format!("{schema}.tags.items"))]);
    assert!(parse_and_validate(yaml.as_bytes(), Validation::Strict).is_err());
}

#[test]
fn a_shared_response_named_x_is_a_response_in_swagger_2_0() {
    let yaml = r##"
swagger: "2.0"
info: { title: t, version: "1" }
produces: [application/json]
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        x-shared: { $ref: "#/responses/Nothing" }
        "400": { $ref: "#/responses/x-err" }
responses:
  x-err:
    description: error
    schema:
      type: object
      properties:
        tags: { type: array, items: { type: string, x-nullable: true } }
        gone: { $ref: "#/definitions/Missing" }
"##;
    let schema = r#"responses["x-err"].schema.properties"#;
    let found = findings(yaml);
    let problems: Vec<String> = found.problems.iter().map(ToString::to_string).collect();
    assert_eq!(
        problems,
        [format!(
            "unresolved $ref `#/definitions/Missing` (no definitions/Missing) (at {schema}.gone)"
        )]
    );
    let notes: Vec<String> = found.notes.iter().map(ToString::to_string).collect();
    assert_eq!(
        notes,
        [
            r##"unresolved $ref `#/responses/Nothing` in extension `x-shared` (no responses/Nothing) (at paths["/pets"].get.responses["x-shared"])"##.to_string(),
            keyword_note("x-nullable", &format!("{schema}.tags.items")),
        ]
    );
}

#[test]
fn items_whose_generated_type_has_no_null_have_no_note() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    EnumWins:
      type: array
      items: { type: string, enum: [a, b], oneOf: [{ type: "null" }, { type: string }] }
    UnionWithProperties:
      type: array
      items: { oneOf: [{ type: "null" }, { type: object }], properties: { a: { type: string } } }
    NotAnArray:
      type: object
      items: { type: string, nullable: true }
    OnlyNullMember:
      type: array
      items: { oneOf: [{ type: "null" }] }
    OnlyNullList:
      type: array
      items: { type: ["null"] }
"##;
    assert_eq!(notes(yaml), Vec::<String>::new());
}

#[test]
fn items_of_several_types_with_null_are_a_note() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Values:
      type: array
      items: { type: [string, integer, "null"] }
    Either:
      type: [array, string]
      items: { type: [string, "null"] }
    Untyped:
      items: { type: string, nullable: true }
"##;
    assert_eq!(
        notes(yaml),
        [
            type_note("components.schemas.Values.items"),
            type_note("components.schemas.Either.items"),
            nullable_note("components.schemas.Untyped.items"),
        ]
    );
}

#[test]
fn a_links_parameters_and_request_body_are_literal_values() {
    let yaml = r##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths:
  /pets:
    get:
      operationId: listPets
      responses:
        "200":
          description: ok
          links:
            next:
              operationId: listPets
              parameters: { filter: { items: { type: string, nullable: true } } }
              requestBody: { items: { type: string, nullable: true }, pet: { $ref: "#/nowhere" } }
components:
  links:
    parameters:
      operationId: listPets
      requestBody: { items: { type: string, nullable: true } }
"##;
    assert_eq!(
        notes(yaml),
        [
            r##"$ref `#/nowhere` inside a link value is literal; OpenAPI doesn't follow it (at paths["/pets"].get.responses["200"].links.next.requestBody.pet)"##
        ]
    );
}
