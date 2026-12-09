use heck::{ToLowerCamelCase, ToPascalCase, ToSnakeCase};

use crate::adapter::MediaType;
use crate::config::{CaseStyle, EnumMemberNamingRule, EnumMemberStrategy, IdentNamingRule};

pub fn to_case(input: &str, style: CaseStyle) -> String {
    match style {
        CaseStyle::PascalCase => input.to_pascal_case(),
        CaseStyle::CamelCase => input.to_lower_camel_case(),
        CaseStyle::SnakeCase => input.to_snake_case(),
    }
}

pub fn status_code_name(status: &str) -> String {
    let class = status
        .strip_suffix("XX")
        .or_else(|| status.strip_suffix("xx"));
    match class {
        Some(digit) if !digit.is_empty() && digit.chars().all(|c| c.is_ascii_digit()) => {
            format!("{digit}xx")
        }
        _ => to_case(status, CaseStyle::PascalCase),
    }
}

pub fn content_type_name(media_type: &MediaType) -> String {
    match media_type.essence() {
        "application/x-www-form-urlencoded" => return "FormUrlEncoded".to_string(),
        "multipart/form-data" => return "FormData".to_string(),
        _ => {}
    }
    let name = to_case(media_type.subtype(), CaseStyle::PascalCase);
    if name.is_empty() {
        "Unknown".to_string()
    } else {
        name
    }
}

fn key_starts_with_digit(raw: &str) -> bool {
    raw.chars().next().is_some_and(|c| c.is_ascii_digit())
}

pub fn is_valid_ts_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c == '_' || c.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

pub fn apply_ident_rule(raw: &str, rule: &IdentNamingRule) -> String {
    let base = if rule.preserve_valid_identifier
        && is_valid_ts_identifier(raw)
        && raw
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase() || c == '_')
    {
        raw.to_string()
    } else {
        to_case(raw, rule.case)
    };
    format!("{}{base}{}", rule.prefix, rule.suffix)
}

pub fn schema_type_name(schema_name: &str, style: CaseStyle) -> String {
    apply_ident_rule(
        schema_name,
        &IdentNamingRule {
            case: style,
            prefix: String::new(),
            suffix: String::new(),
            preserve_valid_identifier: true,
        },
    )
}

pub fn enum_member_name(type_name: &str, raw: &str, rule: &EnumMemberNamingRule) -> String {
    let keyed = if rule.digit_prefix && key_starts_with_digit(raw) {
        format!("{type_name}_{raw}")
    } else {
        raw.to_string()
    };

    let named = match rule.strategy {
        EnumMemberStrategy::Preserve if is_valid_ts_identifier(&keyed) => keyed,
        EnumMemberStrategy::Case => to_case(&keyed, rule.case),
        EnumMemberStrategy::KubbCompat | EnumMemberStrategy::Preserve => {
            transform_key_kubb_compat(&keyed, rule)
        }
    };

    if is_valid_ts_identifier(&named) {
        named
    } else {
        format!("_{named}")
    }
}

fn transform_key_kubb_compat(str: &str, rule: &EnumMemberNamingRule) -> String {
    if !key_starts_with_digit(str) {
        if rule.preserve_screaming_snake && str == str.to_uppercase() && str.contains('_') {
            return str.to_string();
        }
        if rule.preserve_all_caps && str == str.to_uppercase() {
            return str.to_string();
        }
    }

    let _ = rule.case;
    str.split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

pub fn enum_object_name(type_name: &str) -> String {
    let name = kubb_camel_case(type_name);
    let starts_with_digit = name.chars().next().is_none_or(|c| c.is_ascii_digit());
    if starts_with_digit || RESERVED_VAR_NAMES.contains(&name.as_str()) {
        format!("_{name}")
    } else {
        name
    }
}

fn kubb_camel_case(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut spaced = String::with_capacity(chars.len() * 2);
    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|p| chars[p]);
        let next = chars.get(i + 1).copied();
        let lower_or_digit_then_upper = prev
            .is_some_and(|p| p.is_ascii_lowercase() || p.is_ascii_digit())
            && c.is_ascii_uppercase();
        let acronym_then_word = prev.is_some_and(|p| p.is_ascii_uppercase())
            && c.is_ascii_uppercase()
            && next.is_some_and(|n| n.is_ascii_lowercase());
        if lower_or_digit_then_upper || acronym_then_word {
            spaced.push(' ');
        }
        spaced.push(c);
    }
    spaced
        .split(|c: char| c.is_whitespace() || "-_./\\:".contains(c))
        .filter(|word| !word.is_empty())
        .enumerate()
        .map(|(i, word)| {
            if word.chars().count() > 1 && word == word.to_uppercase() {
                return word.to_string();
            }
            let mut rest = word.chars();
            let head = rest.next().map_or_else(String::new, |h| {
                if i == 0 {
                    h.to_lowercase().collect()
                } else {
                    h.to_uppercase().collect()
                }
            });
            head + rest.as_str()
        })
        .collect::<String>()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

