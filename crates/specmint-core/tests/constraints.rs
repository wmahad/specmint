use specmint::adapter::{SchemaMap, parse_and_validate};
use specmint::config::Validation;

fn read(schemas: &[(&str, &str)]) -> (SchemaMap, Vec<(String, String)>) {
    let schemas: String = schemas
        .iter()
        .map(|(name, schema)| format!("    {name}: {schema}\n"))
        .collect();
    let yaml = format!(
        "openapi: 3.0.3\ninfo: {{ title: t, version: '1' }}\npaths: {{}}\ncomponents:\n  schemas:\n{schemas}"
    );
    let (spec, findings) = parse_and_validate(yaml.as_bytes(), Validation::Warn).unwrap();
    assert!(findings.problems.is_empty(), "{:?}", findings.problems);
    let notes = findings
        .notes
        .into_iter()
        .map(|note| {
            let at = note.location.replace("components.schemas.", "");
            (at, note.message)
        })
        .collect();
    (spec.schemas, notes)
}

fn notes(schema: &str) -> Vec<(String, String)> {
    read(&[
        ("Short", "{ type: string, maxLength: 2 }"),
        (
            "Pet",
            "{ type: object, properties: { name: { type: string } } }",
        ),
        ("S", schema),
    ])
    .1
}

fn clash(names: &str, at: &str) -> Vec<(String, String)> {
    vec![(at.into(), format!("no value satisfies {names} together"))]
}

#[test]
fn an_integer_keeps_its_type_whatever_numbers_limit_it() {
    for (written, whole) in [
        ("minimum: 2.5", "minimum: 3"),
        ("maximum: 7.5", "maximum: 7"),
        ("minimum: -2.5, maximum: -0.5", "minimum: -2, maximum: -1"),
        ("minimum: 2.5, exclusiveMinimum: true", "minimum: 3"),
        ("exclusiveMaximum: 7.5", "maximum: 7"),
        ("minimum: 3.0", "minimum: 3"),
        (
            "minimum: 3.0, exclusiveMinimum: true",
            "minimum: 3, exclusiveMinimum: true",
        ),
        ("minimum: 0, maximum: 18446744073709551615", "minimum: 0"),
        ("minimum: -1e30", ""),
        ("multipleOf: 3.0", "multipleOf: 3"),
        ("multipleOf: 0.5", ""),
        ("multipleOf: 1.5", "multipleOf: 3"),
        ("multipleOf: 0.3", "multipleOf: 3"),
        ("multipleOf: 0.3333333333333333", ""),
        ("multipleOf: 1.23456789", "multipleOf: 123456789"),
        ("multipleOf: 0.000000015", "multipleOf: 3"),
        ("multipleOf: 1.00001", "multipleOf: 100001"),
        ("multipleOf: 100000000000000000000.0", ""),
        ("minimum: 1e20", "minimum: 9223372036854775807"),
    ] {
        let (written, whole) = (
            format!("{{ type: integer, {written} }}"),
            format!("{{ type: integer, {whole} }}"),
        );
        let folded = format!(
            "{{ allOf: [ {{ type: integer }}, {} ] }}",
            written.replace("type: integer, ", "")
        );
        let (schemas, _) = read(&[
            ("Written", &written),
            ("Whole", &whole),
            ("Folded", &folded),
        ]);
        assert_eq!(schemas["Written"], schemas["Whole"], "{written}");
        assert_eq!(schemas["Folded"], schemas["Whole"], "{folded}");
    }
}

#[test]
fn a_type_list_beside_members_that_only_constrain_keeps_its_types() {
    for (written, plain) in [
        ("allOf: [ { description: d } ]", "description: d"),
        ("allOf: [ { minLength: 2 } ]", "minLength: 2"),
        (
            "allOf: [ { readOnly: true }, { xml: { name: x } } ]",
            "readOnly: true",
        ),
        ("allOf: [ { writeOnly: true } ]", "writeOnly: true"),
        (
            "maxLength: 9, allOf: [ { minLength: 2, minimum: 5 }, { description: d } ]",
            "maxLength: 9, minLength: 2, minimum: 5, description: d",
        ),
    ] {
        for types in ["string, integer", "string, integer, 'null'"] {
            let written = format!("{{ type: [{types}], {written} }}");
            let plain = format!("{{ type: [{types}], {plain} }}");
            let (schemas, notes) = read(&[("Written", &written), ("Plain", &plain)]);
            assert_eq!(schemas["Written"], schemas["Plain"], "{written}");
            assert_eq!(notes, [], "{written}");
        }
    }
}

