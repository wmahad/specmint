use specmint::adapter::{ParsedSpec, SchemaNode, parse_and_validate, parse_openapi};
use specmint::config::Validation;

fn yaml(schemas: &str) -> String {
    format!(
        "openapi: 3.0.3\ninfo: {{ title: t, version: '1' }}\npaths: {{}}\ncomponents:\n  schemas:\n{}",
        schemas
            .lines()
            .map(|line| format!("    {}\n", line.trim()))
            .collect::<String>()
    )
}

fn parsed(schemas: &str) -> ParsedSpec {
    parse_openapi(yaml(schemas).as_bytes()).unwrap()
}

fn notes(schemas: &str) -> Vec<(String, String)> {
    let (_, findings) = parse_and_validate(yaml(schemas).as_bytes(), Validation::Warn).unwrap();
    assert!(findings.problems.is_empty(), "{:?}", findings.problems);
    findings
        .notes
        .into_iter()
        .map(|note| (note.location, note.message))
        .collect()
}

fn assert_same(folded: &str, plain: &str) {
    let spec = parsed(&format!(
        "N: {{ type: integer, maximum: 100 }}
        Name: {{ type: string, nullable: true }}
        Kind: {{ type: string, enum: [a, bb, ccc] }}
        List: {{ type: array, items: {{ $ref: '#/components/schemas/N' }} }}
        AtLeastTwo: {{ minimum: 2 }}
        Pet: {{ type: object, properties: {{ name: {{ type: string }} }} }}
        Folded: {folded}
        Plain: {plain}"
    ));
    assert_eq!(spec.schemas["Folded"], spec.schemas["Plain"], "{folded}");
}

#[test]
fn a_member_that_only_constrains_is_folded_into_the_type_beside_it() {
    for (folded, plain) in [
        (
            "{ allOf: [ { type: integer }, { minimum: 1 } ] }",
            "{ type: integer, minimum: 1 }",
        ),
        (
            "{ allOf: [ { minimum: 1 }, { type: integer, minimum: 0, maximum: 9 }, { maximum: 5, exclusiveMaximum: true } ] }",
            "{ type: integer, minimum: 1, maximum: 5, exclusiveMaximum: true }",
        ),
        (
            "{ allOf: [ { type: integer }, { minimum: 1.5, maximum: 3.5 } ] }",
            "{ type: integer, minimum: 2, maximum: 3 }",
        ),
        (
            "{ allOf: [ { type: string, format: uuid }, { minLength: 2 }, { pattern: '^a' }, { maxLength: 9 } ] }",
            "{ type: string, format: uuid, minLength: 2, maxLength: 9, pattern: '^a' }",
        ),
        (
            "{ allOf: [ { type: array, items: { type: string } }, { minItems: 1 } ] }",
            "{ type: array, items: { type: string }, minItems: 1 }",
        ),
        (
            "{ allOf: [ { type: number }, { multipleOf: 4 }, { multipleOf: 6 } ] }",
            "{ type: number, multipleOf: 12 }",
        ),
    ] {
        assert_same(folded, plain);
    }
}

#[test]
fn a_member_that_only_documents_or_says_nothing_is_left_out() {
    for member in [
        "{}",
        "{ description: hi }",
        "{ example: 5 }",
        "{ nullable: true }",
        "{ x-note: hi }",
        "{ title: hi, deprecated: true }",
    ] {
        assert_same(
            &format!("{{ allOf: [ {{ type: integer }}, {member} ] }}"),
            "{ type: integer }",
        );
        assert_same(
            &format!("{{ allOf: [ {{ $ref: '#/components/schemas/Pet' }}, {member} ] }}"),
            "{ $ref: '#/components/schemas/Pet' }",
        );
        assert_same(
            &format!("{{ allOf: [ {{ $ref: '#/components/schemas/N' }}, {member} ] }}"),
            "{ $ref: '#/components/schemas/N' }",
        );
    }
}

#[test]
fn a_constraint_on_a_ref_is_written_with_the_type_the_ref_names() {
    for (folded, plain) in [
        (
            "{ allOf: [ { $ref: '#/components/schemas/N' }, { minimum: 1 } ] }",
            "{ type: integer, minimum: 1, maximum: 100 }",
        ),
        (
            "{ allOf: [ { $ref: '#/components/schemas/Name' }, { minLength: 1 } ] }",
            "{ type: string, minLength: 1, nullable: true }",
        ),
        (
            "{ allOf: [ { $ref: '#/components/schemas/List' }, { minItems: 1 } ] }",
            "{ type: array, items: { $ref: '#/components/schemas/N' }, minItems: 1 }",
        ),
        (
            "{ allOf: [ { type: integer }, { $ref: '#/components/schemas/AtLeastTwo' } ] }",
            "{ type: integer, minimum: 2 }",
        ),
    ] {
        assert_same(folded, plain);
    }
}

