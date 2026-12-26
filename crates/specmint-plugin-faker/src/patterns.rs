use specmint::adapter::{ParsedSpec, SchemaNode};

use crate::RegexGenerator;
use crate::faker_expr::{faker_throws, to_faker_pattern};

const FAKER_CLASS_PUNCTUATION: &str = "-!@#$&()`.+,/\"_";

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
        .filter_map(|(location, pattern)| {
            let randexp = randexp_gap(&pattern);
            let advice = match randexp {
                None => "; set plugins.faker.regexGenerator to \"randexp\"",
                Some(_) => "",
            };
            Some(match generator {
                RegexGenerator::Faker if faker_throws(&pattern) => {
                    let gap = faker_gap(&pattern)
                        .unwrap_or_else(|| "a character class it reads as empty".into());
                    format!(
                        "{location} has the pattern `{pattern}`, which faker.helpers.fromRegExp can't generate ({gap}), so its factory values are random strings that don't match it{advice}"
                    )
                }
                RegexGenerator::Faker => {
                    let gap = faker_gap(&pattern)?;
                    format!(
                        "{location} has the pattern `{pattern}`, which faker.helpers.fromRegExp can't generate ({gap}), so its factory values may not match it{advice}"
                    )
                }
                RegexGenerator::Randexp => format!(
                    "{location} has the pattern `{pattern}`, which randexp can't generate ({}), so its factory values may not match it",
                    randexp?
                ),
            })
        })
        .collect()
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
    let mut in_class = false;
    let mut previous: Option<char> = None;
    let mut index = 0;
    while index < chars.len() {
        let ch = chars[index];
        let next = chars.get(index + 1).copied();
        if in_class {
            match ch {
                ']' => in_class = false,
                '\\' => return Some(format!("`\\{}` in a character class", next.unwrap_or(' '))),
                ch if ch.is_ascii_alphanumeric() || FAKER_CLASS_PUNCTUATION.contains(ch) => {}
                ch => return Some(format!("`{ch}` in a character class")),
            }
        } else {
            match ch {
                '[' => {
                    in_class = true;
                    if next == Some('^') {
                        index += 1;
                    }
                }
                '(' | ')' => return Some("groups".into()),
                '|' => return Some("alternation".into()),
                '\\' => return Some(format!("`\\{}`", next.unwrap_or(' '))),
                '^' | '$' => return Some("anchors inside the pattern".into()),
                '?' | '*' | '+' => {
                    let quantifiable =
                        previous.is_some_and(|p| p.is_ascii_alphanumeric() || p == '.' || p == ']');
                    if !quantifiable {
                        return Some(format!(
                            "`{ch}` after `{}`",
                            previous.map(String::from).unwrap_or_default()
                        ));
                    }
                }
                '{' => {
                    let close = chars[index..].iter().position(|c| *c == '}')?;
                    index += close;
                    if chars.get(index + 1) == Some(&'?') {
                        return Some("lazy quantifiers".into());
                    }
                }
                _ => {}
            }
        }
        previous = Some(chars[index]);
        index += 1;
    }
    None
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
        if chars[index] == '\\' {
            match chars.get(index + 1) {
                Some('p' | 'P') => return Some("Unicode property escapes".into()),
                Some('b' | 'B') => return Some("word boundaries".into()),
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