#[test]
fn limits_that_leave_no_value_are_a_note() {
    let lengths = "`minLength` and `maxLength`";
    let range = "`minimum` and `maximum`";
    let steps = "`minimum`, `maximum` and `multipleOf`";
    for (schema, names, at) in [
        ("{ type: string, minLength: 5, maxLength: 2 }", lengths, "S"),
        (
            "{ allOf: [ { type: string, minLength: 5 }, { type: string, maxLength: 2 } ] }",
            lengths,
            "S",
        ),
        (
            "{ allOf: [ { $ref: '#/components/schemas/Short' }, { minLength: 5 } ] }",
            lengths,
            "S",
        ),
        (
            "{ type: string, minLength: 5, allOf: [ { maxLength: 2 } ] }",
            lengths,
            "S",
        ),
        (
            "{ allOf: [ { type: string, minLength: 5, maxLength: 2 }, { maxLength: 9 } ] }",
            lengths,
            "S.allOf[0]",
        ),
        (
            "{ type: array, items: { type: string }, minItems: 3, maxItems: 1 }",
            "`minItems` and `maxItems`",
            "S",
        ),
        ("{ type: integer, minimum: 9, maximum: 3 }", range, "S"),
        (
            "{ type: integer, minimum: 3, exclusiveMinimum: true, maximum: 4, exclusiveMaximum: true }",
            range,
            "S",
        ),
        ("{ type: integer, minimum: 2.2, maximum: 2.8 }", range, "S"),
        (
            "{ type: number, minimum: 3, maximum: 3, exclusiveMaximum: true }",
            range,
            "S",
        ),
        (
            "{ type: integer, minimum: 4, maximum: 5, multipleOf: 3 }",
            steps,
            "S",
        ),
        (
            "{ type: number, minimum: 0.6, maximum: 0.9, multipleOf: 0.5 }",
            steps,
            "S",
        ),
        (
            "{ type: object, properties: { a: { type: integer, minimum: 9, maximum: 3 } } }",
            range,
            "S.properties.a",
        ),
    ] {
        assert_eq!(notes(schema), clash(names, at), "{schema}");
    }
}

#[test]
fn limits_that_leave_a_value_are_not_a_note() {
    for schema in [
        "{ type: string, minLength: 2, maxLength: 2 }",
        "{ type: integer, minimum: 3, maximum: 3 }",
        "{ type: integer, minimum: 3, exclusiveMinimum: true, maximum: 5, exclusiveMaximum: true }",
        "{ type: number, minimum: 3, exclusiveMinimum: true, maximum: 4, exclusiveMaximum: true }",
        "{ type: number, minimum: 0.3, maximum: 0.35, multipleOf: 0.1 }",
        "{ type: number, minimum: 0.25, maximum: 0.3, multipleOf: 0.1 }",
        "{ type: number, minimum: 0, exclusiveMinimum: true, maximum: 0.01, multipleOf: 0.01 }",
        "{ type: integer, minimum: -4, maximum: -2, multipleOf: 3 }",
        "{ type: integer, minimum: 9, maxLength: 3, minLength: 5 }",
        "{ allOf: [ { type: integer, minimum: 3 }, { maximum: 3 } ] }",
        "{ type: integer, enum: [1], minimum: 9, maximum: 3 }",
    ] {
        assert_eq!(notes(schema), [], "{schema}");
    }
}

#[test]
fn a_limit_beside_a_union_is_a_note_when_it_may_apply() {
    let beside = |name: &str, union: &str| {
        (
            "S".to_string(),
            format!("`{name}` is beside `{union}`, so the generated code does not check it"),
        )
    };
    for union in ["oneOf", "anyOf"] {
        let scalars = format!("{union}: [ {{ type: integer }}, {{ type: string }} ]");
        let pets = format!("{union}: [ {{ $ref: '#/components/schemas/Pet' }} ]");
        for (schema, expected) in [
            (format!("{{ minimum: 3, {scalars} }}"), vec!["minimum"]),
            (
                format!("{{ minimum: 3, minLength: 1, {scalars} }}"),
                vec!["minLength", "minimum"],
            ),
            (
                format!("{{ type: string, minLength: 1, minimum: 3, {scalars} }}"),
                vec!["minLength"],
            ),
            (format!("{{ minItems: 1, {scalars} }}"), vec![]),
            (format!("{{ minimum: 3, {pets} }}"), vec![]),
            (format!("{{ {scalars} }}"), vec![]),
        ] {
            let expected: Vec<_> = expected
                .into_iter()
                .map(|name| beside(name, union))
                .collect();
            assert_eq!(notes(&schema), expected, "{schema}");
        }
    }
}

#[test]
fn items_nullable_beside_a_member_without_a_type_are_a_note() {
    for (members, noted) in [
        ("{ type: string, nullable: true }, { minLength: 1 }", true),
        ("{ description: d }, { type: string, nullable: true }", true),
        ("{ type: string, nullable: true }, { type: string }", false),
        ("{ type: string }, { minLength: 1 }", false),
    ] {
        let found = notes(&format!(
            "{{ type: array, items: {{ allOf: [ {members} ] }} }}"
        ));
        assert_eq!(
            found.iter().any(|(at, _)| at == "S.items"),
            noted,
            "{members}: {found:?}"
        );
    }
}