const RESERVED_VAR_NAMES: &[&str] = &[
    "abstract",
    "arguments",
    "await",
    "boolean",
    "break",
    "byte",
    "case",
    "catch",
    "char",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "double",
    "else",
    "enum",
    "eval",
    "export",
    "extends",
    "false",
    "final",
    "finally",
    "float",
    "for",
    "function",
    "goto",
    "if",
    "implements",
    "import",
    "in",
    "instanceof",
    "int",
    "interface",
    "let",
    "long",
    "native",
    "new",
    "null",
    "package",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "static",
    "super",
    "switch",
    "synchronized",
    "this",
    "throw",
    "throws",
    "transient",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "volatile",
    "while",
    "with",
    "yield",
    "Array",
    "Date",
    "hasOwnProperty",
    "Infinity",
    "isFinite",
    "isNaN",
    "isPrototypeOf",
    "length",
    "Math",
    "name",
    "NaN",
    "Number",
    "Object",
    "prototype",
    "String",
    "toString",
    "undefined",
    "valueOf",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CaseStyle;

    fn kubb_rule() -> EnumMemberNamingRule {
        EnumMemberNamingRule::default()
    }

    #[test]
    fn preserves_screaming_snake() {
        assert_eq!(
            enum_member_name("Status", "HTTP_OK", &kubb_rule()),
            "HTTP_OK"
        );
    }

    #[test]
    fn pascal_cases_snake() {
        assert_eq!(
            enum_member_name("Status", "no_additives", &kubb_rule()),
            "NoAdditives"
        );
    }

    #[test]
    fn preserves_all_caps_token() {
        assert_eq!(enum_member_name("Status", "OK", &kubb_rule()), "OK");
    }

    #[test]
    fn prefixes_digit_leading_keys_like_kubb() {
        assert_eq!(
            enum_member_name("HTTPHeader", "5_1_to_3_cache_directives", &kubb_rule()),
            "HTTPHeader51To3CacheDirectives"
        );
        assert_eq!(
            enum_member_name("HTTPHeader", "5_5_ETAG", &kubb_rule()),
            "HTTPHeader55ETAG"
        );
        assert_eq!(
            enum_member_name("HTTPHeader", "11_1_retry_after_seconds", &kubb_rule()),
            "HTTPHeader111RetryAfterSeconds"
        );
    }

    #[test]
    fn preserves_acronym_schema_names() {
        assert_eq!(
            schema_type_name("HTTPHeader", CaseStyle::PascalCase),
            "HTTPHeader"
        );
    }

    #[test]
    fn case_strategy_forces_heck_casing() {
        let rule = EnumMemberNamingRule {
            strategy: EnumMemberStrategy::Case,
            case: CaseStyle::PascalCase,
            digit_prefix: false,
            preserve_screaming_snake: false,
            preserve_all_caps: false,
        };
        assert_eq!(enum_member_name("Status", "HTTP_OK", &rule), "HttpOk");
    }

    #[test]
    fn ident_rule_applies_prefix_suffix() {
        let rule = IdentNamingRule {
            case: CaseStyle::PascalCase,
            prefix: "I".into(),
            suffix: "Dto".into(),
            preserve_valid_identifier: false,
        };
        assert_eq!(apply_ident_rule("pet_status", &rule), "IPetStatusDto");
    }
}
