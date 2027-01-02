use std::collections::HashSet;

use heck::{ToLowerCamelCase, ToPascalCase, ToSnakeCase};
use unicode_ident::{is_xid_continue, is_xid_start};

use crate::adapter::{EnumValue, MediaType};
use crate::config::{
    AffixNamingRule, CaseStyle, EnumMemberNamingRule, EnumMemberStrategy, IdentNamingRule,
};

pub fn to_case(input: &str, style: CaseStyle) -> String {
    let split = split_digit_before_upper(input);
    match style {
        CaseStyle::PascalCase => split.to_pascal_case(),
        CaseStyle::CamelCase => split.to_lower_camel_case(),
        CaseStyle::SnakeCase => split.to_snake_case(),
    }
}

fn split_digit_before_upper(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 2);
    let mut prev: Option<char> = None;
    for c in input.chars() {
        if prev.is_some_and(|p| p.is_ascii_digit()) && c.is_uppercase() {
            out.push(' ');
        }
        out.push(c);
        prev = Some(c);
    }
    out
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

fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\u{9}'..='\u{D}'
            | '\u{20}'
            | '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

pub fn parses_as_integer(raw: &str) -> bool {
    let trimmed = raw.trim_start_matches(is_js_whitespace);
    let unsigned = trimmed.strip_prefix(['-', '+']).unwrap_or(trimmed);
    unsigned.starts_with(|c: char| c.is_ascii_digit())
}

pub fn is_identifier_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c == '$' || c == '_' || is_xid_start(c) => {}
        _ => return false,
    }
    chars.all(|c| c == '$' || c == '\u{200C}' || c == '\u{200D}' || is_xid_continue(c))
}

pub fn is_valid_var_name(name: &str) -> bool {
    is_identifier_name(name) && !RESERVED_VAR_NAMES.contains(&name)
}

pub fn as_type_name(name: &str) -> String {
    if PREDEFINED_TYPE_NAMES.contains(&name) {
        format!("_{name}")
    } else {
        name.to_string()
    }
}

fn ensure_valid_var_name(name: String) -> String {
    if is_valid_var_name(&name) {
        name
    } else {
        format!("_{name}")
    }
}

pub fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for c in value.chars() {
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

pub fn regex_literal(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len() + 2);
    out.push('/');
    let mut in_class = false;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push('\\');
                if let Some(next) = chars.next() {
                    match line_terminator_escape(next) {
                        Some(escape) => out.push_str(escape),
                        None => out.push(next),
                    }
                }
            }
            '[' => {
                in_class = true;
                out.push(c);
            }
            ']' => {
                in_class = false;
                out.push(c);
            }
            '/' if !in_class => out.push_str("\\/"),
            c => match line_terminator_escape(c) {
                Some(escape) => {
                    out.push('\\');
                    out.push_str(escape);
                }
                None => out.push(c),
            },
        }
    }
    out.push('/');
    out
}

fn line_terminator_escape(c: char) -> Option<&'static str> {
    match c {
        '\n' => Some("n"),
        '\r' => Some("r"),
        '\u{2028}' => Some("u2028"),
        '\u{2029}' => Some("u2029"),
        _ => None,
    }
}

pub fn property_key(name: &str) -> String {
    if is_identifier_name(name) {
        name.to_string()
    } else {
        quote(name)
    }
}

pub fn apply_ident_rule(raw: &str, rule: &IdentNamingRule) -> String {
    let base = if rule.preserve_valid_identifier
        && is_identifier_name(raw)
        && raw
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase() || c == '_')
    {
        raw.to_string()
    } else {
        to_case(raw, rule.case)
    };
    ensure_valid_var_name(format!("{}{base}{}", rule.prefix, rule.suffix))
}

pub fn apply_affix_rule(base: &str, rule: &AffixNamingRule) -> String {
    apply_affix_rule_with_suffix(base, "", rule)
}

