use crate::FactoryNames;
use heck::ToSnakeCase;
use specmint::adapter::{
    Constraints, EnumValue, NumberBounds, PrimitiveKind, SchemaMap, SchemaNode,
};
use specmint::cycles::{CycleKind, Cycles, resolve_ref_name, schema_is_array};
use specmint::naming::Naming;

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
        let key = quoted_key(name);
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

pub fn quoted_key(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 2);
    out.push('\'');
    for c in name.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

#[derive(Debug, Clone, Copy)]
pub struct FakerCtx<'a> {
    pub root_schema: Option<&'a str>,
    pub cycles: &'a Cycles<'a>,
    pub factory_names: &'a FactoryNames,
    pub type_path: Option<&'a TypePath>,
}

impl<'a> FakerCtx<'a> {
    pub fn for_schema(
        root_schema: Option<&'a str>,
        cycles: &'a Cycles<'a>,
        factory_names: &'a FactoryNames,
    ) -> Self {
        Self {
            root_schema,
            cycles,
            factory_names,
            type_path: None,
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
            primitive,
            format,
            constraints,
            ..
        } => primitive_faker(*primitive, format.as_deref(), constraints),
        SchemaNode::Enum { values, .. } => {
            let literals = enum_literal_list(values);
            match ctx.type_path {
                _ if literals.is_empty() => "undefined as never".into(),
                Some(path) => {
                    let type_name = path.as_str();
                    format!("faker.helpers.arrayElement([{literals}] as Array<{type_name}>)")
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
            format!("arrayOf(() => ({inner}))")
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
        SchemaNode::AllOf { items, .. } => {
            let merged = merge_allof_for_faker(items, naming, schemas, ctx);
            if merged.is_empty() {
                "{}".into()
            } else if merged.len() == 1 {
                merged.into_iter().next().unwrap()
            } else {
                format!("Object.assign({{}}, {})", merged.join(", "))
            }
        }
        SchemaNode::OneOf {
            items,
            discriminator,
            ..
        } => faker_union_expr(items, discriminator.as_ref(), naming, schemas, ctx),
        SchemaNode::AnyOf { items, .. } => faker_union_expr(items, None, naming, schemas, ctx),
        SchemaNode::Unknown { .. } => "undefined as never".into(),
    }
}

fn object_property_entry(
    prop: &str,
    prop_schema: &SchemaNode,
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> String {
    let key = faker_property_key(prop);
    let prop_path = ctx.type_path.map(|p| p.property(prop));
    let ctx = ctx.with_type(prop_path.as_ref());
    let kind = match ctx.root_schema {
        Some(root) => ctx.cycles.property_kind(root, prop_schema),
        None => CycleKind::None,
    };

    match kind {
        CycleKind::SelfRef => {
            let expr: String = if schema_is_array(prop_schema)
                || matches!(
                    prop_schema,
                    SchemaNode::Ref { name }
                        if matches!(schemas.get(name.as_str()), Some(SchemaNode::Array { .. }))
                ) {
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

fn faker_property_key(name: &str) -> String {
    let mut chars = name.chars();
    let ok = match chars.next() {
        Some(c) if c == '_' || c == '$' || c.is_ascii_alphabetic() => {
            chars.all(|c| c == '_' || c == '$' || c.is_ascii_alphanumeric())
        }
        _ => false,
    };
    if ok {
        name.to_string()
    } else {
        format!("'{name}'")
    }
}

fn faker_union_expr(
    items: &[SchemaNode],
    discriminator: Option<&specmint::adapter::Discriminator>,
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
    if items.is_empty() {
        return "undefined as never".into();
    }
    if items.len() == 1 {
        return faker_expr(items[0], naming, schemas, ctx);
    }
    if items.iter().all(|i| matches!(i, SchemaNode::Ref { .. })) {
        let ref_names: Vec<&str> = items
            .iter()
            .filter_map(|i| match i {
                SchemaNode::Ref { name } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        let factories: Vec<String> = if let Some(disc) = discriminator {
            let mut out = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for (value, schema_name) in &disc.mapping {
                if !ref_names.contains(&schema_name.as_str()) {
                    continue;
                }
                if ctx.root_schema == Some(resolve_ref_name(schema_name, schemas)) {
                    continue;
                }
                seen.insert(schema_name.as_str());
                let call = ref_factory_call(schema_name, naming, schemas, ctx.factory_names);
                let ty = naming.schema_type_name(schema_name);
                let lit = value.replace('\\', "\\\\").replace('\'', "\\'");
                out.push(format!(
                    "() => ({call} as {ty} & {{ {}: '{lit}' }})",
                    disc.property_name
                ));
            }
            for name in &ref_names {
                if seen.contains(name) {
                    continue;
                }
                if ctx.root_schema == Some(resolve_ref_name(name, schemas)) {
                    continue;
                }
                out.push(format!(
                    "() => ({})",
                    ref_factory_call(name, naming, schemas, ctx.factory_names)
                ));
            }
            out
        } else {
            ref_names
                .iter()
                .filter(|name| ctx.root_schema != Some(resolve_ref_name(name, schemas)))
                .map(|name| {
                    format!(
                        "() => ({})",
                        ref_factory_call(name, naming, schemas, ctx.factory_names)
                    )
                })
                .collect()
        };
        if factories.is_empty() {
            return "undefined as never".into();
        }
        return format!("faker.helpers.arrayElement([{}])()", factories.join(", "));
    }
    let union_path = ctx.type_path.map(TypePath::in_union);
    let ctx = ctx.with_type(union_path.as_ref());
    let branches: Vec<String> = items
        .iter()
        .map(|i| format!("() => ({})", faker_expr(i, naming, schemas, ctx)))
        .collect();
    format!("faker.helpers.arrayElement([{}])()", branches.join(", "))
}

fn ref_factory_call(
    schema_name: &str,
    naming: &Naming,
    schemas: &SchemaMap,
    factory_names: &FactoryNames,
) -> String {
    let ty = naming.schema_type_name(schema_name);
    let factory = factory_names.name(&ty);
    match schemas.get(schema_name) {
        Some(SchemaNode::Enum { .. }) => format!("{factory}()"),
        Some(SchemaNode::Ref { name }) => ref_factory_call(name, naming, schemas, factory_names),
        _ => format!("{factory}()"),
    }
}

fn merge_allof_for_faker(
    items: &[SchemaNode],
    naming: &Naming,
    schemas: &SchemaMap,
    ctx: FakerCtx<'_>,
) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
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

fn primitive_faker(
    primitive: PrimitiveKind,
    format: Option<&str>,
    constraints: &Constraints,
) -> String {
    match primitive {
        PrimitiveKind::String => {
            string_faker_from_format(format, constraints.length.min, constraints.length.max)
        }
        PrimitiveKind::Integer | PrimitiveKind::Number => {
            number_faker(primitive, format, &constraints.number)
        }
        PrimitiveKind::Boolean => "faker.datatype.boolean()".into(),
        PrimitiveKind::Null => "null".into(),
    }
}

const NUMBER_SPAN: f64 = 10_000.0;

fn number_faker(primitive: PrimitiveKind, format: Option<&str>, bounds: &NumberBounds) -> String {
    let whole = primitive == PrimitiveKind::Integer;
    let (default_max, default_max_text) = match (whole, format) {
        (true, Some("int64")) => (1_000_000.0, "1_000_000"),
        _ => (NUMBER_SPAN, "10_000"),
    };
    let fraction_digits = match format {
        Some("double") | Some("decimal") => 4,
        _ => 2,
    };
    let lower = match (bounds.minimum, bounds.exclusive_minimum) {
        (Some(min), _) if whole => Some(min.ceil()),
        (Some(min), _) => Some(min),
        (None, Some(min)) if whole => Some(min.floor() + 1.0),
        (None, Some(min)) => Some(min),
        (None, None) => None,
    };
    let upper = match (bounds.maximum, bounds.exclusive_maximum) {
        (Some(max), _) if whole => Some(max.floor()),
        (Some(max), _) => Some(max),
        (None, Some(max)) if whole => Some(max.ceil() - 1.0),
        (None, Some(max)) => Some(max),
        (None, None) => None,
    };
    let (min, max) = match (lower, upper) {
        (None, None) => {
            return if whole {
                format!("faker.number.int({{ min: 0, max: {default_max_text} }})")
            } else {
                format!(
                    "faker.number.float({{ min: 0, max: {default_max_text}, fractionDigits: {fraction_digits} }})"
                )
            };
        }
        (Some(min), None) if min > default_max => (min, min + NUMBER_SPAN),
        (Some(min), None) => (min, default_max),
        (None, Some(max)) if max < 0.0 => (max - NUMBER_SPAN, max),
        (None, Some(max)) => (0.0, max),
        (Some(min), Some(max)) => (min, max),
    };
    if whole {
        format!("faker.number.int({{ min: {min}, max: {max} }})")
    } else {
        format!(
            "faker.number.float({{ min: {min}, max: {max}, fractionDigits: {fraction_digits} }})"
        )
    }
}

fn string_faker_from_format(
    format: Option<&str>,
    min_length: Option<u32>,
    max_length: Option<u32>,
) -> String {
    match format {
        Some("uuid") | Some("uuidv4") => "faker.string.uuid()".into(),
        Some("date-time") | Some("date-time-utc") => "faker.date.anytime().toISOString()".into(),
        Some("date") => "faker.date.anytime().toISOString().slice(0, 10)".into(),
        Some("time") => "faker.date.anytime().toISOString().slice(11, 19)".into(),
        Some("uri") | Some("url") | Some("uri-reference") => "faker.internet.url()".into(),
        Some("email") => "faker.internet.email()".into(),
        Some("hostname") => "faker.internet.domainName()".into(),
        Some("ipv4") => "faker.internet.ipv4()".into(),
        Some("ipv6") => "faker.internet.ipv6()".into(),
        Some("password") => "faker.internet.password()".into(),
        Some("decimal") | Some("float") | Some("double") => {
            "faker.number.float({ min: 0, max: 10_000, fractionDigits: 2 }).toString()".into()
        }
        Some("byte") | Some("binary") => "faker.string.alphanumeric(24)".into(),
        _ => alphanumeric_with_bounds(min_length, max_length),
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
            EnumValue::String(text) => format!("'{text}'"),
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
    let unconstrained = format.is_none()
        && constraints.pattern.is_none()
        && constraints.length == Default::default()
        && constraints.number == Default::default();
    let inferred = match primitive {
        _ if !unconstrained => None,
        PrimitiveKind::String => infer_string_faker_from_prop(prop),
        PrimitiveKind::Number | PrimitiveKind::Integer => infer_number_faker_from_prop(prop),
        _ => None,
    };
    inferred
        .map(str::to_string)
        .unwrap_or_else(|| primitive_faker(*primitive, format.as_deref(), constraints))
}

pub fn snake_name(prop: &str) -> String {
    prop.to_snake_case()
}

fn infer_string_faker_from_prop(prop: &str) -> Option<&'static str> {
    let p = snake_name(prop);
    let p = p.as_str();
    let is = |names: &[&str]| names.contains(&p);
    let ends = |suffixes: &[&str]| {
        suffixes
            .iter()
            .any(|s| p.strip_suffix(s).is_some_and(|rest| rest.ends_with('_')))
    };

    let expr = if is(&["email", "email_address"]) || ends(&["email", "email_address"]) {
        "faker.internet.email()"
    } else if is(&["uuid"]) || ends(&["uuid"]) {
        "faker.string.uuid()"
    } else if is(&["url", "uri", "href", "website", "homepage"]) || ends(&["url", "uri", "href"]) {
        "faker.internet.url()"
    } else if is(&[
        "phone",
        "telephone",
        "mobile",
        "fax",
        "phone_number",
        "mobile_number",
    ]) || ends(&["phone", "telephone", "phone_number"])
    {
        "faker.phone.number()"
    } else if is(&["first_name", "given_name"]) || ends(&["first_name"]) {
        "faker.person.firstName()"
    } else if is(&["last_name", "family_name", "surname"]) || ends(&["last_name"]) {
        "faker.person.lastName()"
    } else if is(&["full_name"]) || ends(&["full_name"]) {
        "faker.person.fullName()"
    } else if is(&["username", "user_name"]) {
        "faker.internet.username()"
    } else if is(&["job_title"]) || ends(&["job_title"]) {
        "faker.person.jobTitle()"
    } else if is(&[
        "company",
        "company_name",
        "organization_name",
        "organisation_name",
    ]) {
        "faker.company.name()"
    } else if is(&["postal_code", "zip", "zip_code", "postcode"]) || ends(&["postal_code"]) {
        "faker.location.zipCode()"
    } else if is(&["city"]) || ends(&["city"]) {
        "faker.location.city()"
    } else if is(&["country", "country_code"]) || ends(&["country", "country_code"]) {
        "faker.location.countryCode()"
    } else if is(&["latitude", "lat"]) {
        "faker.location.latitude().toString()"
    } else if is(&["longitude", "lng", "lon"]) {
        "faker.location.longitude().toString()"
    } else if is(&["ip", "ipv4", "ip_address"]) {
        "faker.internet.ipv4()"
    } else if is(&["ipv6"]) {
        "faker.internet.ipv6()"
    } else if is(&["hostname", "host", "domain"]) {
        "faker.internet.domainName()"
    } else if is(&["address", "street", "street_address"]) || ends(&["address"]) {
        "faker.location.streetAddress()"
    } else if is(&[
        "description",
        "notes",
        "message",
        "comment",
        "summary",
        "detail",
    ]) || ends(&["description", "notes", "message"])
    {
        "faker.lorem.sentence()"
    } else if is(&["slug"]) || ends(&["slug"]) {
        "faker.lorem.slug()"
    } else if is(&["password"]) || ends(&["password"]) {
        "faker.internet.password()"
    } else if is(&["color", "colour"]) || ends(&["color", "colour"]) {
        "faker.color.rgb()"
    } else {
        return None;
    };
    Some(expr)
}

fn infer_number_faker_from_prop(prop: &str) -> Option<&'static str> {
    match snake_name(prop).as_str() {
        "latitude" | "lat" => Some("faker.location.latitude()"),
        "longitude" | "lng" | "lon" => Some("faker.location.longitude()"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{infer_string_faker_from_prop, string_faker_from_format};

    #[test]
    fn formats_use_dedicated_faker_apis() {
        assert_eq!(
            string_faker_from_format(Some("uuid"), None, None),
            "faker.string.uuid()"
        );
        assert_eq!(
            string_faker_from_format(Some("email"), None, None),
            "faker.internet.email()"
        );
        assert_eq!(
            string_faker_from_format(Some("date"), None, None),
            "faker.date.anytime().toISOString().slice(0, 10)"
        );
        assert_eq!(
            string_faker_from_format(Some("date-time"), None, None),
            "faker.date.anytime().toISOString()"
        );
        assert!(string_faker_from_format(None, None, None).contains("alphanumeric"));
        assert_eq!(
            string_faker_from_format(None, Some(1), Some(5)),
            "faker.string.alphanumeric({ length: { min: 1, max: 5 } })"
        );
    }

    #[test]
    fn property_names_infer_realistic_values() {
        assert_eq!(
            infer_string_faker_from_prop("uuid"),
            Some("faker.string.uuid()")
        );
        assert_eq!(
            infer_string_faker_from_prop("parent_uuid"),
            Some("faker.string.uuid()")
        );
        assert_eq!(
            infer_string_faker_from_prop("email"),
            Some("faker.internet.email()")
        );
        assert_eq!(
            infer_string_faker_from_prop("telephone"),
            Some("faker.phone.number()")
        );
        assert_eq!(
            infer_string_faker_from_prop("postal_code"),
            Some("faker.location.zipCode()")
        );
        assert_eq!(
            infer_string_faker_from_prop("city"),
            Some("faker.location.city()")
        );
        assert_eq!(
            infer_string_faker_from_prop("address"),
            Some("faker.location.streetAddress()")
        );
        assert_eq!(
            infer_string_faker_from_prop("organisation_name"),
            Some("faker.company.name()")
        );
        assert_eq!(
            infer_string_faker_from_prop("latitude"),
            Some("faker.location.latitude().toString()")
        );
        assert_eq!(
            infer_string_faker_from_prop("contact_job_title"),
            Some("faker.person.jobTitle()")
        );
        assert_eq!(
            infer_string_faker_from_prop("notes"),
            Some("faker.lorem.sentence()")
        );
    }
}
