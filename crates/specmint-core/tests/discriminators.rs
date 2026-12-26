use specmint::adapter::{
    EnumValue, MemberTag, ParsedSpec, SchemaNode, SpecNote, SpecProblem, parse_and_validate,
    parse_openapi, propagate_discriminators,
};
use specmint::config::Validation;

const FIXTURE: &[u8] = include_bytes!("fixtures/discriminators.openapi.yaml");

fn preserved() -> ParsedSpec {
    parse_openapi(FIXTURE).unwrap()
}

fn strings(values: &[&str]) -> Vec<EnumValue> {
    values
        .iter()
        .map(|value| EnumValue::String(value.to_string()))
        .collect()
}

fn tag(values: &[&str]) -> SchemaNode {
    SchemaNode::Enum {
        values: strings(values),
        nullable: false,
        description: None,
        is_const: true,
    }
}

fn property<'s>(schema: &'s SchemaNode, name: &str) -> (&'s SchemaNode, bool) {
    let SchemaNode::Object {
        properties,
        required,
        ..
    } = schema
    else {
        panic!("not an object: {schema:?}");
    };
    (
        &properties[name],
        required.iter().any(|required| required == name),
    )
}

fn union_tags(spec: &ParsedSpec, union: &SchemaNode) -> Vec<MemberTag> {
    let (SchemaNode::OneOf {
        items,
        discriminator: Some(discriminator),
        ..
    }
    | SchemaNode::AnyOf {
        items,
        discriminator: Some(discriminator),
        ..
    }) = union
    else {
        panic!("not a discriminated union: {union:?}");
    };
    items
        .iter()
        .map(|item| discriminator.member_tag(item, &spec.schemas))
        .collect()
}

#[test]
fn an_any_of_keeps_its_discriminator() {
    let spec = preserved();
    assert_eq!(
        union_tags(&spec, &spec.schemas["Pet"]),
        [
            MemberTag::Narrow(strings(&["Dog"])),
            MemberTag::Narrow(strings(&["Cat"]))
        ]
    );
}

#[test]
fn a_mapping_names_each_member_and_a_bare_schema_name_counts_as_a_ref() {
    let spec = preserved();
    assert_eq!(
        union_tags(&spec, &spec.schemas["Payment"]),
        [
            MemberTag::Narrow(strings(&["card"])),
            MemberTag::Narrow(strings(&["wallet"]))
        ]
    );
}

#[test]
fn a_member_that_fixes_the_property_keeps_its_own_values() {
    let spec = preserved();
    assert_eq!(
        union_tags(&spec, &spec.schemas["Shape"]),
        [
            MemberTag::Free,
            MemberTag::Free,
            MemberTag::Narrow(strings(&["tri"]))
        ]
    );
}

#[test]
fn a_mapping_the_member_rules_out_is_a_conflict_and_a_non_object_is_free() {
    let spec = preserved();
    assert_eq!(
        union_tags(&spec, &spec.schemas["Note"]),
        [
            MemberTag::Conflict(strings(&["note"])),
            MemberTag::Narrow(strings(&["label"])),
            MemberTag::Free
        ]
    );
}

#[test]
fn a_one_of_beside_properties_keeps_both() {
    let spec = preserved();
    let SchemaNode::AllOf { items, .. } = &spec.schemas["Event"] else {
        panic!("{:?}", spec.schemas["Event"]);
    };
    assert!(matches!(
        &items[0],
        SchemaNode::OneOf {
            discriminator: Some(_),
            ..
        }
    ));
    assert!(property(&items[1], "id").1);
    assert!(property(&items[1], "type").1);
}

#[test]
fn a_child_of_a_discriminated_base_is_narrowed_to_its_mapped_or_own_name() {
    let spec = preserved();
    for (child, value) in [("Car", "car"), ("Bike", "Bike")] {
        let SchemaNode::AllOf { items, .. } = &spec.schemas[child] else {
            panic!("{:?}", spec.schemas[child]);
        };
        assert_eq!(
            items[0],
            SchemaNode::Ref {
                name: "Vehicle".into()
            }
        );
        assert_eq!(
            property(items.last().unwrap(), "kind"),
            (&tag(&[value]), true),
            "{child}"
        );
    }
    assert!(matches!(
        property(&spec.schemas["Vehicle"], "kind").0,
        SchemaNode::Primitive { .. }
    ));
}

