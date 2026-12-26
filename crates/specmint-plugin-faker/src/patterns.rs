use specmint::adapter::{ParsedSpec, SchemaNode};

use crate::RegexGenerator;
use crate::faker_expr::to_faker_pattern;
use crate::syntax::{CLASS_PUNCTUATION, ClassItem, can_expand, parse_class, translate};

pub fn pattern_warnings(spec: &ParsedSpec, generator: RegexGenerator) -> Vec<String> {
    let mut found = Vec::new();
    for (name, schema) in &spec.schemas {
        collect(schema, format!("components.schemas.{name}"), &mut found);
    }
    for operation in &spec.operations {
        let id = &operation.operation_id;
        if let Some(body) = &operation.request_body {
            collect(body, format!("the request body of {id}"), &mut found);
        }
        for (code, schema) in &operation.responses {
            collect(schema, format!("the {code} response of {id}"), &mut found);
        }
    }
    found
        .into_iter()
        .filter_map(|(location, pattern)| warning(&location, &pattern, generator))
        .collect()
}

fn warning(location: &str, pattern: &str, generator: RegexGenerator) -> Option<String> {
    let subject = format!("{location} has the pattern `{pattern}`");
    let random = "so its factory values are random strings that don't match it";
    let source = match translate(pattern) {
        Ok(translated) => translated.source,
        Err(reason) => {
            return Some(format!(
                "{subject}, which isn't a JavaScript regular expression ({reason}), {random}"
            ));
        }
    };
    let randexp = randexp_gap(&source);
    match generator {
        RegexGenerator::Faker => {
            let gap = faker_gap(&source)?;
            if can_expand(&source) {
                return None;
            }
            let outcome = if faker_throws(&source) {
                random
            } else {
                "so its factory values may not match it"
            };
            let advice = match randexp {
                None => "; set plugins.faker.regexGenerator to \"randexp\"",
                Some(_) => "",
            };
            Some(format!(
                "{subject}, which faker.helpers.fromRegExp can't generate ({gap}), {outcome}{advice}"
            ))
        }
        RegexGenerator::Randexp => Some(format!(
            "{subject}, which randexp can't generate ({}), so its factory values may not match it",
            randexp?
        )),
    }
}

fn collect(schema: &SchemaNode, location: String, found: &mut Vec<(String, String)>) {
    match schema {
        SchemaNode::Primitive { constraints, .. } => {
            if let Some(pattern) = &constraints.pattern {
                found.push((location, pattern.clone()));
            }
        }
        SchemaNode::Object {
            properties,
            additional_properties,
            ..
        } => {
            for (name, property) in properties {
                collect(property, format!("{location}.properties.{name}"), found);
            }
            if let Some(additional) = additional_properties {
                collect(
                    additional,
                    format!("{location}.additionalProperties"),
                    found,
                );
            }
        }
        SchemaNode::Array { items, .. } => collect(items, format!("{location}.items"), found),
        SchemaNode::AllOf { items, .. } => members(items, &location, "allOf", found),
        SchemaNode::OneOf { items, .. } => members(items, &location, "oneOf", found),
        SchemaNode::AnyOf { items, .. } => members(items, &location, "anyOf", found),
        SchemaNode::Ref { .. } | SchemaNode::Enum { .. } | SchemaNode::Unknown { .. } => {}
    }
}

fn members(items: &[SchemaNode], location: &str, keyword: &str, found: &mut Vec<(String, String)>) {
    for (index, item) in items.iter().enumerate() {
        collect(item, format!("{location}.{keyword}[{index}]"), found);
    }
}

pub fn faker_gap(pattern: &str) -> Option<String> {
    let transformed = to_faker_pattern(pattern);
    let body = transformed.trim_start_matches('^').trim_end_matches('$');
    let chars: Vec<char> = body.chars().collect();
    let mut previous: Option<char> = None;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        let next = chars.get(index + 1).copied();
        let quantifiable =
            previous.is_some_and(|p| p.is_ascii_alphanumeric() || p == '.' || p == ']');
        match ch {
            '[' => {
                let (class, length) = parse_class(&chars[index + 1..])?;
                if let Some(gap) = class_gap(class.negated, &class.items) {
                    return Some(gap);
                }
                index += length;
            }
            '(' | ')' => return Some("groups".into()),
            '|' => return Some("alternation".into()),
            '\\' => return Some(format!("`\\{}`", next.unwrap_or(' '))),
            '^' | '$' => return Some("anchors inside the pattern".into()),
            '?' | '*' | '+' | '{' => {
                if !quantifiable {
                    return Some(format!(
                        "`{ch}` after `{}`",
                        previous.map(String::from).unwrap_or_default()
                    ));
                }
                if ch == '{' {
                    index += chars[index..].iter().position(|c| *c == '}')?;
                    if chars.get(index + 1) == Some(&'?') {
                        return Some("lazy quantifiers".into());
                    }
                }
            }
            _ => {}
        }
        previous = Some(chars[index]);
        index += 1;
    }
    None
}

