use specmint::adapter::{
    ParsedSpec, SchemaNode, common_multiple, parse_and_validate, parse_openapi,
};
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
        (
            "{ allOf: [ { type: number }, { multipleOf: 0.3 }, { multipleOf: 0.2 } ] }",
            "{ type: number, multipleOf: 0.6 }",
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
fn an_object_beside_an_all_of_without_types_is_kept_as_it_is() {
    for (folded, plain) in [
        (
            "{ type: object, allOf: [ { description: d } ] }",
            "{ type: object, description: d }",
        ),
        (
            "{ type: object, description: own, allOf: [ { description: d }, {} ] }",
            "{ type: object, description: own }",
        ),
        (
            "{ type: object, nullable: true, additionalProperties: { type: string }, allOf: [ { title: t } ] }",
            "{ type: object, nullable: true, additionalProperties: { type: string } }",
        ),
        (
            "{ type: object, required: [a], properties: { a: { type: string } }, allOf: [ { minLength: 2 } ] }",
            "{ type: object, required: [a], properties: { a: { type: string } } }",
        ),
        (
            "{ allOf: [ { type: object, allOf: [ { minLength: 2 } ] }, { $ref: '#/components/schemas/Pet' } ] }",
            "{ allOf: [ { type: object }, { $ref: '#/components/schemas/Pet' } ] }",
        ),
    ] {
        assert_same(folded, plain);
        assert_eq!(
            notes(&format!("Pet: {{ type: object }}\nA: {folded}")),
            [],
            "{folded}"
        );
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
        (
            "{ allOf: [ { enum: [0.2, 0.6, 0.7] }, { multipleOf: 0.2 } ] }",
            "{ enum: [0.2, 0.6] }",
        ),
        (
            "{ allOf: [ { enum: [0.3, 0.6] }, { multipleOf: 0.3 }, { multipleOf: 0.2 } ] }",
            "{ enum: [0.6] }",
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

#[test]
fn a_format_is_folded_like_any_other_constraint() {
    for (folded, plain) in [
        (
            "{ allOf: [ { type: string }, { format: email } ] }",
            "{ type: string, format: email }",
        ),
        (
            "{ allOf: [ { type: string }, { format: binary } ] }",
            "{ type: string, format: binary }",
        ),
        (
            "{ allOf: [ { format: date-time }, { type: string } ] }",
            "{ type: string, format: date-time }",
        ),
        (
            "{ allOf: [ { type: integer }, { format: int64, minimum: 1 } ] }",
            "{ type: integer, format: int64, minimum: 1 }",
        ),
        (
            "{ allOf: [ { type: number }, { format: double } ] }",
            "{ type: number, format: double }",
        ),
        (
            "{ type: string, allOf: [ { format: uuid } ] }",
            "{ type: string, format: uuid }",
        ),
        (
            "{ allOf: [ { $ref: '#/components/schemas/Name' }, { format: email } ] }",
            "{ type: string, format: email, nullable: true }",
        ),
        (
            "{ format: int64, allOf: [ { $ref: '#/components/schemas/N' } ] }",
            "{ type: integer, format: int64, maximum: 100 }",
        ),
        (
            "{ allOf: [ { type: string, format: email }, { format: email } ] }",
            "{ type: string, format: email }",
        ),
    ] {
        assert_same(folded, plain);
    }
}

fn unwritten(name: &str, location: &str) -> (String, String) {
    (
        format!("components.schemas.{location}"),
        format!(
            "`{name}` narrows an allOf member it cannot be written into, so the generated code does not check it"
        ),
    )
}

#[test]
fn a_format_that_differs_or_meets_a_union_is_a_note() {
    let source = "Clash: { allOf: [ { type: string, format: uuid }, { format: email, minLength: 3 } ] }
        Union: { allOf: [ { oneOf: [ { type: string }, { type: integer } ] }, { format: email } ] }";
    assert_eq!(
        notes(source),
        [
            unwritten("format", "Clash.allOf[1]"),
            unwritten("format", "Union.allOf[1]"),
        ]
    );
    assert_same(
        "{ allOf: [ { type: string, format: uuid }, { format: email, minLength: 3 } ] }",
        "{ type: string, format: uuid, minLength: 3 }",
    );
}

#[test]
fn a_member_with_one_constraint_that_cannot_be_merged_keeps_its_others() {
    let pattern =
        "{ allOf: [ { type: string, pattern: '^(a)\\1' }, { pattern: 'b$', minLength: 3 } ] }";
    let step = "{ allOf: [ { type: number, multipleOf: 0.3 }, { multipleOf: 0.0000000000007, minimum: 1 } ] }";
    assert_same(
        pattern,
        "{ type: string, pattern: '^(a)\\1', minLength: 3 }",
    );
    assert_same(step, "{ type: number, multipleOf: 0.3, minimum: 1 }");
    assert_eq!(
        notes(&format!("Pattern: {pattern}\nStep: {step}")),
        [
            unwritten("pattern", "Pattern.allOf[1]"),
            unwritten("multipleOf", "Step.allOf[1]"),
        ]
    );
}

#[test]
fn a_constraint_beside_types_that_cannot_be_merged_goes_into_one_that_takes_it() {
    for (folded, plain) in [
        (
            "{ allOf: [ { type: integer, format: int32 }, { type: integer, format: int64 }, { minimum: 10 } ] }",
            "{ allOf: [ { type: integer, format: int32, minimum: 10 }, { type: integer, format: int64 } ] }",
        ),
        (
            "{ allOf: [ { type: string, format: email }, { type: string, format: uuid }, { maxLength: 3, minimum: 1 } ] }",
            "{ allOf: [ { type: string, format: email, maxLength: 3 }, { type: string, format: uuid } ] }",
        ),
        (
            "{ allOf: [ { type: string, format: uuid, pattern: '^(a)\\1' }, { type: string, format: email }, { pattern: 'b$' } ] }",
            "{ allOf: [ { type: string, format: uuid, pattern: '^(a)\\1' }, { type: string, format: email, pattern: 'b$' } ] }",
        ),
    ] {
        assert_same(folded, plain);
        assert_eq!(notes(&format!("Folded: {folded}")), []);
    }
    assert_eq!(
        notes(
            "Formats: { allOf: [ { type: string, format: uuid }, { type: string, format: email }, { format: ipv4 } ] }"
        ),
        [unwritten("format", "Formats.allOf[2]")]
    );
}

#[test]
fn a_constrained_ref_that_leads_back_to_itself_stays_a_ref_with_a_note() {
    let endless = "Tree: { type: array, items: { allOf: [ { $ref: '#/components/schemas/Tree' }, { maxItems: 2 } ] } }
        Beside: { type: array, items: { maxItems: 2, allOf: [ { $ref: '#/components/schemas/Beside' } ] } }
        Ping: { type: array, items: { allOf: [ { $ref: '#/components/schemas/Pong' }, { maxItems: 2 } ] } }
        Pong: { type: array, items: { allOf: [ { $ref: '#/components/schemas/Ping' }, { maxItems: 3 } ] } }
        Kids: { type: array, items: { type: object, properties: { kids: { allOf: [ { $ref: '#/components/schemas/Kids' }, { minItems: 1 } ] } } } }
        User: { allOf: [ { $ref: '#/components/schemas/Tree' }, { minItems: 1 } ] }";
    let plain = "Tree: { type: array, items: { $ref: '#/components/schemas/Tree' } }
        Beside: { type: array, items: { $ref: '#/components/schemas/Beside' } }
        Ping: { type: array, items: { $ref: '#/components/schemas/Pong' } }
        Pong: { type: array, items: { $ref: '#/components/schemas/Ping' } }
        Kids: { type: array, items: { type: object, properties: { kids: { $ref: '#/components/schemas/Kids' } } } }
        User: { type: array, items: { $ref: '#/components/schemas/Tree' }, minItems: 1 }";
    assert_eq!(parsed(endless).schemas, parsed(plain).schemas);
    assert_eq!(
        notes(endless),
        [
            unwritten("maxItems", "Tree.items.allOf[1]"),
            unwritten("maxItems", "Beside.items"),
            unwritten("maxItems", "Ping.items.allOf[1]"),
            unwritten("maxItems", "Pong.items.allOf[1]"),
            unwritten("minItems", "Kids.items.properties.kids.allOf[1]"),
        ]
    );
}

#[test]
fn a_constrained_list_that_only_passes_through_a_cycle_is_narrowed_in_place() {
    let folded = "Forest: { type: array, items: { $ref: '#/components/schemas/Grove' } }
        Grove: { type: array, items: { allOf: [ { $ref: '#/components/schemas/Forest' }, { maxItems: 2 } ] } }";
    let plain = "Forest: { type: array, items: { $ref: '#/components/schemas/Grove' } }
        Grove: { type: array, items: { type: array, items: { $ref: '#/components/schemas/Grove' }, maxItems: 2 } }";
    assert_eq!(parsed(folded).schemas, parsed(plain).schemas);
    assert_eq!(notes(folded), []);
}

#[test]
fn a_long_chain_of_constrained_refs_is_followed_to_its_end() {
    let mut folded = "D0: { type: array, items: { type: string } }".to_string();
    let mut plain = folded.clone();
    let mut inner = "{ type: array, items: { type: string }, maxItems: 1 }".to_string();
    for depth in 1..=100 {
        let below = depth - 1;
        folded.push_str(&format!(
            "\nD{depth}: {{ type: array, items: {{ allOf: [ {{ $ref: '#/components/schemas/D{below}' }}, {{ maxItems: 1 }} ] }} }}"
        ));
        plain.push_str(&format!("\nD{depth}: {{ type: array, items: {inner} }}"));
        inner = format!("{{ type: array, items: {inner}, maxItems: 1 }}");
    }
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || assert_eq!(parsed(&folded).schemas, parsed(&plain).schemas))
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn constraints_beside_or_nested_in_an_all_of_are_written_once() {
    for (folded, plain) in [
        (
            "{ pattern: '^a', allOf: [ { type: string, pattern: 'b$' } ] }",
            "{ allOf: [ { type: string, pattern: 'b$' }, { pattern: '^a' } ] }",
        ),
        (
            "{ allOf: [ { type: string }, { allOf: [ { minLength: 2 }, { maxLength: 4 } ] } ] }",
            "{ type: string, minLength: 2, maxLength: 4 }",
        ),
    ] {
        assert_same(folded, plain);
        assert_eq!(notes(&format!("Folded: {folded}")), []);
    }
}

#[test]
fn a_constraint_on_a_schema_without_a_type_is_a_note() {
    let untyped = |name: &str, location: &str| {
        (
            location.to_string(),
            format!(
                "`{name}` is on a schema without a `type`, so the generated code does not check it"
            ),
        )
    };
    let source = "Low: { minimum: 1 }
        Short: { maxLength: 2, pattern: '^a' }
        Loose: { allOf: [ { minLength: 2 }, { maxLength: 4 } ] }
        Holder: { type: object, properties: { format: { type: string }, inner: { format: email } }, additionalProperties: { minimum: 2 } }
        Either: { oneOf: [ { type: string }, { maxItems: 3 } ] }
        Listed: { type: array, items: { minItems: 1 } }
        Plain: { description: d }
        Used: { allOf: [ { type: integer }, { $ref: '#/components/schemas/Low' } ] }
        Mapped: { oneOf: [ { $ref: '#/components/schemas/Holder' } ], discriminator: { propertyName: format, mapping: { format: '#/components/schemas/Holder' } } }";
    assert_eq!(
        notes(source)
            .into_iter()
            .filter(|(_, message)| message.contains("without a `type`"))
            .collect::<Vec<_>>(),
        [
            untyped("minimum", "components.schemas.Low"),
            untyped("maxLength", "components.schemas.Short"),
            untyped("pattern", "components.schemas.Short"),
            untyped("minLength", "components.schemas.Loose.allOf[0]"),
            untyped("maxLength", "components.schemas.Loose.allOf[1]"),
            untyped("format", "components.schemas.Holder.properties.inner"),
            untyped("minimum", "components.schemas.Holder.additionalProperties"),
            untyped("maxItems", "components.schemas.Either.oneOf[1]"),
            untyped("minItems", "components.schemas.Listed.items"),
        ]
    );
}

#[test]
fn a_constraint_for_a_type_no_member_has_is_ignored_without_a_note() {
    assert_eq!(
        notes(
            "Text: { allOf: [ { type: string }, { minimum: 1 } ] }
            Flag: { allOf: [ { type: boolean }, { format: email } ] }
            Pet: { allOf: [ { type: object, properties: { a: { type: string } } }, { minimum: 1 } ] }
            Nothing: { allOf: [ { type: 'null' }, { minimum: 1 } ] }
            Numbers: { allOf: [ { enum: [1, 2] }, { pattern: '^a' } ] }
            Counted: { allOf: [ { enum: [1, 2] }, { format: int32 } ] }"
        ),
        []
    );
    assert_same(
        "{ allOf: [ { type: string }, { minimum: 1 } ] }",
        "{ type: string }",
    );
}

#[test]
fn a_format_or_pattern_beside_an_enum_of_strings_is_a_note() {
    assert_eq!(
        notes(
            "Letters: { type: string, enum: [a, b] }
            Loose: { allOf: [ { $ref: '#/components/schemas/Letters' }, { format: email } ] }
            Typed: { allOf: [ { $ref: '#/components/schemas/Letters' }, { type: string, format: email } ] }
            Matched: { allOf: [ { $ref: '#/components/schemas/Letters' }, { pattern: '^a' } ] }"
        ),
        [
            unwritten("format", "Loose.allOf[1]"),
            unwritten("format", "Typed.allOf[1]"),
            unwritten("pattern", "Matched.allOf[1]"),
        ]
    );
}

#[test]
fn constraints_without_any_type_are_only_noted_as_untyped() {
    let untyped = |name: &str, location: &str| {
        (
            location.to_string(),
            format!(
                "`{name}` is on a schema without a `type`, so the generated code does not check it"
            ),
        )
    };
    assert_eq!(
        notes("Formats: { allOf: [ { format: email }, { format: uuid } ] }"),
        [
            untyped("format", "components.schemas.Formats.allOf[0]"),
            untyped("format", "components.schemas.Formats.allOf[1]"),
        ]
    );
    assert_eq!(
        notes(
            "Either: { oneOf: [ { type: integer }, { type: string } ], minimum: 3, allOf: [ { description: d } ] }"
        ),
        [untyped("minimum", "components.schemas.Either")]
    );
}

#[test]
fn a_fractional_bound_on_an_integer_is_rounded_inwards() {
    assert_same(
        "{ allOf: [ { type: integer, minimum: 2.5 }, { type: integer } ] }",
        "{ type: integer, minimum: 3 }",
    );
}

#[test]
fn null_is_allowed_only_when_every_typed_member_allows_it() {
    for (name, plain) in [
        ("Text", "type: string"),
        ("Whole", "type: integer"),
        ("Items", "type: array, items: { type: string }"),
        ("Letters", "type: string, enum: [a, bb]"),
    ] {
        let schema = |schema: &str| {
            let spec = parsed(&format!(
                "{name}: {{ {plain} }}
                Wrapped: {{ nullable: true, allOf: [ {{ $ref: '#/components/schemas/{name}' }} ] }}
                Twice: {{ allOf: [ {{ $ref: '#/components/schemas/Wrapped' }} ] }}
                Folded: {schema}
                Never: {{ {plain} }}
                Nullable: {{ {plain}, nullable: true }}"
            ));
            let resolved = |name: &str| {
                let mut schema = &spec.schemas[name];
                loop {
                    schema = match schema {
                        SchemaNode::Ref { name } => &spec.schemas[name.as_str()],
                        other => return other.clone(),
                    };
                }
            };
            (resolved("Folded"), resolved("Never"), resolved("Nullable"))
        };
        for wrapper in ["Wrapped", "Twice"] {
            let wrapper = format!("{{ $ref: '#/components/schemas/{wrapper}' }}");
            let typed = format!("{{ {plain} }}");
            for members in [format!("{wrapper}, {typed}"), format!("{typed}, {wrapper}")] {
                let (folded, never, _) = schema(&format!("{{ allOf: [ {members} ] }}"));
                assert_eq!(folded, never, "{members}");
                let (folded, _, null) =
                    schema(&format!("{{ nullable: true, allOf: [ {members} ] }}"));
                assert_eq!(folded, null, "{members}");
            }
            for members in [
                format!("{wrapper}, {{ description: d }}"),
                format!("{{ minimum: 0, minLength: 0, minItems: 0 }}, {wrapper}"),
            ] {
                let (folded, _, null) = schema(&format!("{{ allOf: [ {members} ] }}"));
                let nullable =
                    |schema: &SchemaNode| format!("{schema:?}").contains("nullable: true");
                assert_eq!(nullable(&folded), nullable(&null), "{members}");
            }
        }
    }
}

#[test]
fn steps_combine_to_their_least_common_multiple() {
    for (own, other, both) in [
        (4.0, 6.0, Some(12.0)),
        (0.1, 0.25, Some(0.5)),
        (0.3, 0.7, Some(2.1)),
        (0.01, 0.01, Some(0.01)),
        (1e18, 10.0, Some(1e18)),
        (0.3, 0.30000004, Some(2250000.3)),
        (1.0 / 3.0, 0.5, None),
        (0.3, 7e-13, None),
        (1e-13, 3e-13, Some(3e-13)),
        (
            std::f64::consts::PI,
            std::f64::consts::TAU,
            Some(std::f64::consts::TAU),
        ),
        (4e15, 6e15, None),
        (0.1, 1e300, None),
    ] {
        assert_eq!(common_multiple(own, other), both, "{own} and {other}");
        assert_eq!(common_multiple(other, own), both, "{other} and {own}");
    }
}

#[test]
fn schemas_that_only_refer_to_each_other_are_a_problem() {
    let (spec, findings) = parse_and_validate(
        yaml(
            "
    A: { $ref: '#/components/schemas/B' }
    B: { $ref: '#/components/schemas/A' }
    Self: { required: [a], allOf: [ { $ref: '#/components/schemas/Self' } ] }
    User: { $ref: '#/components/schemas/A' }
    Text: { type: string }
    Alias: { $ref: '#/components/schemas/Text' }",
        )
        .replace(
            "paths: {}",
            "paths: { /g: { get: { parameters: [ { name: c, in: query, schema: { $ref: '#/components/schemas/A' } } ], responses: { '200': { description: ok } } } } }",
        )
        .as_bytes(),
        Validation::Warn,
    )
    .unwrap();
    let said: Vec<String> = findings.problems.iter().map(ToString::to_string).collect();
    assert_eq!(
        said,
        [
            "schemas `A` and `B` are $refs to each other, so they have no type (at components.schemas.A)",
            "schema `Self` is a $ref to itself, so it has no type (at components.schemas.Self)",
        ]
    );
    let unknown = SchemaNode::Unknown { description: None };
    assert_eq!([&spec.schemas["A"], &spec.schemas["B"]], [&unknown; 2]);
    assert!(matches!(&spec.schemas["User"], SchemaNode::Ref { name } if name == "A"));
    assert!(matches!(&spec.schemas["Alias"], SchemaNode::Ref { name } if name == "Text"));
}

#[test]
fn other_components_that_only_refer_to_each_other_are_a_problem() {
    let problems = |spec: &str| -> Vec<String> {
        let (_, findings) = parse_and_validate(spec.as_bytes(), Validation::Warn).unwrap();
        findings.problems.iter().map(ToString::to_string).collect()
    };
    let said = problems(
        "
openapi: 3.0.3
info: { title: t, version: '1' }
paths:
  /a:
    post:
      security: [ { S: [] } ]
      parameters: [ { $ref: '#/components/parameters/Start' } ]
      requestBody: { $ref: '#/components/requestBodies/B' }
      responses:
        '200': { $ref: '#/components/responses/R' }
        '201':
          description: ok
          headers: { X: { $ref: '#/components/headers/H' } }
          content: { application/json: { examples: { e: { $ref: '#/components/examples/E' } } } }
components:
  parameters:
    Start: { $ref: '#/components/parameters/P' }
    P: { $ref: '#/components/parameters/Q' }
    Q: { $ref: '#/components/parameters/P' }
    Fine: { $ref: '#/components/parameters/Real' }
    Real: { name: r, in: query, schema: { type: string } }
  requestBodies: { B: { $ref: '#/components/requestBodies/B' } }
  responses: { R: { $ref: '#/components/responses/R' } }
  headers: { H: { $ref: '#/components/headers/H' } }
  examples: { E: { $ref: '#/components/examples/E' } }
  securitySchemes: { S: { $ref: '#/components/securitySchemes/S' } }",
    );
    let itself = |name: &str, kind: &str| {
        format!("`{name}` is a $ref to itself, so it is ignored (at components.{kind}.{name})")
    };
    assert_eq!(
        said,
        [
            "`P` and `Q` are $refs to each other, so they are ignored (at components.parameters.P)"
                .to_string(),
            itself("B", "requestBodies"),
            itself("R", "responses"),
            itself("H", "headers"),
            itself("E", "examples"),
            itself("S", "securitySchemes"),
        ]
    );
    let swagger = problems(
        "
swagger: '2.0'
info: { title: t, version: '1' }
paths:
  /a:
    get:
      responses: { '200': { $ref: '#/responses/R' } }
responses: { R: { $ref: '#/responses/R' } }",
    );
    assert_eq!(
        swagger,
        ["`R` is a $ref to itself, so it is ignored (at responses.R)"]
    );
}