#[test]
fn propagate_writes_each_members_tag_into_its_own_schema() {
    let spec = propagate_discriminators(preserved());

    assert_eq!(
        property(&spec.schemas["CardPayment"], "method"),
        (&tag(&["card"]), true)
    );
    assert_eq!(
        property(&spec.schemas["Dog"], "pet-type"),
        (&tag(&["Dog"]), true)
    );
    assert_eq!(
        property(&spec.schemas["Triangle"], "shape"),
        (&tag(&["tri"]), true)
    );
    assert_eq!(
        property(&spec.schemas["Label"], "kind"),
        (&tag(&["label"]), true)
    );
    assert_eq!(
        property(&spec.schemas["Memo"], "kind"),
        (
            &SchemaNode::Enum {
                values: strings(&["memo"]),
                nullable: false,
                description: None,
                is_const: false,
            },
            true
        )
    );
    assert_eq!(
        spec.schemas["Circle"],
        preserved().schemas["Circle"],
        "a member that already fixes its tag is left as written"
    );
    assert!(
        union_tags(&spec, &spec.schemas["Payment"])
            .iter()
            .all(|tag| *tag == MemberTag::Free)
    );
}

#[test]
fn propagate_merges_the_values_of_every_union_a_member_is_in() {
    let spec = propagate_discriminators(
        parse_openapi(
            br##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    A:
      oneOf: [{ $ref: "#/components/schemas/Leaf" }]
      discriminator: { propertyName: kind, mapping: { a: Leaf } }
    B:
      oneOf: [{ $ref: "#/components/schemas/Leaf" }]
      discriminator: { propertyName: kind, mapping: { b: Leaf } }
    Leaf:
      type: object
      properties:
        kind: { type: string }
"##,
        )
        .unwrap(),
    );
    assert_eq!(
        property(&spec.schemas["Leaf"], "kind"),
        (&tag(&["a", "b"]), true)
    );
    assert_eq!(
        union_tags(&spec, &spec.schemas["A"]),
        [MemberTag::Narrow(strings(&["a"]))]
    );
}

#[test]
fn a_discriminator_that_cannot_work_as_written_is_a_spec_problem_where_the_spec_declares_it() {
    let (_, findings) = parse_and_validate(FIXTURE, Validation::Warn).unwrap();
    let at = |message: &str, location: &str| SpecProblem {
        message: message.into(),
        location: location.into(),
    };
    assert_eq!(
        findings.problems,
        [
            at(
                "discriminator value `note` maps to `Memo`, whose `kind` allows only `memo`",
                "components.schemas.Note.discriminator.mapping.note",
            ),
            at(
                "discriminator mapping `ghost` points at `Ghost`, which is not a schema",
                "components.schemas.Note.discriminator.mapping.ghost",
            ),
            at(
                "discriminator mapping `outsider` points at `Click`, which is not one of the oneOf members",
                "components.schemas.Note.discriminator.mapping.outsider",
            ),
            at(
                "a member that is not an object cannot carry the discriminator property `kind`",
                "components.schemas.Note.oneOf[2]",
            ),
        ]
    );
}

#[test]
fn a_member_that_leaves_the_discriminator_property_undeclared_is_a_note() {
    let (_, findings) = parse_and_validate(FIXTURE, Validation::Warn).unwrap();
    assert_eq!(
        findings.notes,
        [SpecNote {
            message: "`Triangle` also allows `triangle` for `shape`, which the mapping does not list for it; the union leaves it out".into(),
            location: "components.schemas.Shape.oneOf[2]".into(),
        }, SpecNote {
            message: "`Label` does not declare the discriminator property `kind`".into(),
            location: "components.schemas.Note.oneOf[1]".into(),
        }]
    );
}