fn class_gap(negated: bool, items: &[ClassItem]) -> Option<String> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    for (position, item) in items.iter().enumerate() {
        match *item {
            ClassItem::Escape(escape) => {
                return Some(format!("`\\{escape}` in a character class"));
            }
            ClassItem::Range(from, to) if !(word(from) && word(to)) => {
                return Some(format!("the range `{from}-{to}` in a character class"));
            }
            ClassItem::Char('-') if !negated && items.len() > 1 => {
                if position != 0 && position + 1 != items.len() {
                    return Some("`-` in a character class".into());
                }
            }
            ClassItem::Char(c)
                if c == '-' || !(c.is_ascii_alphanumeric() || CLASS_PUNCTUATION.contains(c)) =>
            {
                return Some(format!("`{c}` in a character class"));
            }
            ClassItem::Char(c) if negated && !c.is_ascii_alphanumeric() => {
                return Some(format!("`{c}` in a negated character class"));
            }
            _ => {}
        }
    }
    None
}

pub fn faker_throws(pattern: &str) -> bool {
    let transformed = to_faker_pattern(pattern);
    let chars: Vec<char> = transformed.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '\\' => index += 1,
            '[' => {
                let Some((class, length)) = parse_class(&chars[index + 1..]) else {
                    return false;
                };
                let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
                let usable = class.items.iter().any(|item| match *item {
                    ClassItem::Char(c) => {
                        c != '-' && (c.is_ascii_alphanumeric() || CLASS_PUNCTUATION.contains(c))
                    }
                    ClassItem::Range(from, to) => word(from) || word(to),
                    ClassItem::Escape(_) => true,
                });
                let leading_dash =
                    class.items.len() > 1 && class.items.first() == Some(&ClassItem::Char('-'));
                if !class.negated && !leading_dash && !usable {
                    return true;
                }
                index += length;
            }
            _ => {}
        }
        index += 1;
    }
    false
}

pub fn randexp_gap(pattern: &str) -> Option<String> {
    if ["(?=", "(?!", "(?<=", "(?<!"]
        .iter()
        .any(|look| pattern.contains(look))
    {
        return Some("lookarounds".into());
    }
    if pattern.chars().any(|c| c > '\u{ffff}') {
        return Some("characters outside the Basic Multilingual Plane".into());
    }
    let chars: Vec<char> = pattern.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        match chars[index] {
            '[' => {
                if let Some((class, length)) = parse_class(&chars[index + 1..]) {
                    if !class.is_satisfiable() {
                        return Some("a character class nothing it draws from matches".into());
                    }
                    let escapes_boundary = class
                        .items
                        .iter()
                        .any(|item| matches!(item, ClassItem::Escape('b' | 'p' | 'P' | 'c')));
                    if !escapes_boundary {
                        index += length + 1;
                        continue;
                    }
                }
            }
            '^' if index > 0 && !matches!(chars[index - 1], '|' | '(' | ':') => {
                return Some("an anchor inside the pattern".into());
            }
            '$' if !matches!(chars.get(index + 1), None | Some('|' | ')')) => {
                return Some("an anchor inside the pattern".into());
            }
            _ => {}
        }
        if chars[index] == '\\' {
            match chars.get(index + 1) {
                Some('p' | 'P') => return Some("Unicode property escapes".into()),
                Some('b' | 'B') => return Some("word boundaries".into()),
                Some('c') => return Some("control escapes".into()),
                _ => {}
            }
            index += 1;
        }
        index += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{faker_gap, randexp_gap};

    #[test]
    fn faker_handles_classes_counts_and_rewritten_escapes() {
        for pattern in [
            r"^\d{3}/[a-z]+$",
            r"^[A-Z]{2}[0-9]{2,4}$",
            r"\w{2,}",
            r"[a-z_.-]+@[a-z]+\.com",
            r"^[^0-9]{3}$",
            r"a+b*c?",
        ] {
            assert_eq!(faker_gap(pattern), None, "{pattern}");
        }
    }

    #[test]
    fn faker_reports_what_it_cannot_generate() {
        for (pattern, gap) in [
            (r"^[a-z]+(-[a-z]+)?$", "groups"),
            (r"cat|dog", "alternation"),
            (r"\s+", r"`\s`"),
            (r"[a-z ]+", "` ` in a character class"),
            (r"x-+", "`+` after `-`"),
            (r"a{2,3}?", "lazy quantifiers"),
            (r"a^b", "anchors inside the pattern"),
        ] {
            assert_eq!(faker_gap(pattern).as_deref(), Some(gap), "{pattern}");
        }
    }

    #[test]
    fn randexp_reports_lookarounds_property_escapes_and_boundaries() {
        assert_eq!(randexp_gap(r"^[a-z]+(-[a-z]+)?$"), None);
        assert_eq!(randexp_gap(r"(a)\1\d\s"), None);
        assert_eq!(randexp_gap(r"a(?!b)").as_deref(), Some("lookarounds"));
        assert_eq!(
            randexp_gap(r"\p{L}+").as_deref(),
            Some("Unicode property escapes")
        );
        assert_eq!(randexp_gap(r"\bword").as_deref(), Some("word boundaries"));
    }
}