pub fn apply_affix_rule_with_suffix(base: &str, dedupe: &str, rule: &AffixNamingRule) -> String {
    ensure_valid_var_name(format!(
        "{}{}{dedupe}{}",
        rule.prefix,
        to_case(base, rule.case),
        rule.suffix
    ))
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
    property_key(&escape_member(string_member(type_name, raw, rule)))
}

pub fn enum_members(
    type_name: &str,
    values: &[EnumValue],
    rule: &EnumMemberNamingRule,
) -> Vec<String> {
    let bases = values.iter().map(|value| {
        escape_member(match value {
            EnumValue::String(raw) => string_member(type_name, raw, rule),
            EnumValue::Number(n) => format!("Value{n}").replace('.', "_"),
            EnumValue::Bool(true) => "True".to_string(),
            EnumValue::Bool(false) => "False".to_string(),
            EnumValue::Null => "Null".to_string(),
        })
    });
    distinct_names(bases, &[PROTOTYPE_KEY])
        .iter()
        .map(|name| property_key(name))
        .collect()
}

const PROTOTYPE_KEY: &str = "__proto__";

pub fn distinct_names(bases: impl IntoIterator<Item = String>, reserved: &[&str]) -> Vec<String> {
    let mut taken: HashSet<String> = reserved.iter().map(|name| name.to_string()).collect();
    bases
        .into_iter()
        .map(|base| {
            let mut name = base.clone();
            let mut counter = 2;
            while !taken.insert(name.clone()) {
                name = format!("{base}_{counter}");
                counter += 1;
            }
            name
        })
        .collect()
}

pub fn prefix_integer_key(type_name: &str, raw: &str) -> String {
    if parses_as_integer(raw) {
        format!("{type_name}_{raw}")
    } else {
        raw.to_string()
    }
}

pub fn object_key(name: &str) -> String {
    if name == PROTOTYPE_KEY {
        format!("[{}]", quote(name))
    } else {
        property_key(name)
    }
}

fn escape_member(name: String) -> String {
    if is_identifier_name(&name) {
        return name;
    }
    let prefixed = format!("_{name}");
    if is_identifier_name(&prefixed) {
        prefixed
    } else {
        name
    }
}

fn string_member(type_name: &str, raw: &str, rule: &EnumMemberNamingRule) -> String {
    let keyed = if rule.digit_prefix {
        prefix_integer_key(type_name, raw)
    } else {
        raw.to_string()
    };

    match rule.strategy {
        EnumMemberStrategy::Preserve if is_identifier_name(&keyed) => keyed,
        EnumMemberStrategy::Case => to_case(&keyed, rule.case),
        EnumMemberStrategy::KubbCompat | EnumMemberStrategy::Preserve => {
            transform_key_kubb_compat(&keyed, rule)
        }
    }
}

fn transform_key_kubb_compat(str: &str, rule: &EnumMemberNamingRule) -> String {
    if !parses_as_integer(str) {
        if rule.preserve_screaming_snake && str == str.to_uppercase() && str.contains('_') {
            return str.to_string();
        }
        if rule.preserve_all_caps && str == str.to_uppercase() {
            return str.to_string();
        }
    }

    let pascal: String = str
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect();
    match rule.case {
        CaseStyle::PascalCase => pascal,
        other => to_case(&pascal, other),
    }
}