#[test]
fn a_child_of_a_base_reports_a_mapping_that_does_not_extend_it() {
    let (_, findings) = parse_and_validate(
        br##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    Base:
      type: object
      required: [kind]
      discriminator: { propertyName: kind, mapping: { stray: Stray } }
      properties:
        kind: { type: string }
    Stray:
      type: object
      properties:
        kind: { type: string }
"##,
        Validation::Warn,
    )
    .unwrap();
    assert_eq!(
        findings.problems,
        [SpecProblem {
            message:
                "discriminator mapping `stray` points at `Stray`, which does not extend `Base`"
                    .into(),
            location: "components.schemas.Base.discriminator.mapping.stray".into(),
        }]
    );
}

#[test]
fn discriminator_findings_are_skipped_when_validation_is_off() {
    let (_, findings) = parse_and_validate(FIXTURE, Validation::Off).unwrap();
    assert!(
        findings.problems.is_empty() && findings.notes.is_empty(),
        "{findings:?}"
    );
}

const EDGES: &[u8] = include_bytes!("fixtures/discriminator-edges.openapi.yaml");

fn edges() -> ParsedSpec {
    parse_openapi(EDGES).unwrap()
}

fn edge_findings() -> specmint::adapter::SpecFindings {
    parse_and_validate(EDGES, Validation::Warn).unwrap().1
}

fn problem_at(location: &str) -> Vec<String> {
    edge_findings()
        .problems
        .into_iter()
        .filter(|problem| problem.location == location)
        .map(|problem| problem.message)
        .collect()
}

fn note_at(location: &str) -> Vec<String> {
    edge_findings()
        .notes
        .into_iter()
        .filter(|note| note.location == location)
        .map(|note| note.message)
        .collect()
}

#[test]
fn an_integer_property_without_a_mapping_leaves_the_member_untagged_and_is_a_problem() {
    let spec = edges();
    assert_eq!(
        union_tags(&spec, &spec.schemas["Level"]),
        [MemberTag::Free, MemberTag::Free]
    );
    assert_eq!(
        union_tags(&spec, &spec.schemas["MappedLevel"]),
        [
            MemberTag::Narrow(vec![EnumValue::Number(1.0)]),
            MemberTag::Narrow(vec![EnumValue::Number(2.0)])
        ]
    );
    assert_eq!(
        problem_at("components.schemas.Level.oneOf[1]"),
        [
            "`HighLevel` has no mapping entry and its schema name cannot be a value of `level`, which is an integer; map a key it can use"
        ]
    );
    assert!(problem_at("components.schemas.MappedLevel.oneOf[0]").is_empty());
}

#[test]
fn a_mapping_key_the_property_type_cannot_hold_is_a_problem() {
    let (_, findings) = parse_and_validate(
        br##"
openapi: 3.0.3
info: { title: t, version: "1" }
paths: {}
components:
  schemas:
    U:
      oneOf: [{ $ref: "#/components/schemas/L" }]
      discriminator: { propertyName: level, mapping: { low: L } }
    L:
      type: object
      required: [level]
      properties:
        level: { type: integer }
"##,
        Validation::Warn,
    )
    .unwrap();
    assert_eq!(
        findings.problems[0].message,
        "discriminator mapping `low` cannot be a value of `level`, which is an integer"
    );
}

#[test]
fn a_member_that_is_a_union_is_never_tagged_with_its_own_name() {
    let spec = edges();
    assert_eq!(
        union_tags(&spec, &spec.schemas["Creature"]),
        [MemberTag::Free, MemberTag::Narrow(strings(&["Bird"]))]
    );
    assert_eq!(
        union_tags(&spec, &spec.schemas["Thing"]),
        [MemberTag::Free, MemberTag::Narrow(strings(&["Rock"]))]
    );
    assert_eq!(
        note_at("components.schemas.Thing.oneOf[0]"),
        ["`Gadget` is itself a union whose members do not all fix `kind`, so it stays untagged"]
    );
    assert!(note_at("components.schemas.Creature.oneOf[0]").is_empty());
}