#[test]
fn a_constraint_the_ref_already_meets_or_that_says_nothing_about_its_type_keeps_the_ref() {
    for folded in [
        "{ allOf: [ { $ref: '#/components/schemas/N' }, { maximum: 200 } ] }",
        "{ allOf: [ { $ref: '#/components/schemas/N' }, { minLength: 3 } ] }",
        "{ allOf: [ { $ref: '#/components/schemas/N' }, { type: integer } ] }",
    ] {
        assert_same(folded, "{ $ref: '#/components/schemas/N' }");
    }
}

#[test]
fn a_type_or_constraint_beside_the_all_of_counts_as_a_member() {
    for (folded, plain) in [
        (
            "{ type: integer, allOf: [ { minimum: 1 } ] }",
            "{ type: integer, minimum: 1 }",
        ),
        (
            "{ minimum: 3, allOf: [ { $ref: '#/components/schemas/N' } ] }",
            "{ type: integer, minimum: 3, maximum: 100 }",
        ),
        (
            "{ type: array, items: { type: string }, allOf: [ { minItems: 2 } ] }",
            "{ type: array, items: { type: string }, minItems: 2 }",
        ),
    ] {
        assert_same(folded, plain);
    }
}

#[test]
fn an_enum_keeps_the_values_the_other_members_allow() {
    for (folded, plain) in [
        (
            "{ allOf: [ { type: integer }, { enum: [1, 2] } ] }",
            "{ enum: [1, 2] }",
        ),
        (
            "{ allOf: [ { $ref: '#/components/schemas/Kind' }, { type: string } ] }",
            "{ $ref: '#/components/schemas/Kind' }",
        ),
        (
            "{ allOf: [ { $ref: '#/components/schemas/Kind' }, { minLength: 2 } ] }",
            "{ type: string, enum: [bb, ccc] }",
        ),
    ] {
        assert_same(folded, plain);
    }
}

#[test]
fn members_that_disagree_on_the_type_or_shape_are_left_as_written() {
    let spec = parsed(
        "Clash: { allOf: [ { type: integer }, { type: string } ] }
        Objects: { allOf: [ { $ref: '#/components/schemas/Pet' }, { required: [name] } ] }
        Pet: { type: object, properties: { name: { type: string } } }",
    );
    for name in ["Clash", "Objects"] {
        let SchemaNode::AllOf { items, .. } = &spec.schemas[name] else {
            panic!("{:?}", spec.schemas[name]);
        };
        assert_eq!(items.len(), 2);
    }
}

#[test]
fn a_recursive_list_with_a_constraint_parses() {
    let spec = parsed(
        "Tree: { type: array, items: { allOf: [ { $ref: '#/components/schemas/Tree' }, { minItems: 1 } ] } }
        Loop: { allOf: [ { $ref: '#/components/schemas/Loop' }, { minItems: 1 } ] }",
    );
    assert!(matches!(spec.schemas["Tree"], SchemaNode::Array { .. }));
}

#[test]
fn data_that_looks_like_an_all_of_is_not_folded() {
    let source = "Holder: { type: object, properties: { default: { allOf: [ { type: integer }, { minimum: 1 } ] } }, example: { allOf: [ { a: 1 }, {} ] } }";
    let SchemaNode::Object { properties, .. } = &parsed(source).schemas["Holder"] else {
        panic!("not an object");
    };
    assert!(matches!(
        properties["default"],
        SchemaNode::Primitive { .. }
    ));
}

#[test]
fn a_constraint_no_member_can_take_is_a_note_where_it_is_written() {
    assert_eq!(
        notes(
            "Either: { oneOf: [ { type: integer }, { type: string } ] }
            Bounded: { allOf: [ { $ref: '#/components/schemas/Either' }, { minimum: 1 } ] }
            Kind: { type: string, enum: [a] }
            Matched: { allOf: [ { $ref: '#/components/schemas/Kind' }, { pattern: '^a' } ] }"
        ),
        [
            (
                "components.schemas.Bounded.allOf[1]".to_string(),
                "`minimum` narrows an allOf member it cannot be written into, so the generated code does not check it".to_string()
            ),
            (
                "components.schemas.Matched.allOf[1]".to_string(),
                "`pattern` narrows an allOf member it cannot be written into, so the generated code does not check it".to_string()
            ),
        ]
    );
}
