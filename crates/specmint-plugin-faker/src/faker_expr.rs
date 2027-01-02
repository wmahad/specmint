use crate::all_of::{
    Combined, Shape, adds_to_an_object, has_typed_extras, is_array, is_reference_to_any_object,
    items_of, needs_empty_list,
};
use crate::helpers::{Helper, Helpers};
use crate::names;
use crate::patterns::{faker_gap, faker_throws};
use crate::syntax::{CLASS_PUNCTUATION, Translated, expand, translate, unicode_escapes};
use crate::{DateParser, FactoryNames, FactoryParam, RegexGenerator, TypeMode, factory_param};
use specmint::adapter::{
    Constraints, Discriminator, EnumValue, MemberTag, NumberBounds, PrimitiveKind, SchemaMap,
    SchemaNode, fixed_values, object_allows_null,
};
use specmint::config::Mapped;
use specmint::cycles::{CycleKind, Cycles, resolve_ref_name};
use specmint::naming::{Naming, object_key, property_key, quote, regex_literal};
use specmint_plugin_ts::{SchemaTypeNames, TagType};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypePath {
    text: String,
    in_union: bool,
}

impl TypePath {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            in_union: false,
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    pub fn in_union(&self) -> Self {
        Self {
            text: self.text.clone(),
            in_union: true,
        }
    }

    pub fn property(&self, name: &str) -> Self {
        let key = quote(name);
        let text = if self.in_union {
            format!(
                "(NonNullable<{}> extends infer M ? M extends unknown ? {key} extends keyof M ? M[{key}] : never : never : never)",
                self.text
            )
        } else {
            format!("NonNullable<{}>[{key}]", self.text)
        };
        Self {
            text,
            in_union: self.in_union,
        }
    }

    pub fn item(&self) -> Self {
        let text = if self.in_union {
            format!(
                "Extract<NonNullable<{}>, ReadonlyArray<unknown>>[number]",
                self.text
            )
        } else {
            format!("NonNullable<{}>[number]", self.text)
        };
        Self {
            text,
            in_union: self.in_union,
        }
    }
}

#[derive(Clone, Copy)]
pub struct FakerCtx<'a> {
    pub root_schema: Option<&'a str>,
    pub cycles: &'a Cycles<'a>,
    pub factory_names: &'a FactoryNames,
    pub schema_types: &'a SchemaTypeNames<'a>,
    pub type_path: Option<&'a TypePath>,
    pub helpers: &'a Helpers,
    pub values: ValueOptions,
}

#[derive(Clone, Copy)]
pub struct ValueOptions {
    pub type_mode: TypeMode,
    pub date_parser: DateParser,
    pub regex_generator: RegexGenerator,
}

impl ValueOptions {
    fn unknown_value(self) -> &'static str {
        match self.type_mode {
            TypeMode::Inferred => "undefined as unknown",
            TypeMode::Schema => "undefined as never",
        }
    }
}

impl<'a> FakerCtx<'a> {
    pub fn for_schema(
        root_schema: Option<&'a str>,
        cycles: &'a Cycles<'a>,
        factory_names: &'a FactoryNames,
        schema_types: &'a SchemaTypeNames<'a>,
        helpers: &'a Helpers,
        values: ValueOptions,
    ) -> Self {
        Self {
            root_schema,
            cycles,
            factory_names,
            schema_types,
            type_path: None,
            helpers,
            values,
        }
    }

    pub fn with_type(self, type_path: Option<&'a TypePath>) -> Self {
        Self { type_path, ..self }
    }
}