#[test]
fn preserve_and_propagate_tag_a_nested_union_the_same_way() {
    let spec = edges();
    assert_eq!(
        union_tags(&spec, &spec.schemas["Wild"]),
        [
            MemberTag::Narrow(strings(&["wolf", "fox"])),
            MemberTag::Narrow(strings(&["Hawk"]))
        ]
    );
    let propagated = propagate_discriminators(edges());
    let SchemaNode::AllOf { items, .. } = &propagated.schemas["Pack"] else {
        panic!("{:?}", propagated.schemas["Pack"]);
    };
    assert!(matches!(&items[0], SchemaNode::OneOf { .. }));
    assert_eq!(property(&items[1], "kind"), (&tag(&["wolf", "fox"]), true));
    assert_eq!(
        union_tags(&propagated, &propagated.schemas["Wild"]),
        [MemberTag::Free, MemberTag::Free]
    );
}

#[test]
fn two_bases_that_tag_a_child_differently_are_a_problem_and_pin_nothing() {
    let spec = edges();
    assert_eq!(
        spec.schemas["Both"],
        SchemaNode::AllOf {
            items: vec![
                SchemaNode::Ref {
                    name: "Left".into()
                },
                SchemaNode::Ref {
                    name: "Right".into()
                }
            ],
            nullable: false,
        }
    );
    assert_eq!(
        problem_at("components.schemas.Both"),
        [
            "`Both` inherits the discriminator property `k` from `Left` and `Right`, which tag it with values no schema can satisfy together"
        ]
    );
}

#[test]
fn a_schema_name_that_is_also_a_mapping_key_for_another_schema_is_ambiguous() {
    assert_eq!(
        problem_at("components.schemas.Twin.oneOf[0]"),
        [
            "`Alpha` is tagged with its schema name, but the mapping key `Alpha` already points at `Beta`; the tag is ambiguous"
        ]
    );
}

#[test]
fn an_all_of_beside_properties_keeps_the_properties() {
    let spec = edges();
    let SchemaNode::AllOf { items, .. } = &spec.schemas["Truck"] else {
        panic!("{:?}", spec.schemas["Truck"]);
    };
    assert_eq!(
        items[0],
        SchemaNode::Ref {
            name: "Machine".into()
        }
    );
    assert!(property(&items[1], "load").1);
    assert_eq!(
        property(items.last().unwrap(), "kind"),
        (&tag(&["truck"]), true)
    );
}

#[test]
fn a_grandchild_gets_the_base_tag_and_its_parent_allows_it() {
    let spec = edges();
    let pinned = |name: &str| {
        let SchemaNode::AllOf { items, .. } = &spec.schemas[name] else {
            panic!("{:?}", spec.schemas[name]);
        };
        property(items.last().unwrap(), "kind").0.clone()
    };
    assert_eq!(pinned("Sedan"), tag(&["Sedan"]));
    assert_eq!(pinned("Car"), tag(&["Car", "Sedan"]));
    assert_eq!(
        union_tags(&spec, &spec.schemas["Fleet"]),
        [MemberTag::Free, MemberTag::Free, MemberTag::Free]
    );
    assert!(problem_at("components.schemas.Sedan").is_empty());
}

#[test]
fn an_inline_member_that_fixes_the_property_is_its_own_tag() {
    let spec = edges();
    assert_eq!(
        union_tags(&spec, &spec.schemas["Signal"]),
        [
            MemberTag::Narrow(strings(&["Ping"])),
            MemberTag::Narrow(strings(&["burst"])),
            MemberTag::Free
        ]
    );
    assert_eq!(
        union_tags(&spec, &spec.schemas["Loose"]),
        [MemberTag::Narrow(strings(&["Ping"])), MemberTag::Free]
    );
    assert_eq!(
        note_at("components.schemas.Loose.oneOf[1]"),
        ["an inline member does not declare the discriminator property `kind`"]
    );
}

