use specmint::adapter::{ParsedSpec, SchemaNode, parse_openapi};

fn parsed(schemas: &str) -> ParsedSpec {
    let yaml = format!(
        "openapi: 3.0.3\ninfo: {{ title: t, version: '1' }}\npaths: {{}}\ncomponents:\n  schemas:\n    Cat: {{ type: object, required: [kind], properties: {{ kind: {{ type: string }} }} }}\n    Dog: {{ type: object, required: [kind], properties: {{ kind: {{ type: string }} }} }}\n{schemas}"
    );
    parse_openapi(yaml.as_bytes()).unwrap()
}

fn root_allows_null(schema: &SchemaNode) -> bool {
    match schema {
        SchemaNode::OneOf { nullable, .. }
        | SchemaNode::AnyOf { nullable, .. }
        | SchemaNode::AllOf { nullable, .. } => *nullable,
        other => panic!("not a union: {other:?}"),
    }
}

const PETS: &str = "[{ $ref: '#/components/schemas/Cat' }, { $ref: '#/components/schemas/Dog' }]";

#[test]
fn a_keyword_beside_a_union_does_not_make_it_nullable() {
    for union in ["oneOf", "anyOf"] {
        for beside in [
            "type: object",
            "type: object, discriminator: { propertyName: kind }",
            "type: object, properties: { name: { type: string } }",
            "type: object, required: [kind]",
            "minimum: 3",
        ] {
            let spec = parsed(&format!(
                "    Plain: {{ {beside}, {union}: {PETS} }}\n    Nullable: {{ {beside}, nullable: true, {union}: {PETS} }}\n"
            ));
            assert!(
                !root_allows_null(&spec.schemas["Plain"]),
                "{union}, {beside}"
            );
            assert!(
                root_allows_null(&spec.schemas["Nullable"]),
                "{union}, {beside}"
            );
        }
    }
}

#[test]
fn a_type_beside_a_union_changes_nothing() {
    for union in ["oneOf", "anyOf"] {
        let spec = parsed(&format!(
            "    Typed: {{ type: object, {union}: {PETS} }}\n    Plain: {{ {union}: {PETS} }}\n"
        ));
        assert_eq!(spec.schemas["Typed"], spec.schemas["Plain"], "{union}");
    }
}