#[test]
fn a_type_that_rules_out_the_null_of_a_union_member_is_a_note() {
    for union in ["oneOf", "anyOf"] {
        let maybe = "{ type: object, nullable: true, properties: { a: { type: string } } }";
        let pet = "{ $ref: '#/components/schemas/Pet' }";
        let message = format!(
            "`type: object` rules out the `null` a `{union}` member allows, but the generated code accepts it"
        );
        for (schema, noted) in [
            (
                format!("{{ type: object, {union}: [ {maybe}, {pet} ] }}"),
                true,
            ),
            (
                format!("{{ type: object, nullable: true, {union}: [ {maybe}, {pet} ] }}"),
                false,
            ),
            (format!("{{ type: object, {union}: [ {pet} ] }}"), false),
            (format!("{{ {union}: [ {maybe}, {pet} ] }}"), false),
            (
                format!(
                    "{{ type: object, properties: {{ b: {{ type: string }} }}, {union}: [ {maybe}, {pet} ] }}"
                ),
                false,
            ),
        ] {
            let expected: Vec<_> = noted
                .then(|| ("S".to_string(), message.clone()))
                .into_iter()
                .collect();
            assert_eq!(notes(&schema), expected, "{schema}");
        }
    }
}

#[test]
fn a_union_cycle_allows_null_in_any_order() {
    let a = "{ oneOf: [ { $ref: '#/components/schemas/B' }, { type: string, nullable: true } ] }";
    let b = "{ oneOf: [ { $ref: '#/components/schemas/A' }, { type: boolean } ] }";
    let x = "{ properties: { p: { type: string } }, oneOf: [ { $ref: '#/components/schemas/B' }, { type: integer } ] }";
    let first = "{ type: string, oneOf: [ { $ref: '#/components/schemas/A' } ] }";
    let (plain, _) = read(&[("A", a), ("B", b), ("X", x)]);
    for schemas in [
        [("First", first), ("A", a), ("B", b), ("X", x)],
        [("X", x), ("B", b), ("A", a), ("First", first)],
        [("B", b), ("First", first), ("X", x), ("A", a)],
    ] {
        let (ordered, notes) = read(&schemas);
        assert_eq!(ordered["X"], plain["X"]);
        assert!(
            notes
                .iter()
                .any(|(at, note)| at == "First" && note.contains("rules out the `null`")),
            "{notes:?}"
        );
    }
}

#[test]
fn a_const_beside_a_type_list_still_decides_the_type() {
    let (schemas, notes) = read(&[
        (
            "One",
            "{ type: [string, integer], allOf: [ { const: 1 } ] }",
        ),
        ("Alone", "{ allOf: [ { const: 1 } ] }"),
    ]);
    assert_eq!(schemas["One"], schemas["Alone"]);
    assert_eq!(notes, []);
}

#[test]
fn limits_only_null_or_another_type_satisfies_are_not_called_impossible() {
    let only_null = "only `null` satisfies `minLength` and `maxLength` together";
    for schema in [
        "{ type: string, nullable: true, minLength: 5, maxLength: 2 }",
        "{ type: [string, 'null'], minLength: 5, maxLength: 2 }",
        "{ nullable: true, allOf: [ { type: string, minLength: 5 }, { maxLength: 2 } ] }",
    ] {
        assert_eq!(
            notes(schema),
            [("S".to_string(), only_null.to_string())],
            "{schema}"
        );
    }
    for schema in [
        "{ type: [string, integer], minLength: 5, maxLength: 2 }",
        "{ type: [string, integer], minLength: 5, allOf: [ { maxLength: 2 } ] }",
        "{ type: number, multipleOf: 0.0000001, minimum: 123456789, exclusiveMinimum: true, maximum: 123456789.0000004 }",
        "{ type: integer, minimum: 10000000000000000, exclusiveMinimum: true, maximum: 10000000000000010 }",
    ] {
        assert_eq!(notes(schema), [], "{schema}");
    }
}

#[test]
fn a_limit_beside_a_union_of_values_or_unions_counts_only_their_types() {
    let limits = "minimum: 3, multipleOf: 2, minLength: 2, pattern: a, minItems: 1";
    let text: &[&str] = &["minLength", "pattern"];
    let number: &[&str] = &["minimum", "multipleOf"];
    for (member, applying) in [
        ("{ type: string, enum: [a, b] }", text),
        ("{ type: integer, enum: [1, 2] }", number),
        ("{ const: 3 }", number),
        (
            "{ oneOf: [ { type: boolean }, { $ref: '#/components/schemas/Pet' } ] }",
            &[],
        ),
        ("{ anyOf: [ { type: boolean }, { type: string } ] }", text),
        (
            "{ oneOf: [ { type: boolean }, { $ref: '#/components/schemas/S' } ] }",
            &[],
        ),
    ] {
        let found: Vec<String> = notes(&format!(
            "{{ {limits}, oneOf: [ {member}, {{ type: boolean }} ] }}"
        ))
        .into_iter()
        .map(|(_, message)| message.split('`').nth(1).unwrap().to_string())
        .collect();
        assert_eq!(found, applying, "{member}");
    }
}
