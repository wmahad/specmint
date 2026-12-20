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