pub fn enum_object_name(type_name: &str) -> String {
    ensure_valid_var_name(kubb_camel_case(type_name))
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

const PREDEFINED_TYPE_NAMES: &[&str] = &[
    "any", "bigint", "never", "number", "object", "string", "symbol", "unknown",
];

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

    fn ident_rule(case: CaseStyle) -> IdentNamingRule {
        IdentNamingRule {
            case,
            prefix: String::new(),
            suffix: String::new(),
            preserve_valid_identifier: true,
        }
    }

    fn members(type_name: &str, raws: &[&str], rule: &EnumMemberNamingRule) -> Vec<String> {
        let values: Vec<EnumValue> = raws
            .iter()
            .map(|raw| EnumValue::String((*raw).to_string()))
            .collect();
        enum_members(type_name, &values, rule)
    }

    #[test]
    fn identifier_names_follow_ecmascript() {
        for name in [
            "$",
            "$ref",
            "_",
            "a1",
            "ñandú",
            "日本",
            "class",
            "a\u{200C}b",
            "A$b",
        ] {
            assert!(is_identifier_name(name), "{name}");
        }
        for name in ["", "1st", "a-b", "a.b", " a", "\u{200C}a", "a b", "-1"] {
            assert!(!is_identifier_name(name), "{name}");
        }
    }

    #[test]
    fn property_keys_are_quoted_only_when_not_identifier_names() {
        assert_eq!(property_key("class"), "class");
        assert_eq!(property_key("$ref"), "$ref");
        assert_eq!(property_key("ñandú"), "ñandú");
        assert_eq!(property_key("x-total"), "'x-total'");
        assert_eq!(property_key("1st"), "'1st'");
        assert_eq!(property_key(""), "''");
        assert_eq!(property_key("it's"), "'it\\'s'");
        assert_eq!(property_key("a\nb"), "'a\\nb'");
    }

    #[test]
    fn type_names_escape_reserved_words() {
        let camel = ident_rule(CaseStyle::CamelCase);
        assert_eq!(apply_ident_rule("class", &camel), "_class");
        assert_eq!(apply_ident_rule("default", &camel), "_default");
        assert_eq!(apply_ident_rule("enum", &camel), "_enum");
        assert_eq!(apply_ident_rule("string", &camel), "string");
        assert_eq!(apply_ident_rule("status", &camel), "status");
        assert_eq!(schema_type_name("Date", CaseStyle::PascalCase), "_Date");
        assert_eq!(schema_type_name("class", CaseStyle::PascalCase), "Class");
    }

    #[test]
    fn type_names_escape_a_leading_digit() {
        assert_eq!(schema_type_name("409", CaseStyle::PascalCase), "_409");
        assert_eq!(
            schema_type_name("504AccountCancel", CaseStyle::PascalCase),
            "_504AccountCancel"
        );
    }

    #[test]
    fn lowercase_predefined_names_are_prefixed_only_as_type_names() {
        for name in PREDEFINED_TYPE_NAMES {
            assert_eq!(as_type_name(name), format!("_{name}"));
        }
        assert_eq!(as_type_name("strings"), "strings");
        assert_eq!(as_type_name("String"), "String");
    }

    #[test]
    fn parse_int_whitespace_is_ecmascripts() {
        assert!(parses_as_integer(
            "\u{A0}\u{FEFF}\u{2028}\t\u{B}\u{C}\u{3000}12"
        ));
        assert!(!parses_as_integer("\u{85}12"));
        assert!(!parses_as_integer("\u{180E}12"));
    }

    #[test]
    fn type_names_keep_unicode_letters() {
        assert_eq!(schema_type_name("Ñandú", CaseStyle::PascalCase), "Ñandú");
        assert_eq!(schema_type_name("_Ñandú", CaseStyle::PascalCase), "_Ñandú");
    }

    #[test]
    fn affix_names_escape_reserved_words() {
        let rule = AffixNamingRule {
            case: CaseStyle::CamelCase,
            prefix: String::new(),
            suffix: String::new(),
        };
        assert_eq!(apply_affix_rule("Delete", &rule), "_delete");
        assert_eq!(apply_affix_rule("Pet", &rule), "pet");
    }

    #[test]
    fn enum_object_names_escape_reserved_words() {
        assert_eq!(enum_object_name("Class"), "_class");
        assert_eq!(enum_object_name("Enum"), "_enum");
        assert_eq!(enum_object_name("409"), "_409");
    }

    #[test]
    fn enum_keys_prefix_whatever_parse_int_reads_as_a_number() {
        let rule = kubb_rule();
        assert_eq!(enum_member_name("Status", "1st", &rule), "Status1st");
        assert_eq!(enum_member_name("Status", "-1", &rule), "Status1");
        assert_eq!(enum_member_name("Status", "+2", &rule), "'Status+2'");
        assert_eq!(enum_member_name("Status", " 3", &rule), "Status3");
        assert_eq!(enum_member_name("Status", "\t4x", &rule), "Status4x");
        assert_eq!(enum_member_name("Status", "-", &rule), "'-'");
        assert_eq!(enum_member_name("Status", "a1", &rule), "A1");
    }

    #[test]
    fn enum_keys_from_awkward_values_are_valid_members() {
        let rule = kubb_rule();
        assert_eq!(
            members(
                "Status",
                &["a-b", "1st", "", "$ref", "ñandú", "a.b", "class"],
                &rule
            ),
            ["AB", "Status1st", "_", "$ref", "Ñandú", "'A.b'", "Class"]
        );
    }

    #[test]
    fn enum_keys_that_collide_after_sanitising_get_a_counter() {
        let rule = kubb_rule();
        assert_eq!(
            members("Status", &["a-b", "a_b", "AB", "1", "-1", " 1"], &rule),
            ["AB", "AB_2", "AB_3", "Status1", "Status1_2", "Status1_3"]
        );
    }

    #[test]
    fn enum_members_name_numbers_booleans_and_null() {
        let values = [
            EnumValue::Number(1.5),
            EnumValue::Number(-2.0),
            EnumValue::Bool(true),
            EnumValue::Null,
            EnumValue::String("null".into()),
        ];
        assert_eq!(
            enum_members("Status", &values, &kubb_rule()),
            ["Value1_5", "'Value-2'", "True", "Null", "Null_2"]
        );
    }

    #[test]
    fn preserve_keeps_reserved_words_as_enum_members() {
        let rule = EnumMemberNamingRule {
            strategy: EnumMemberStrategy::Preserve,
            ..kubb_rule()
        };
        assert_eq!(enum_member_name("Status", "class", &rule), "class");
        assert_eq!(enum_member_name("Status", "$ref", &rule), "$ref");
    }

    #[test]
    fn preserve_applies_case_to_keys_it_cannot_keep() {
        let rule = EnumMemberNamingRule {
            strategy: EnumMemberStrategy::Preserve,
            case: CaseStyle::CamelCase,
            ..kubb_rule()
        };
        assert_eq!(
            enum_member_name("Status", "no-additives", &rule),
            "noAdditives"
        );
        assert_eq!(enum_member_name("Status", "keep_me", &rule), "keep_me");
    }

    #[test]
    fn kubb_compat_applies_case() {
        let camel = EnumMemberNamingRule {
            case: CaseStyle::CamelCase,
            ..kubb_rule()
        };
        assert_eq!(
            enum_member_name("Status", "no_additives", &camel),
            "noAdditives"
        );
        let snake = EnumMemberNamingRule {
            case: CaseStyle::SnakeCase,
            ..kubb_rule()
        };
        assert_eq!(
            enum_member_name("Status", "no-additives", &snake),
            "no_additives"
        );
        assert_eq!(enum_member_name("Status", "HTTP_OK", &snake), "HTTP_OK");
    }

    #[test]
    fn regex_literals_escape_slashes_outside_classes_and_line_terminators() {
        assert_eq!(regex_literal("a/b\nc"), "/a\\/b\\nc/");
        assert_eq!(regex_literal("^[a-z/]+$"), "/^[a-z/]+$/");
        assert_eq!(regex_literal("[a]/[/]"), "/[a]\\/[/]/");
        assert_eq!(regex_literal(r"\[/\]"), r"/\[\/\]/");
        assert_eq!(regex_literal(r"\\/"), r"/\\\//");
        assert_eq!(regex_literal(r"^\d+'$"), r"/^\d+'$/");
        assert_eq!(
            regex_literal("^a\nb\rc\u{2028}d\u{2029}e$"),
            "/^a\\nb\\rc\\u2028d\\u2029e$/"
        );
        assert_eq!(regex_literal("a\\\nb\\\u{2028}"), "/a\\nb\\u2028/");
    }
}