#[test]
fn propagate_pins_an_inline_member_in_place() {
    let spec = propagate_discriminators(edges());
    let SchemaNode::OneOf { items, .. } = &spec.schemas["Signal"] else {
        panic!("{:?}", spec.schemas["Signal"]);
    };
    assert_eq!(property(&items[1], "kind"), (&tag(&["burst"]), true));
}

fn parsed_with_findings(schemas: &str) -> (ParsedSpec, specmint::adapter::SpecFindings) {
    let document = format!(
        "openapi: 3.0.3\ninfo: {{ title: t, version: \"1\" }}\npaths: {{}}\ncomponents:\n  schemas:\n{schemas}"
    );
    parse_and_validate(document.as_bytes(), Validation::Warn).unwrap()
}

fn messages(findings: &specmint::adapter::SpecFindings) -> (Vec<String>, Vec<String>) {
    (
        findings.problems.iter().map(ToString::to_string).collect(),
        findings.notes.iter().map(ToString::to_string).collect(),
    )
}

#[test]
fn an_unmapped_member_keeps_every_value_it_allows() {
    let (spec, _) = parsed_with_findings(
        r##"    Pet:
      oneOf: [{ $ref: "#/components/schemas/Dog" }]
      discriminator: { propertyName: kind }
    Dog:
      type: object
      properties:
        kind: { type: string, enum: [Dog, Puppy] }
"##,
    );
    assert_eq!(
        union_tags(&spec, &spec.schemas["Pet"]),
        [MemberTag::Narrow(strings(&["Dog", "Puppy"]))]
    );
}

#[test]
fn a_mapping_that_leaves_out_a_value_the_member_allows_is_a_note() {
    let (_, findings) = parsed_with_findings(
        r##"    Pet:
      oneOf: [{ $ref: "#/components/schemas/Dog" }]
      discriminator: { propertyName: kind, mapping: { dog: Dog } }
    Dog:
      type: object
      required: [kind]
      properties:
        kind: { type: string, enum: [dog, puppy] }
"##,
    );
    assert_eq!(
        messages(&findings).1,
        [
            "`Dog` also allows `puppy` for `kind`, which the mapping does not list for it; the union leaves it out (at components.schemas.Pet.oneOf[0])"
        ]
    );
}

#[test]
fn a_child_with_inner_variants_keeps_its_base_tag() {
    let (spec, findings) = parsed_with_findings(
        r##"    Base:
      type: object
      required: [kind]
      discriminator: { propertyName: kind }
      properties:
        kind: { type: string }
    V:
      allOf:
        - $ref: "#/components/schemas/Base"
        - oneOf:
            - { type: object, properties: { a: { type: string } } }
            - { type: object, properties: { b: { type: string } } }
"##,
    );
    let SchemaNode::AllOf { items, .. } = &spec.schemas["V"] else {
        panic!("{:?}", spec.schemas["V"]);
    };
    assert_eq!(
        property(items.last().unwrap(), "kind"),
        (&tag(&["V"]), true)
    );
    assert!(findings.notes.is_empty(), "{findings:?}");
}

#[test]
fn a_child_whose_inner_variants_partly_fix_the_property_is_a_note() {
    let (_, findings) = parsed_with_findings(
        r##"    Base:
      type: object
      required: [kind]
      discriminator: { propertyName: kind }
      properties:
        kind: { type: string }
    V:
      allOf:
        - $ref: "#/components/schemas/Base"
        - oneOf:
            - { type: object, properties: { kind: { type: string, enum: [a] } } }
            - { type: object, properties: { b: { type: string } } }
"##,
    );
    assert_eq!(
        messages(&findings).1,
        [
            "`V` has variants of which only some fix `kind`, so it stays untagged (at components.schemas.V)"
        ]
    );
}

