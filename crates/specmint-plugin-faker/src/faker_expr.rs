use crate::FactoryNames;
use crate::names;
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
    let bare = match chars.next() {
        Some(c) if c == '_' || c == '$' || c.is_ascii_alphabetic() => {
            chars.all(|c| c == '_' || c == '$' || c.is_ascii_alphanumeric())
        }
        _ => false,
    };
    if bare {
        name.to_string()
    } else {
        quoted_key(name)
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
        PrimitiveKind::String => string_faker_from_format(format, constraints),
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
    let user_step = bounds
        .multiple_of
        .filter(|step| step.is_finite() && *step > 0.0)
        .and_then(|step| if whole { whole_step(step) } else { Some(step) });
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

const CLASS_PUNCTUATION: &str = "-!@#$&()`.+,\"/";

fn to_faker_pattern(pattern: &str) -> String {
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
            } else if CLASS_PUNCTUATION.contains(next) {
                if in_class {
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

fn regex_literal(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 2);
    out.push('/');
    let mut in_class = false;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push('\\');
                if let Some(next) = chars.next() {
                    match next {
                        '\n' => out.push('n'),
                        '\r' => out.push('r'),
                        '\u{2028}' => out.push_str("u2028"),
                        '\u{2029}' => out.push_str("u2029"),
                        other => out.push(other),
                    }
                }
            }
            '[' if !in_class => {
                in_class = true;
                out.push(c);
            }
            ']' => {
                in_class = false;
                out.push(c);
            }
            '/' if !in_class => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            other => out.push(other),
        }
    }
    out.push('/');
    out
}

fn string_faker_from_format(format: Option<&str>, constraints: &Constraints) -> String {
    if let Some(pattern) = &constraints.pattern {
        return format!(
            "faker.helpers.fromRegExp({})",
            regex_literal(&to_faker_pattern(pattern))
        );
    }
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
        Some("jwt") => "faker.internet.jwt()".into(),
        Some("ulid") => "faker.string.ulid()".into(),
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
    inferred.unwrap_or_else(|| primitive_faker(*primitive, format.as_deref(), constraints))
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
    use super::{number_faker, regex_literal, string_faker_from_format, to_faker_pattern};
    use crate::names::{number_expr, string_expr};
    use specmint::adapter::{Constraints, LengthBounds, NumberBounds, PrimitiveKind};

    fn format_only(format: &str) -> String {
        string_faker_from_format(Some(format), &Constraints::default())
    }

    #[test]
    fn formats_use_dedicated_faker_apis() {
        assert_eq!(format_only("uuid"), "faker.string.uuid()");
        assert_eq!(format_only("email"), "faker.internet.email()");
        assert_eq!(format_only("jwt"), "faker.internet.jwt()");
        assert_eq!(format_only("ulid"), "faker.string.ulid()");
        assert_eq!(format_only("iban"), "faker.finance.iban()");
        assert_eq!(format_only("duration"), "'P1D'");
        assert_eq!(
            format_only("int32"),
            "faker.number.int({ max: 2_147_483_647 }).toString()"
        );
        assert_eq!(format_only("int64"), "faker.number.bigInt().toString()");
        assert_eq!(
            format_only("date-time"),
            "faker.date.anytime().toISOString()"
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
        assert_eq!(regex_literal("a/b\nc"), "/a\\/b\\nc/");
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