pub fn faker_expr(
    schema: &SchemaNode,
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> String {
    match schema {
        SchemaNode::Ref { name } => {
            let resolved = resolve_ref_name(name, schemas);
            if ctx.root_schema == Some(resolved) {
                return "undefined as never".into();
            }
            ref_factory_call(name, naming, schemas, ctx.factory_names)
        }
        SchemaNode::Primitive {
            primitive: PrimitiveKind::String,
            format: Some(format),
            ..
        } if ctx.schema_types.binary_as_blob() && format == "binary" => {
            "new Blob([faker.string.alphanumeric(24)])".into()
        }
        SchemaNode::Primitive {
            primitive,
            format,
            constraints,
            ..
        } => mapped_faker(*primitive, format.as_deref(), constraints, ctx)
            .unwrap_or_else(|| primitive_faker(*primitive, format.as_deref(), constraints, ctx)),
        SchemaNode::Enum { values, .. } => {
            let literals = enum_literal_list(values);
            match ctx.type_path {
                _ if literals.is_empty() => "undefined as never".into(),
                Some(path) => {
                    let type_name = path.as_str();
                    let union = values
                        .iter()
                        .map(EnumValue::literal)
                        .collect::<Vec<_>>()
                        .join(" | ");
                    format!(
                        "faker.helpers.arrayElement([{literals}] as Array<Extract<{type_name}, {union}>>)"
                    )
                }
                None => format!("faker.helpers.arrayElement([{literals}])"),
            }
        }
        SchemaNode::Array { items, .. } => {
            let item_path = ctx.type_path.map(TypePath::item);
            let ctx = ctx.with_type(item_path.as_ref());
            let inner = match items.as_ref() {
                SchemaNode::Ref { name } => {
                    let resolved = resolve_ref_name(name, schemas);
                    if ctx.root_schema == Some(resolved) {
                        return "[]".into();
                    }
                    ref_factory_call(name, naming, schemas, ctx.factory_names)
                }
                other => faker_expr(other, naming, schemas, ctx),
            };
            let array_of = ctx.helpers.name(Helper::ArrayOf);
            format!("{array_of}(() => ({inner}))")
        }
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => {
            if properties.is_empty() && additional_properties.is_none() {
                return "{}".into();
            }
            let mut parts = Vec::new();
            for (prop, prop_schema) in properties {
                parts.push(object_property_entry(
                    prop,
                    prop_schema,
                    naming,
                    schemas,
                    ctx,
                ));
            }
            if let Some(ap) = additional_properties {
                let _ = ap;
            }
            if parts.is_empty() {
                return "{}".into();
            }
            let body = parts.join(",\n");
            format!("{{\n{body},\n  }}")
        }
        SchemaNode::AllOf { items, nullable } => {
            let combined = Combined::of(items, *nullable, schemas);
            if let Some(combined) = combined.as_ref().filter(|found| !found.is_only_objects()) {
                return match member_to_keep(combined, items, schemas, ctx) {
                    Some(member) => object_expr(&[member], naming, schemas, ctx),
                    None => combined_expr(combined, items, naming, schemas, ctx),
                };
            }
            let typed_extras = items.iter().any(|item| has_typed_extras(item, schemas));
            let members: Vec<&SchemaNode> = items
                .iter()
                .filter(|item| combined.is_none() || adds_to_an_object(item, schemas))
                .filter(|item| !typed_extras || !is_reference_to_any_object(item, schemas))
                .filter(|item| {
                    map_value(item, schemas).is_none_or(|value| {
                        items
                            .iter()
                            .filter(|other| !matches!(other, SchemaNode::Ref { .. }))
                            .filter_map(|other| map_value(other, schemas))
                            .all(|other| other == value)
                    })
                })
                .collect();
            object_expr(&members, naming, schemas, ctx)
        }
        SchemaNode::OneOf {
            items,
            discriminator,
            ..
        }
        | SchemaNode::AnyOf {
            items,
            discriminator,
            ..
        } => faker_union_expr(items, discriminator.as_ref(), naming, schemas, ctx),
        SchemaNode::Unknown { .. } => ctx.values.unknown_value().into(),
    }
}

fn map_value<'a>(schema: &'a SchemaNode, schemas: &'a SchemaMap) -> Option<&'a SchemaNode> {
    let schema = match schema {
        SchemaNode::Ref { name } => schemas.get(resolve_ref_name(name, schemas))?,
        schema => schema,
    };
    match schema {
        SchemaNode::Object {
            properties,
            additional_properties: Some(value),
            ..
        } if properties.is_empty() => Some(value),
        _ => None,
    }
}

fn object_property_entry(
    prop: &str,
    prop_schema: &SchemaNode,
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> String {
    let key = object_key(prop);
    let prop_path = ctx.type_path.map(|p| p.property(prop));
    let ctx = ctx.with_type(prop_path.as_ref());
    let kind = match ctx.root_schema {
        Some(root) => ctx.cycles.property_kind(root, prop_schema),
        None => CycleKind::None,
    };

    match kind {
        CycleKind::SelfRef => {
            let expr: String = if is_array(prop_schema, schemas) {
                "[]".into()
            } else {
                "undefined as never".into()
            };
            format!("    {key}: {expr}")
        }
        CycleKind::Mutual => {
            let expr = faker_expr_for_property(prop, prop_schema, naming, schemas, ctx);
            format!("    get {key}() {{ return {expr}; }}")
        }
        CycleKind::None => {
            let expr = faker_expr_for_property(prop, prop_schema, naming, schemas, ctx);
            format!("    {key}: {expr}")
        }
    }
}

fn faker_union_expr(
    items: &[SchemaNode],
    discriminator: Option<&Discriminator>,
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> String {
    let concrete: Vec<&SchemaNode> = items
        .iter()
        .filter(|i| {
            !matches!(
                i,
                SchemaNode::Primitive {
                    primitive: PrimitiveKind::Null,
                    ..
                }
            )
        })
        .collect();
    let items = if concrete.is_empty() {
        items.iter().collect::<Vec<_>>()
    } else {
        concrete
    };
    let members = reachable_members(items, discriminator, schemas);
    if members.is_empty() {
        return "undefined as never".into();
    }
    let entries: Vec<Option<TagEntry>> = members
        .iter()
        .map(|(item, tag)| tag_entry(item, tag, discriminator, naming, schemas, ctx))
        .collect();
    if members.len() == 1 && entries[0].is_none() {
        return faker_expr(members[0].0, naming, schemas, ctx);
    }
    let branches = union_branches(&members, &entries, naming, schemas, ctx);
    if branches.is_empty() {
        return "undefined as never".into();
    }
    format!("faker.helpers.arrayElement([{}])()", branches.join(", "))
}

fn ref_factory_call(
    schema_name: &str,
    naming: &Naming,
    schemas: &SchemaMap,
    factory_names: &FactoryNames,
) -> String {
    let factory = factory_names.schema(naming, schema_name);
    match schemas.get(schema_name) {
        Some(SchemaNode::Enum { .. }) => format!("{factory}()"),
        Some(SchemaNode::Ref { name }) => ref_factory_call(name, naming, schemas, factory_names),
        _ => format!("{factory}()"),
    }
}

fn reachable_members<'a>(
    items: Vec<&'a SchemaNode>,
    discriminator: Option<&Discriminator>,
    schemas: &SchemaMap,
) -> Vec<(&'a SchemaNode, MemberTag)> {
    items
        .into_iter()
        .map(|item| (item, MemberTag::of(discriminator, item, schemas)))
        .filter(|(_, tag)| !matches!(tag, MemberTag::Conflict(_)))
        .collect()
}

enum TagEntry {
    Set(String),
    Assert(String),
}

fn tag_entry(
    item: &SchemaNode,
    tag: &MemberTag,
    discriminator: Option<&Discriminator>,
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> Option<TagEntry> {
    let (MemberTag::Narrow(values), Some(discriminator)) = (tag, discriminator) else {
        return None;
    };
    let property = &discriminator.property_name;
    let already_tagged = values.len() > 1
        && fixed_values(item, property, schemas)
            .is_some_and(|own| own.iter().all(|value| values.contains(value)));
    if already_tagged {
        let SchemaNode::Ref { name } = item else {
            return None;
        };
        let factory = ctx.factory_names.schema(naming, name);
        let instance = match factory_param(item, schemas, ctx.values.type_mode) {
            FactoryParam::Generic => "<object>",
            _ => "",
        };
        return Some(TagEntry::Assert(format!(
            "ReturnType<typeof {factory}{instance}> & {{ {}: {} }}",
            property_key(property),
            ctx.schema_types.tag_type(item, property, values)
        )));
    }
    let value = &values[0];
    let cast = match ctx.schema_types.tag_member(item, property, value) {
        TagType::Literal(_) => "const".to_string(),
        TagType::EnumMember(ty) => ty,
    };
    Some(TagEntry::Set(format!(
        "{}: {} as {cast}",
        object_key(property),
        value.literal()
    )))
}

fn union_branches(
    members: &[(&SchemaNode, MemberTag)],
    entries: &[Option<TagEntry>],
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> Vec<String> {
    let all_refs = members
        .iter()
        .all(|(item, _)| matches!(item, SchemaNode::Ref { .. }));
    let union_path = ctx.type_path.map(TypePath::in_union);
    let member_ctx = if all_refs {
        ctx
    } else {
        ctx.with_type(union_path.as_ref())
    };
    members
        .iter()
        .zip(entries)
        .filter(|((item, _), _)| match item {
            SchemaNode::Ref { name } if all_refs => {
                ctx.root_schema != Some(resolve_ref_name(name, schemas))
            }
            _ => true,
        })
        .map(|((item, _), entry)| {
            let expr = match item {
                SchemaNode::Ref { name } if all_refs => {
                    ref_factory_call(name, naming, schemas, ctx.factory_names)
                }
                other => faker_expr(other, naming, schemas, member_ctx),
            };
            match entry {
                Some(TagEntry::Set(entry)) => {
                    let allows_null =
                        matches!(item, SchemaNode::Ref { .. }) && object_allows_null(item, schemas);
                    let spread = match (allows_null, expr.contains(" as ")) {
                        (false, _) => expr,
                        (true, false) => format!("{expr}!"),
                        (true, true) => format!("({expr})!"),
                    };
                    format!("() => ({{ ...{spread}, {entry} }})")
                }
                Some(TagEntry::Assert(ty)) => format!("() => ({expr} as {ty})"),
                None => format!("() => ({expr})"),
            }
        })
        .collect()
}

fn member_to_keep<'a>(
    combined: &Combined<'a>,
    items: &'a [SchemaNode],
    schemas: &'a SchemaMap,
    ctx: FakerCtx<'_>,
) -> Option<&'a SchemaNode> {
    let refers_to_root = |item: &SchemaNode| {
        matches!(item, SchemaNode::Ref { name }
            if ctx.root_schema == Some(resolve_ref_name(name, schemas)))
    };
    combined
        .only_member(items, schemas)
        .filter(|member| combined.shapes() != [&Shape::Null] && !refers_to_root(member))
}

fn combined_expr(
    combined: &Combined<'_>,
    items: &[SchemaNode],
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> String {
    let shapes = combined.shapes();
    let cast_path = ctx.type_path;
    let member_path = cast_path
        .filter(|_| combined.has_union)
        .map(TypePath::in_union);
    let ctx = ctx.with_type(member_path.as_ref().or(cast_path));
    let own_factory = items.iter().find(|item| {
        matches!(item, SchemaNode::Ref { name }
            if ctx.root_schema != Some(resolve_ref_name(name, schemas)))
            && combined.is_written_by(item, schemas)
    });
    let expr = match (own_factory, shapes.as_slice()) {
        (Some(member), _) => faker_expr(member, naming, schemas, ctx),
        (None, [only]) => shape_expr(only, naming, schemas, ctx),
        (None, several) => {
            let branches: Vec<String> = several
                .iter()
                .map(|shape| format!("() => ({})", shape_expr(shape, naming, schemas, ctx)))
                .collect();
            format!("faker.helpers.arrayElement([{}])()", branches.join(", "))
        }
    };
    let typed_apart = shapes.iter().any(|shape| match shape {
        Shape::Enum(_) | Shape::Array { .. } => true,
        Shape::Primitive { .. } => {
            ctx.schema_types.mapping().revives() || ctx.schema_types.binary_as_blob()
        }
        _ => false,
    });
    match cast_path {
        Some(path) if combined.conflict.is_some() => {
            format!("{expr} as unknown as NonNullable<{}>", path.as_str())
        }
        Some(path) if typed_apart => format!("{expr} as NonNullable<{}>", path.as_str()),
        _ => expr,
    }
}

fn shape_expr(
    shape: &Shape<'_>,
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> String {
    match shape {
        Shape::Null => "null".into(),
        Shape::Primitive {
            primitive,
            format,
            constraints,
        } => faker_expr(
            &SchemaNode::Primitive {
                primitive: *primitive,
                format: format.clone(),
                constraints: constraints.clone(),
                nullable: false,
                description: None,
            },
            naming,
            schemas,
            ctx,
        ),
        Shape::Enum(values) => {
            format!(
                "faker.helpers.arrayElement([{}])",
                enum_literal_list(values)
            )
        }
        Shape::Array {
            items,
            length,
            components,
        } => {
            if needs_empty_list(items, components, ctx.cycles) {
                return "[]".into();
            }
            faker_expr(
                &SchemaNode::Array {
                    items: Box::new(items_of(items)),
                    length: *length,
                    nullable: false,
                    description: None,
                },
                naming,
                schemas,
                ctx,
            )
        }
        Shape::Object(members) => object_expr(members, naming, schemas, ctx),
    }
}

fn object_expr(
    members: &[&SchemaNode],
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> String {
    let merged = merge_allof_for_faker(members, naming, schemas, ctx);
    match merged.as_slice() {
        [] => "{}".into(),
        [only] => only.clone(),
        several => format!("Object.assign({{}}, {})", several.join(", ")),
    }
}

fn merge_allof_for_faker(
    items: &[&SchemaNode],
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut ordered: Vec<&SchemaNode> = items.to_vec();
    ordered.sort_by_key(|item| matches!(item, SchemaNode::OneOf { .. } | SchemaNode::AnyOf { .. }));
    for item in ordered {
        if matches!(
            item,
            SchemaNode::Primitive {
                primitive: PrimitiveKind::Null,
                ..
            }
        ) {
            continue;
        }
        if matches!(item, SchemaNode::Unknown { .. }) {
            continue;
        }
        if let SchemaNode::Ref { name } = item {
            let resolved = resolve_ref_name(name, schemas);
            if ctx.root_schema == Some(resolved) {
                continue;
            }
        }
        let expr = faker_expr(item, naming, schemas, ctx);
        if expr == "undefined as never" || expr == "null" || expr == "{}" {
            continue;
        }
        out.push(expr);
    }
    out
}

fn mapped_faker(
    primitive: PrimitiveKind,
    format: Option<&str>,
    constraints: &Constraints,
    ctx: FakerCtx<'_>,
) -> Option<String> {
    if ctx.schema_types.mapping().mapped(primitive, format)? == Mapped::Date {
        return Some(any_date());
    }
    let bounds = &constraints.number;
    let span = 1_000_000.0_f64.max(bounds.multiple_of.unwrap_or(1.0) * 100.0);
    let least = match (bounds.minimum, bounds.exclusive_minimum) {
        (Some(min), _) => Some(min.ceil()),
        (None, Some(over)) => Some(over.floor() + 1.0),
        (None, None) => None,
    };
    let most = match (bounds.maximum, bounds.exclusive_maximum) {
        (Some(max), _) => Some(max.floor()),
        (None, Some(under)) => Some(under.ceil() - 1.0),
        (None, None) => None,
    };
    let min =
        least.unwrap_or_else(|| most.map_or(0.0, |max| if max < 0.0 { max - span } else { 0.0 }));
    let max = most.unwrap_or_else(|| min.max(0.0) + span);
    let Some(step) = bounds.multiple_of.and_then(whole_step) else {
        return Some(format!(
            "faker.number.bigInt({{ min: {min}n, max: {}n }})",
            max.max(min)
        ));
    };
    let first = (min / step).ceil() * step;
    let last = ((max / step).floor() * step).max(first);
    Some(format!(
        "faker.number.bigInt({{ min: {}n, max: {}n, multipleOf: {step}n }})",
        number_text(first),
        number_text(last)
    ))
}

fn primitive_faker(
    primitive: PrimitiveKind,
    format: Option<&str>,
    constraints: &Constraints,
    ctx: FakerCtx<'_>,
) -> String {
    match primitive {
        PrimitiveKind::String => string_faker(format, constraints, ctx.values, ctx.helpers),
        PrimitiveKind::Integer | PrimitiveKind::Number => {
            number_faker(primitive, format, &constraints.number)
        }
        PrimitiveKind::Boolean => "faker.datatype.boolean()".into(),
        PrimitiveKind::Null => "null".into(),
    }
}

const NUMBER_SPAN: f64 = 10_000.0;
const GRID_TOLERANCE: f64 = 1e-9;
const MAX_FRACTION_DIGITS: i32 = 12;

#[derive(Debug, Clone, Copy)]
struct Edge {
    value: f64,
    exclusive: bool,
}

fn lower_edge(inclusive: Option<f64>, exclusive: Option<f64>) -> Option<Edge> {
    match (inclusive, exclusive) {
        (Some(min), Some(over)) if over >= min => Some(Edge {
            value: over,
            exclusive: true,
        }),
        (Some(min), _) => Some(Edge {
            value: min,
            exclusive: false,
        }),
        (None, Some(over)) => Some(Edge {
            value: over,
            exclusive: true,
        }),
        (None, None) => None,
    }
}

fn upper_edge(inclusive: Option<f64>, exclusive: Option<f64>) -> Option<Edge> {
    match (inclusive, exclusive) {
        (Some(max), Some(under)) if under <= max => Some(Edge {
            value: under,
            exclusive: true,
        }),
        (Some(max), _) => Some(Edge {
            value: max,
            exclusive: false,
        }),
        (None, Some(under)) => Some(Edge {
            value: under,
            exclusive: true,
        }),
        (None, None) => None,
    }
}

pub(crate) fn tightest_bounds(bounds: &NumberBounds) -> NumberBounds {
    let split = |edge: Option<Edge>| match edge {
        Some(edge) if edge.exclusive => (None, Some(edge.value)),
        Some(edge) => (Some(edge.value), None),
        None => (None, None),
    };
    let (minimum, exclusive_minimum) = split(lower_edge(bounds.minimum, bounds.exclusive_minimum));
    let (maximum, exclusive_maximum) = split(upper_edge(bounds.maximum, bounds.exclusive_maximum));
    NumberBounds {
        minimum,
        maximum,
        exclusive_minimum,
        exclusive_maximum,
        multiple_of: bounds.multiple_of,
    }
}

fn step_of(whole: bool, bounds: &NumberBounds) -> Option<f64> {
    bounds
        .multiple_of
        .filter(|step| step.is_finite() && *step > 0.0)
        .and_then(|step| if whole { whole_step(step) } else { Some(step) })
}

pub(crate) fn has_number(primitive: PrimitiveKind, bounds: &NumberBounds) -> bool {
    let whole = primitive == PrimitiveKind::Integer;
    let (Some(lower), Some(upper)) = (
        lower_edge(bounds.minimum, bounds.exclusive_minimum),
        upper_edge(bounds.maximum, bounds.exclusive_maximum),
    ) else {
        return true;
    };
    match step_of(whole, bounds).or(whole.then_some(1.0)) {
        Some(step) => first_multiple(lower, step) <= last_multiple(upper, step),
        None if lower.exclusive || upper.exclusive => lower.value < upper.value,
        None => lower.value <= upper.value,
    }
}

fn first_multiple(edge: Edge, step: f64) -> f64 {
    let quotient = edge.value / step;
    if edge.exclusive {
        (quotient + GRID_TOLERANCE).floor() + 1.0
    } else {
        (quotient - GRID_TOLERANCE).ceil()
    }
}

fn last_multiple(edge: Edge, step: f64) -> f64 {
    let quotient = edge.value / step;
    if edge.exclusive {
        (quotient - GRID_TOLERANCE).ceil() - 1.0
    } else {
        (quotient + GRID_TOLERANCE).floor()
    }
}

fn whole_step(multiple_of: f64) -> Option<f64> {
    if multiple_of.fract() == 0.0 {
        return Some(multiple_of);
    }
    (1..=1000).map(f64::from).find(|candidate| {
        let ratio = candidate / multiple_of;
        (ratio - ratio.round()).abs() < GRID_TOLERANCE
    })
}

fn number_text(value: f64) -> String {
    if value == 0.0 {
        "0".into()
    } else {
        value.to_string()
    }
}

fn decimal_places(step: f64) -> usize {
    let text = step.to_string();
    text.split_once('.')
        .map_or(0, |(_, fraction)| fraction.len())
}

fn number_faker(primitive: PrimitiveKind, format: Option<&str>, bounds: &NumberBounds) -> String {
    let whole = primitive == PrimitiveKind::Integer;
    let (default_max, default_max_text) = match (whole, format) {
        (true, Some("int64")) => (1_000_000.0, "1_000_000"),
        _ => (NUMBER_SPAN, "10_000"),
    };
    let fraction_digits: i32 = match format {
        Some("double") | Some("decimal") => 4,
        _ => 2,
    };
    let user_step = step_of(whole, bounds);
    let lower = lower_edge(bounds.minimum, bounds.exclusive_minimum);
    let upper = upper_edge(bounds.maximum, bounds.exclusive_maximum);

    if lower.is_none() && upper.is_none() && user_step.is_none() {
        return if whole {
            format!("faker.number.int({{ min: 0, max: {default_max_text} }})")
        } else {
            format!(
                "faker.number.float({{ min: 0, max: {default_max_text}, fractionDigits: {fraction_digits} }})"
            )
        };
    }

    let span = NUMBER_SPAN.max(user_step.unwrap_or(1.0) * 100.0);
    let inclusive = |value: f64| Edge {
        value,
        exclusive: false,
    };
    let (lower, upper) = match (lower, upper) {
        (None, None) => (inclusive(0.0), inclusive(default_max)),
        (Some(lo), None) if lo.value > default_max => (lo, inclusive(lo.value + span)),
        (Some(lo), None) => (lo, inclusive(default_max)),
        (None, Some(hi)) if hi.value <= 0.0 => (inclusive(hi.value - span), hi),
        (None, Some(hi)) => (inclusive(0.0), hi),
        (Some(lo), Some(hi)) => (lo, hi),
    };

    let grid = |step: f64| {
        let first = first_multiple(lower, step);
        (first, last_multiple(upper, step).max(first))
    };

    match user_step {
        Some(step) if whole || step.fract() == 0.0 => {
            let (first, last) = grid(step);
            let multiple = if step > 1.0 {
                format!(", multipleOf: {}", number_text(step))
            } else {
                String::new()
            };
            format!(
                "faker.number.int({{ min: {}, max: {}{multiple} }})",
                number_text(first * step),
                number_text(last * step)
            )
        }
        Some(step) => {
            let (first, last) = grid(step);
            format!(
                "Number((faker.number.int({{ min: {}, max: {} }}) * {}).toFixed({}))",
                number_text(first),
                number_text(last),
                number_text(step),
                decimal_places(step)
            )
        }
        None if whole => {
            let (first, last) = grid(1.0);
            format!(
                "faker.number.int({{ min: {}, max: {} }})",
                number_text(first),
                number_text(last)
            )
        }
        None => {
            let mut digits = fraction_digits;
            loop {
                let scale = 10f64.powi(digits);
                let first = first_multiple(lower, 1.0 / scale);
                let last = last_multiple(upper, 1.0 / scale);
                if first <= last || digits >= MAX_FRACTION_DIGITS {
                    return format!(
                        "faker.number.float({{ min: {}, max: {}, fractionDigits: {digits} }})",
                        number_text(first / scale),
                        number_text(last.max(first) / scale)
                    );
                }
                digits += 1;
            }
        }
    }
}

const REFERENCE_DATE: &str = "2025-01-01T00:00:00.000Z";
fn any_date() -> String {
    format!("faker.date.anytime({{ refDate: '{REFERENCE_DATE}' }})")
}

fn pattern_literal(source: &str, flags: &str) -> String {
    if flags.contains('u') {
        format!("{}{flags}", regex_literal(&unicode_escapes(source)))
    } else {
        format!("{}{flags}", regex_literal(source))
    }
}

pub(crate) fn to_faker_pattern(pattern: &str) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut result = String::new();
    let mut in_class = false;
    let mut class_start = 0usize;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        let next = chars.get(index + 1).copied();
        if ch == '\\'
            && let Some(next) = next
        {
            index += 2;
            if in_class && next == '-' {
                if !result[class_start..].starts_with('-') {
                    result.insert(class_start, '-');
                }
                continue;
            }
            let members = match next {
                'd' => Some("0-9"),
                'w' => Some("A-Za-z0-9_"),
                _ => None,
            };
            if let Some(members) = members {
                if in_class {
                    result.push_str(members);
                } else {
                    result.push('[');
                    result.push_str(members);
                    result.push(']');
                }
            } else if next != '_' && CLASS_PUNCTUATION.contains(next) {
                if in_class || next == '-' {
                    result.push(next);
                } else {
                    result.push('[');
                    result.push(next);
                    result.push(']');
                }
            } else {
                result.push('\\');
                result.push(next);
            }
            continue;
        }
        if ch == '[' && !in_class {
            in_class = true;
            result.push('[');
            if next == Some('^') {
                result.push('^');
                index += 1;
            }
            class_start = result.len();
            index += 1;
            continue;
        }
        if ch == ']' {
            in_class = false;
        }
        if ch == '/' && !in_class {
            result.push_str("[/]");
        } else {
            result.push(ch);
        }
        index += 1;
    }
    open_ended_repeats(&result)
}

fn open_ended_repeats(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut rest = pattern;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        let open = tail
            .find(",}")
            .filter(|end| *end > 0 && tail[..*end].chars().all(|digit| digit.is_ascii_digit()));
        match open {
            Some(end) => {
                let min: u64 = tail[..end].parse().unwrap_or(0);
                out.push_str(&format!("{{{min},{}}}", min + 10));
                rest = &tail[end + 2..];
            }
            None => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

fn pattern_faker(
    pattern: &str,
    constraints: &Constraints,
    generator: RegexGenerator,
    helpers: &Helpers,
) -> String {
    let random = || alphanumeric_with_bounds(constraints.length.min, constraints.length.max);
    let Ok(Translated { source, flags }) = translate(pattern) else {
        return random();
    };
    match generator {
        RegexGenerator::Faker => {
            if faker_gap(&source).is_some() {
                if let Some(expanded) = expand(&source) {
                    return expanded;
                }
                if faker_throws(&source) {
                    return random();
                }
            }
            format!(
                "faker.helpers.fromRegExp({})",
                pattern_literal(&to_faker_pattern(&source), &flags)
            )
        }
        RegexGenerator::Randexp => format!(
            "{}({})",
            helpers.name(Helper::FromPattern),
            pattern_literal(&source, &flags)
        ),
    }
}

fn string_faker(
    format: Option<&str>,
    constraints: &Constraints,
    values: ValueOptions,
    helpers: &Helpers,
) -> String {
    if let Some(pattern) = &constraints.pattern {
        return pattern_faker(pattern, constraints, values.regex_generator, helpers);
    }
    let date = |faker_slice: &str, library_format: &str| match values.date_parser.library() {
        Some(library) => {
            helpers.use_date_library();
            format!("{library}.utc({}).format('{library_format}')", any_date())
        }
        None => format!("{}.toISOString(){faker_slice}", any_date()),
    };
    match format {
        Some("uuid") | Some("uuidv4") => "faker.string.uuid()".into(),
        Some("date-time") => date("", "YYYY-MM-DDTHH:mm:ssZ"),
        Some("date-time-utc") => format!("{}.toISOString()", any_date()),
        Some("date") => date(".slice(0, 10)", "YYYY-MM-DD"),
        Some("time") => date(".slice(11, 19)", "HH:mm:ss"),
        Some("uri") | Some("url") | Some("uri-reference") => "faker.internet.url()".into(),
        Some("email") => "faker.internet.email()".into(),
        Some("hostname") => "faker.internet.domainName()".into(),
        Some("ipv4") => "faker.internet.ipv4()".into(),
        Some("ipv6") => "faker.internet.ipv6()".into(),
        Some("password") => "faker.internet.password()".into(),
        Some("jwt") => format!("faker.internet.jwt({{ refDate: '{REFERENCE_DATE}' }})"),
        Some("ulid") => format!("faker.string.ulid({{ refDate: '{REFERENCE_DATE}' }})"),
        Some("iban") => "faker.finance.iban()".into(),
        Some("duration") => "'P1D'".into(),
        Some("base64") => "btoa(faker.string.alpha())".into(),
        Some("base64url") => "faker.string.alphanumeric(8)".into(),
        Some("int32") => "faker.number.int({ max: 2_147_483_647 }).toString()".into(),
        Some("int64") | Some("uint64") => "faker.number.bigInt().toString()".into(),
        Some("decimal") | Some("float") | Some("double") => format!(
            "{}.toString()",
            number_faker(PrimitiveKind::Number, None, &constraints.number)
        ),
        Some("byte") | Some("binary") => "faker.string.alphanumeric(24)".into(),
        _ => alphanumeric_with_bounds(constraints.length.min, constraints.length.max),
    }
}

fn alphanumeric_with_bounds(min_length: Option<u32>, max_length: Option<u32>) -> String {
    let min = min_length.unwrap_or(match max_length {
        Some(max) => max.min(1),
        None => 8,
    });
    let max = max_length
        .unwrap_or(16.max(min))
        .max(min)
        .min(min.saturating_add(100));
    format!("faker.string.alphanumeric({{ length: {{ min: {min}, max: {max} }} }})")
}

pub fn enum_literal_list(values: &[EnumValue]) -> String {
    values
        .iter()
        .map(|value| match value {
            EnumValue::String(text) => quote(text),
            EnumValue::Number(number) => number.to_string(),
            EnumValue::Bool(flag) => flag.to_string(),
            EnumValue::Null => "null".into(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn faker_expr_for_property(
    prop: &str,
    schema: &SchemaNode,
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> String {
    let SchemaNode::Primitive {
        primitive,
        format,
        constraints,
        ..
    } = schema
    else {
        return faker_expr(schema, naming, schemas, ctx);
    };
    if ctx.schema_types.binary_as_blob() && format.as_deref() == Some("binary") {
        return faker_expr(schema, naming, schemas, ctx);
    }
    if let Some(expr) = mapped_faker(*primitive, format.as_deref(), constraints, ctx) {
        return expr;
    }
    let schema_decides = format.is_some() || constraints.pattern.is_some();
    let inferred = match primitive {
        _ if schema_decides => None,
        PrimitiveKind::String => names::string_expr(prop).map(|expr| fit_length(expr, constraints)),
        PrimitiveKind::Number | PrimitiveKind::Integer
            if constraints.number == Default::default() =>
        {
            names::number_expr(prop).map(str::to_string)
        }
        _ => None,
    };
    inferred.unwrap_or_else(|| primitive_faker(*primitive, format.as_deref(), constraints, ctx))
}

fn fit_length(expr: &str, constraints: &Constraints) -> String {
    let mut fitted = expr.to_string();
    if let Some(max) = constraints.length.max {
        fitted.push_str(&format!(".slice(0, {max})"));
    }
    if let Some(min) = constraints.length.min.filter(|min| *min > 0) {
        fitted.push_str(&format!(".padEnd({min}, 'x')"));
    }
    fitted
}

#[cfg(test)]
mod tests {
    use super::{ValueOptions, any_date, number_faker, string_faker, to_faker_pattern};
    use crate::helpers::{Helper, Helpers};
    use crate::names::{number_expr, string_expr};
    use crate::{DateParser, RegexGenerator, TypeMode};
    use specmint::adapter::{Constraints, LengthBounds, NumberBounds, PrimitiveKind};

    const DEFAULTS: ValueOptions = ValueOptions {
        type_mode: TypeMode::Inferred,
        date_parser: DateParser::Faker,
        regex_generator: RegexGenerator::Faker,
    };

    fn string_faker_from_format(format: Option<&str>, constraints: &Constraints) -> String {
        string_faker(format, constraints, DEFAULTS, &Helpers::default())
    }

    #[test]
    fn date_parsers_format_dates_with_their_library() {
        for (parser, library) in [(DateParser::Dayjs, "dayjs"), (DateParser::Moment, "moment")] {
            let values = ValueOptions {
                date_parser: parser,
                ..DEFAULTS
            };
            let helpers = Helpers::default();
            let date = any_date();
            let format =
                |format| string_faker(Some(format), &Constraints::default(), values, &helpers);
            assert_eq!(
                format("date"),
                format!("{library}.utc({date}).format('YYYY-MM-DD')")
            );
            assert_eq!(
                format("date-time"),
                format!("{library}.utc({date}).format('YYYY-MM-DDTHH:mm:ssZ')")
            );
            assert_eq!(
                format("time"),
                format!("{library}.utc({date}).format('HH:mm:ss')")
            );
            assert!(helpers.uses_date_library());
        }
        let helpers = Helpers::default();
        assert_eq!(
            string_faker(Some("date"), &Constraints::default(), DEFAULTS, &helpers),
            format!("{}.toISOString().slice(0, 10)", any_date())
        );
        assert!(!helpers.uses_date_library());
    }

    #[test]
    fn randexp_generates_the_pattern_as_written() {
        let constraints = Constraints {
            pattern: Some(r"^[a-z]+(-[a-z]+)?$".into()),
            ..Constraints::default()
        };
        let values = ValueOptions {
            regex_generator: RegexGenerator::Randexp,
            ..DEFAULTS
        };
        let helpers = Helpers::default();
        assert_eq!(
            string_faker(None, &constraints, values, &helpers),
            r"fromPattern(/^[a-z]+(-[a-z]+)?$/)"
        );
        assert!(helpers.uses(Helper::FromPattern));
    }

    fn format_only(format: &str) -> String {
        string_faker_from_format(Some(format), &Constraints::default())
    }

    #[test]
    fn formats_use_dedicated_faker_apis() {
        assert_eq!(format_only("uuid"), "faker.string.uuid()");
        assert_eq!(format_only("email"), "faker.internet.email()");
        assert_eq!(
            format_only("jwt"),
            "faker.internet.jwt({ refDate: '2025-01-01T00:00:00.000Z' })"
        );
        assert_eq!(
            format_only("ulid"),
            "faker.string.ulid({ refDate: '2025-01-01T00:00:00.000Z' })"
        );
        assert_eq!(format_only("iban"), "faker.finance.iban()");
        assert_eq!(format_only("duration"), "'P1D'");
        assert_eq!(
            format_only("int32"),
            "faker.number.int({ max: 2_147_483_647 }).toString()"
        );
        assert_eq!(format_only("int64"), "faker.number.bigInt().toString()");
        assert_eq!(
            format_only("date-time"),
            format!("{}.toISOString()", any_date())
        );
        let plain = string_faker_from_format(None, &Constraints::default());
        assert!(plain.contains("alphanumeric"));
        let bounded = Constraints {
            length: LengthBounds {
                min: Some(1),
                max: Some(5),
            },
            ..Constraints::default()
        };
        assert_eq!(
            string_faker_from_format(None, &bounded),
            "faker.string.alphanumeric({ length: { min: 1, max: 5 } })"
        );
    }

    #[test]
    fn patterns_become_escaped_regex_literals() {
        let constraints = Constraints {
            pattern: Some(r"^\d{3}/[a-z]+$".into()),
            ..Constraints::default()
        };
        assert_eq!(
            string_faker_from_format(None, &constraints),
            r"faker.helpers.fromRegExp(/^[0-9]{3}[/][a-z]+$/)"
        );
        assert_eq!(to_faker_pattern(r"\w{2,}"), "[A-Za-z0-9_]{2,12}");
    }

    #[test]
    fn multiple_of_and_exclusive_bounds_hold_together() {
        let bounds = NumberBounds {
            minimum: Some(1.0),
            exclusive_minimum: Some(10.0),
            maximum: Some(100.0),
            multiple_of: Some(5.0),
            ..NumberBounds::default()
        };
        assert_eq!(
            number_faker(PrimitiveKind::Integer, None, &bounds),
            "faker.number.int({ min: 15, max: 100, multipleOf: 5 })"
        );
        let fractional = NumberBounds {
            minimum: Some(0.0),
            maximum: Some(1.0),
            multiple_of: Some(0.25),
            ..NumberBounds::default()
        };
        assert_eq!(
            number_faker(PrimitiveKind::Number, None, &fractional),
            "Number((faker.number.int({ min: 0, max: 4 }) * 0.25).toFixed(2))"
        );
        let open = NumberBounds {
            exclusive_minimum: Some(0.0),
            ..NumberBounds::default()
        };
        assert_eq!(
            number_faker(PrimitiveKind::Number, None, &open),
            "faker.number.float({ min: 0.01, max: 10000, fractionDigits: 2 })"
        );
    }

    #[test]
    fn property_names_infer_realistic_values() {
        assert_eq!(string_expr("parent_uuid"), Some("faker.string.uuid()"));
        assert_eq!(string_expr("firstName"), Some("faker.person.firstName()"));
        assert_eq!(string_expr("postal_code"), Some("faker.location.zipCode()"));
        assert_eq!(
            string_expr("address"),
            Some("faker.location.streetAddress()")
        );
        assert_eq!(
            string_expr("billing_address"),
            Some("faker.location.streetAddress()")
        );
        assert_eq!(string_expr("wallet_address"), None);
        assert_eq!(string_expr("mac_address"), Some("faker.internet.mac()"));
        assert_eq!(string_expr("ip_address"), Some("faker.internet.ipv4()"));
        assert_eq!(string_expr("email_address"), Some("faker.internet.email()"));
        assert_eq!(string_expr("host"), None);
        assert_eq!(string_expr("country"), Some("faker.location.country()"));
        assert_eq!(
            string_expr("latitude"),
            Some("faker.location.latitude().toString()")
        );
        assert_eq!(number_expr("lat"), Some("faker.location.latitude()"));
        assert_eq!(number_expr("city"), None);
    }
}