#[test]
fn an_inherited_child_whose_name_the_property_cannot_hold_is_a_problem() {
    let (_, findings) = parsed_with_findings(
        r##"    Base:
      type: object
      required: [level]
      discriminator: { propertyName: level }
      properties:
        level: { type: integer }
    Child:
      allOf: [{ $ref: "#/components/schemas/Base" }]
"##,
    );
    assert_eq!(
        messages(&findings).0,
        [
            "`Child` has no mapping entry and its schema name cannot be a value of `level`, which is an integer; map a key it can use (at components.schemas.Child)"
        ]
    );
}

#[test]
fn an_inherited_child_whose_name_is_another_schemas_mapping_key_is_a_problem() {
    let (_, findings) = parsed_with_findings(
        r##"    Base:
      type: object
      required: [kind]
      discriminator: { propertyName: kind, mapping: { First: Second } }
      properties:
        kind: { type: string }
    First:
      allOf: [{ $ref: "#/components/schemas/Base" }]
    Second:
      allOf: [{ $ref: "#/components/schemas/Base" }]
"##,
    );
    assert_eq!(
        messages(&findings).0,
        [
            "`First` is tagged with its schema name, but the mapping key `First` already points at `Second`; the tag is ambiguous (at components.schemas.First)"
        ]
    );
}

#[test]
fn an_inherited_child_narrowed_by_its_mapping_is_a_note() {
    let (_, findings) = parsed_with_findings(
        r##"    Base:
      type: object
      required: [kind]
      discriminator: { propertyName: kind, mapping: { a: Child } }
      properties:
        kind: { type: string }
    Child:
      allOf:
        - $ref: "#/components/schemas/Base"
        - { type: object, properties: { kind: { type: string, enum: [a, b] } } }
"##,
    );
    assert_eq!(
        messages(&findings).1,
        [
            "`Child` also allows `b` for `kind`, which its discriminator tag leaves out (at components.schemas.Child)"
        ]
    );
}

#[test]
fn an_all_of_cycle_is_tagged_once() {
    let (spec, _) = parsed_with_findings(
        r##"    Base:
      type: object
      required: [kind]
      discriminator: { propertyName: kind }
      properties:
        kind: { type: string }
    A:
      allOf:
        - $ref: "#/components/schemas/Base"
        - $ref: "#/components/schemas/B"
    B:
      allOf: [{ $ref: "#/components/schemas/A" }]
"##,
    );
    for (name, values) in [("A", ["A", "B"]), ("B", ["B", "A"])] {
        let SchemaNode::AllOf { items, .. } = &spec.schemas[name] else {
            panic!("{:?}", spec.schemas[name]);
        };
        assert_eq!(
            property(items.last().unwrap(), "kind"),
            (&tag(&values), true),
            "{name}"
        );
    }
}

#[test]
fn an_inline_all_of_member_that_fixes_the_property_is_its_own_tag() {
    let (spec, findings) = parsed_with_findings(
        r##"    U:
      oneOf:
        - allOf:
            - { type: object, properties: { kind: { type: string, enum: [a] } } }
            - { type: object, properties: { n: { type: string } } }
      discriminator: { propertyName: kind }
"##,
    );
    assert_eq!(
        union_tags(&spec, &spec.schemas["U"]),
        [MemberTag::Narrow(strings(&["a"]))]
    );
    assert!(findings.notes.is_empty(), "{findings:?}");
}

#[test]
fn propagate_leaves_a_tag_at_the_union_when_it_would_rule_out_a_child() {
    let (spec, _) = parsed_with_findings(
        r##"    U:
      oneOf: [{ $ref: "#/components/schemas/Car" }]
      discriminator: { propertyName: kind, mapping: { Car: Car } }
    Base:
      type: object
      required: [kind]
      discriminator: { propertyName: kind }
      properties:
        kind: { type: string }
    Car:
      allOf: [{ $ref: "#/components/schemas/Base" }, { type: object }]
    Sedan:
      allOf: [{ $ref: "#/components/schemas/Car" }, { type: object }]
"##,
    );
    let parsed = spec.schemas["Car"].clone();
    assert_eq!(propagate_discriminators(spec).schemas["Car"], parsed);
}
