use serde_json::{Value, json};

use specmint::adapter::{ParameterLocation, ParsedSpec};
use specmint::naming::Naming;
use specmint::plugin::{Plugin, PluginContext};
use specmint::testing::{config, spec};
use specmint_plugin_ts::{OperationTypes, SchemaTypeNames, TsOptions, TsPlugin, TsType};

const SPEC: &str = r##"
openapi: 3.0.3
info: { title: model, version: "1" }
paths:
  /things:
    get:
      operationId: listThings
      parameters:
        - { name: status, in: query, required: true, schema: { type: string, enum: [a, b] } }
        - { name: level, in: query, schema: { type: integer, enum: [1, 2] } }
        - { name: named, in: query, schema: { $ref: "#/components/schemas/Status" } }
        - { name: since, in: query, schema: { type: string, format: date-time, nullable: true } }
        - { name: after, in: query, schema: { type: integer, format: int64 } }
        - { name: tags, in: query, schema: { type: array, items: { type: string, nullable: true } } }
        - { name: both, in: query, schema: { allOf: [{ $ref: "#/components/schemas/Int" }, { minimum: 0 }] } }
        - { name: any, in: query, schema: {} }
      responses:
        "200": { description: ok, content: { application/json: { schema: { $ref: "#/components/schemas/Page" } } } }
        "201":
          description: inline
          content:
            application/json:
              schema:
                type: object
                required: [error_code]
                properties:
                  error_code: { type: string, enum: [x, y] }
                  secret: { type: string, writeOnly: true }
                  extra: { type: object, properties: { n: { type: integer } }, additionalProperties: { type: string } }
        "202":
          description: variants
          content:
            application/json: { schema: { $ref: "#/components/schemas/Page" } }
            text/plain: { schema: { type: string } }
        "203": { description: empty }
components:
  schemas:
    Int: { type: integer }
    Status: { type: string, enum: [a, b], nullable: true }
    Cat:
      type: object
      required: [kind]
      properties: { kind: { type: string }, name: { type: string } }
    Dog:
      type: object
      required: [kind]
      properties: { kind: { type: string } }
    Page:
      type: object
      properties:
        next: { $ref: "#/components/schemas/Status" }
        pet:
          oneOf: [{ $ref: "#/components/schemas/Cat" }, { $ref: "#/components/schemas/Dog" }]
          discriminator: { propertyName: kind }
        pets: { type: array, items: { $ref: "#/components/schemas/Status" } }
        open: { type: object }
        map: { type: object, additionalProperties: { type: integer, format: int64 } }
        when: { type: string, format: date-time }
"##;

fn types_file(parsed: &ParsedSpec, raw: &Value) -> (String, specmint::config::Config) {
    let cfg = config(raw.clone());
    let naming = Naming::new(cfg.naming.clone()).unwrap();
    let ctx = PluginContext {
        config: &cfg,
        naming: &naming,
        spec: parsed,
    };
    let file = TsPlugin.generate(&ctx).unwrap().remove(0).contents;
    (file, cfg)
}

#[test]
fn the_type_model_prints_what_types_ts_declares() {
    let parsed = spec(SPEC);
    let settings = [
        json!({ "plugins": { "ts": true } }),
        json!({ "plugins": { "ts": { "enum": { "type": "enum" }, "syntaxType": "interface" } } }),
        json!({ "plugins": { "ts": { "enum": { "type": "literal" }, "optionalType": "questionTokenAndUndefined", "arrayType": "generic" } } }),
        json!({
            "adapter": { "dateType": "date", "integerType": "bigint", "unknownType": "any" },
            "plugins": { "ts": true },
        }),
    ];
    for raw in settings {
        let (file, cfg) = types_file(&parsed, &raw);
        let naming = Naming::new(cfg.naming.clone()).unwrap();
        let styles = TsOptions::from_config(&cfg).unwrap().styles().unwrap();
        let names = SchemaTypeNames::new(&naming, &styles, &parsed.schemas);
        let declares = |name: &str, ty: &TsType| {
            let printed = names.print(ty);
            let alias = format!("export type {name} = {printed};");
            let interface = format!("export interface {name} {printed}");
            assert!(
                file.contains(&alias) || file.contains(&interface),
                "{raw}: `{alias}` is not in\n{file}"
            );
        };
        for name in parsed.schemas.keys() {
            let ty = names.declaration_of(name).unwrap().unwrap();
            let type_name = naming.schema_type_name(name);
            if file.contains(&format!("export enum {type_name} ")) {
                let TsType::Union(members) = &ty else {
                    panic!("{name} is not a union");
                };
                for member in members {
                    let TsType::Member(member) = member else {
                        panic!("{name} has a member that is not an enum member");
                    };
                    let (_, key) = member.expression.split_once('.').unwrap();
                    assert!(file.contains(&format!("  {key} = ")), "{raw}: {key}");
                }
            } else if !file.contains(&format!(
                "export const {}",
                naming.enum_object_name(&type_name)
            )) {
                declares(&type_name, &ty);
            }
        }
        let operations = OperationTypes::new(&naming, &parsed);
        let operation = operations.iter().next().unwrap();
        for code in operation.operation().responses.keys() {
            for (name, ty) in operation.response_members(code, &names).unwrap() {
                if !matches!(&ty, TsType::Reference { printed, .. } if printed == &name) {
                    declares(&name, &ty);
                }
            }
        }
        let group = operation.params(ParameterLocation::Query).unwrap();
        let start = file.find(&format!("export type {group} = {{")).unwrap();
        let block = &file[start..start + file[start..].find("\n};").unwrap() + 1];
        for parameter in &operation.operation().parameters {
            let ty = operation
                .parameter_type(ParameterLocation::Query, parameter, &names)
                .unwrap()
                .unwrap();
            let printed = names.print(&ty);
            let field = block
                .lines()
                .find(|line| {
                    line.trim_start()
                        .trim_end_matches(';')
                        .split(['?', ':'])
                        .next()
                        == Some(&parameter.name)
                })
                .unwrap_or_else(|| panic!("{raw}: no {} in {block}", parameter.name));
            let written = field.split_once(": ").map(|(_, written)| {
                written
                    .trim_end_matches(';')
                    .trim_end_matches(" | undefined")
            });
            assert_eq!(written, Some(printed.as_str()), "{raw}: {}", parameter.name);
        }
    }
}
