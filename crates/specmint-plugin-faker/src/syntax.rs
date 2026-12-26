use specmint::naming::quote;

pub const CLASS_PUNCTUATION: &str = "-!@#$&()`.+,/\"_";
const UNICODE_SYNTAX: &str = "^$\\.*+?()[]{}|/";
const MAX_RANGE: usize = 128;
const OPEN_REPEAT: u32 = 10;

pub struct Translated {
    pub source: String,
    pub flags: String,
}

pub fn translate(pattern: &str) -> Result<Translated, String> {
    let mut rest = pattern;
    let mut flags = String::new();
    while let Some(tail) = rest.strip_prefix("(?") {
        let Some(end) = tail.find(')') else { break };
        let inline = &tail[..end];
        if inline.is_empty() || !inline.chars().all(|flag| "ims".contains(flag)) {
            break;
        }
        for flag in inline.chars() {
            if !flags.contains(flag) {
                flags.push(flag);
            }
        }
        rest = &tail[end + 1..];
    }
    let source = rewrite(rest)?;
    if needs_unicode_flag(&source) {
        flags.push('u');
    }
    Ok(Translated { source, flags })
}

fn rewrite(pattern: &str) -> Result<String, String> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::with_capacity(pattern.len());
    let mut names: Vec<Option<String>> = Vec::new();
    let mut depth = 0usize;
    let mut in_class = false;
    let mut quantified = false;
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        let next = chars.get(index + 1).copied();
        let was_quantified = std::mem::take(&mut quantified);
        match c {
            '\\' => {
                let Some(next) = next else {
                    return Err("a trailing backslash".into());
                };
                if let Some((decoded, length)) = code_point_escape(&chars[index + 1..]) {
                    if UNICODE_SYNTAX.contains(decoded) || (in_class && decoded == '-') {
                        out.push('\\');
                    }
                    out.push(decoded);
                    index += length + 1;
                    continue;
                }
                if next == 'k'
                    && chars.get(index + 2) == Some(&'<')
                    && let Some(length) = chars[index + 3..].iter().position(|c| *c == '>')
                {
                    let name: String = chars[index + 3..index + 3 + length].iter().collect();
                    let number = names
                        .iter()
                        .position(|group| group.as_deref() == Some(name.as_str()))
                        .ok_or_else(|| format!("a backreference to the unknown group `{name}`"))?;
                    out.push_str(&format!("\\{}", number + 1));
                    index += length + 4;
                    continue;
                }
                out.push('\\');
                out.push(next);
                index += 2;
                continue;
            }
            '[' if !in_class => in_class = true,
            ']' if in_class => in_class = false,
            _ if in_class => {}
            '(' => {
                depth += 1;
                if next != Some('?') {
                    names.push(None);
                } else {
                    let after = &chars[index + 2..];
                    let lookbehind = matches!(after, ['<', '=' | '!', ..]);
                    let named = match after {
                        ['<', ..] if !lookbehind => Some(1),
                        ['P', '<', ..] => Some(2),
                        _ => None,
                    };
                    if let Some(skip) = named {
                        let length = after[skip..]
                            .iter()
                            .position(|c| *c == '>')
                            .ok_or("an unterminated group name")?;
                        names.push(Some(after[skip..skip + length].iter().collect()));
                        out.push('(');
                        index += 2 + skip + length + 1;
                        continue;
                    }
                    if !(lookbehind || matches!(after, [':' | '=' | '!', ..])) {
                        return Err("inline flags or a group JavaScript doesn't have".into());
                    }
                    out.push_str("(?");
                    index += 2;
                    continue;
                }
            }
            ')' => {
                depth = depth.checked_sub(1).ok_or("an unmatched `)`")?;
            }
            '?' if was_quantified => {
                index += 1;
                continue;
            }
            '+' if was_quantified => return Err("possessive quantifiers".into()),
            '*' | '+' | '?' => quantified = true,
            '}' => quantified = true,
            _ => {}
        }
        out.push(c);
        index += 1;
    }
    if in_class {
        return Err("an unterminated character class".into());
    }
    if depth > 0 {
        return Err("an unmatched `(`".into());
    }
    Ok(out)
}

fn code_point_escape(chars: &[char]) -> Option<(char, usize)> {
    let hex = |digits: &[char]| {
        let text: String = digits.iter().collect();
        u32::from_str_radix(&text, 16).ok().and_then(char::from_u32)
    };
    match chars {
        ['u', '{', rest @ ..] => {
            let length = rest.iter().position(|c| *c == '}')?;
            Some((hex(&rest[..length])?, length + 3))
        }
        ['u', rest @ ..] if rest.len() >= 4 => Some((hex(&rest[..4])?, 5)),
        ['x', rest @ ..] if rest.len() >= 2 => Some((hex(&rest[..2])?, 3)),
        _ => None,
    }
}

fn needs_unicode_flag(source: &str) -> bool {
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        if c > '\u{ffff}' {
            return true;
        }
        if c == '\\' && matches!(chars.next(), Some('p' | 'P')) && chars.peek() == Some(&'{') {
            return true;
        }
    }
    false
}

pub fn unicode_escapes(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut chars = pattern.chars();
    let mut in_class = false;
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let Some(next) = chars.next() else {
                    out.push(c);
                    break;
                };
                let identity = next.is_ascii_punctuation()
                    && !UNICODE_SYNTAX.contains(next)
                    && !(in_class && next == '-');
                if !identity {
                    out.push(c);
                }
                out.push(next);
                continue;
            }
            '[' => in_class = true,
            ']' => in_class = false,
            _ => {}
        }
        out.push(c);
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClassItem {
    Char(char),
    Range(char, char),
    Escape(char),
}

pub struct Class {
    pub negated: bool,
    pub items: Vec<ClassItem>,
}

pub fn parse_class(chars: &[char]) -> Option<(Class, usize)> {
    let negated = chars.first() == Some(&'^');
    let mut index = usize::from(negated);
    let mut items = Vec::new();
    while index < chars.len() {
        match chars[index] {
            ']' => return Some((Class { negated, items }, index + 1)),
            '\\' => {
                let next = *chars.get(index + 1)?;
                items.push(if next.is_ascii_punctuation() {
                    ClassItem::Char(next)
                } else {
                    ClassItem::Escape(next)
                });
                index += 2;
            }
            start => match (chars.get(index + 1), chars.get(index + 2)) {
                (Some('-'), Some(&end)) if end != ']' && end != '\\' => {
                    items.push(ClassItem::Range(start, end));
                    index += 3;
                }
                _ => {
                    items.push(ClassItem::Char(start));
                    index += 1;
                }
            },
        }
    }
    None
}

fn printable() -> impl Iterator<Item = char> {
    ' '..='~'
}

fn escape_set(escape: char) -> Option<Vec<char>> {
    let digit = |c: &char| c.is_ascii_digit();
    let word = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
    Some(match escape {
        'd' => printable().filter(digit).collect(),
        'D' => printable().filter(|c| !digit(c)).collect(),
        'w' => printable().filter(word).collect(),
        'W' => printable().filter(|c| !word(c)).collect(),
        's' => vec![' '],
        'S' => printable().filter(|c| *c != ' ').collect(),
        'n' => vec!['\n'],
        'r' => vec!['\r'],
        't' => vec!['\t'],
        c if c.is_ascii_punctuation() => vec![c],
        _ => return None,
    })
}

impl ClassItem {
    fn matches(self, c: char) -> bool {
        let word = c.is_ascii_alphanumeric() || c == '_';
        match self {
            Self::Char(item) => item == c,
            Self::Range(from, to) => (from..=to).contains(&c),
            Self::Escape('d') => c.is_ascii_digit(),
            Self::Escape('D') => !c.is_ascii_digit(),
            Self::Escape('w') => word,
            Self::Escape('W') => !word,
            Self::Escape('s') => c.is_whitespace(),
            Self::Escape('S') => !c.is_whitespace(),
            Self::Escape('t') => c == '\t',
            Self::Escape('n') => c == '\n',
            Self::Escape('r') => c == '\r',
            Self::Escape(_) => false,
        }
    }
}

impl Class {
    pub fn is_satisfiable(&self) -> bool {
        if !self.negated {
            return !self.items.is_empty();
        }
        (' '..='~')
            .chain('\u{a1}'..='\u{2ff}')
            .any(|c| !self.items.iter().any(|item| item.matches(c)))
    }

    fn members(&self) -> Option<Vec<char>> {
        let mut members = Vec::new();
        for item in &self.items {
            match *item {
                ClassItem::Char(c) => members.push(c),
                ClassItem::Escape(escape) => members.extend(escape_set(escape)?),
                ClassItem::Range(from, to) => {
                    let ascii: Vec<char> = (from..=to)
                        .take_while(|c| *c <= '~')
                        .filter(|c| *c >= ' ')
                        .collect();
                    if ascii.is_empty() {
                        members.extend((from..=to).take(MAX_RANGE));
                    } else {
                        members.extend(ascii);
                    }
                }
            }
        }
        if self.negated {
            members = printable().filter(|c| !members.contains(c)).collect();
        }
        let mut seen = std::collections::HashSet::new();
        members.retain(|c| seen.insert(*c));
        (!members.is_empty()).then_some(members)
    }
}

struct Piece {
    set: Vec<char>,
    min: u32,
    max: u32,
}

fn parse_sequence(source: &str) -> Option<Vec<Piece>> {
    let body = source.strip_prefix('^').unwrap_or(source);
    let chars: Vec<char> = body.chars().collect();
    let mut pieces = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let set = match chars[index] {
            '[' => {
                let (class, length) = parse_class(&chars[index + 1..])?;
                index += length + 1;
                class.members()?
            }
            '\\' => {
                index += 2;
                escape_set(*chars.get(index - 1)?)?
            }
            '.' => {
                index += 1;
                printable().collect()
            }
            '$' if index + 1 == chars.len() => break,
            '(' | ')' | '|' | '^' | '$' | '*' | '+' | '?' => return None,
            c => {
                index += 1;
                vec![c]
            }
        };
        let (min, max) = match chars.get(index) {
            Some('?') => (0, 1),
            Some('*') => (0, OPEN_REPEAT),
            Some('+') => (1, 1 + OPEN_REPEAT),
            Some('{') => {
                let length = chars[index..].iter().position(|c| *c == '}')?;
                let inner: String = chars[index + 1..index + length].iter().collect();
                index += length;
                match inner.split_once(',') {
                    None => {
                        let count = inner.parse().ok()?;
                        (count, count)
                    }
                    Some((min, "")) => {
                        let min: u32 = min.parse().ok()?;
                        (min, min.saturating_add(OPEN_REPEAT))
                    }
                    Some((min, max)) => (min.parse().ok()?, max.parse().ok()?),
                }
            }
            _ => {
                pieces.push(Piece {
                    set,
                    min: 1,
                    max: 1,
                });
                continue;
            }
        };
        index += 1;
        pieces.push(Piece { set, min, max });
    }
    Some(pieces)
}

pub fn can_expand(source: &str) -> bool {
    parse_sequence(source).is_some()
}

pub fn expand(source: &str) -> Option<String> {
    let parts: Vec<String> = parse_sequence(source)?.iter().map(Piece::expr).collect();
    Some(match parts.as_slice() {
        [] => "''".to_string(),
        [only] => only.clone(),
        _ => format!("[{}].join('')", parts.join(", ")),
    })
}

impl Piece {
    fn expr(&self) -> String {
        let Self { set, min, max } = self;
        let count = if min == max {
            min.to_string()
        } else {
            format!("faker.number.int({{ min: {min}, max: {max} }})")
        };
        if let [only] = set.as_slice() {
            let text = quote(&only.to_string());
            return match (min, max) {
                (1, 1) => text,
                _ => format!("{text}.repeat({count})"),
            };
        }
        let characters = if set.iter().any(|c| *c > '\u{ffff}') {
            let entries: Vec<String> = set.iter().map(|c| quote(&c.to_string())).collect();
            format!("[{}]", entries.join(", "))
        } else {
            quote(&set.iter().collect::<String>())
        };
        let length = if min == max {
            min.to_string()
        } else {
            format!("{{ min: {min}, max: {max} }}")
        };
        format!("faker.string.fromCharacters({characters}, {length})")
    }
}

#[cfg(test)]
mod tests {
    use super::{expand, translate};

    fn translated(pattern: &str) -> (String, String) {
        let translated = translate(pattern).unwrap();
        (translated.source, translated.flags)
    }

    #[test]
    fn translates_what_javascript_or_randexp_cannot_read() {
        for (pattern, source, flags) in [
            (r"^\u{41}{2}$", "^A{2}$", ""),
            (r"\x2e\u0041", r"\.A", ""),
            (r"^(?<y>\d{4})-\k<y>$", r"^(\d{4})-\1$", ""),
            (r"a{2,3}?b+?", "a{2,3}b+", ""),
            ("(?i)abc", "abc", "i"),
            (r"\p{Lu}", r"\p{Lu}", "u"),
            ("(?=a)(?<!b)", "(?=a)(?<!b)", ""),
        ] {
            assert_eq!(
                translated(pattern),
                (source.to_string(), flags.to_string()),
                "{pattern}"
            );
        }
        for pattern in ["a(?i)b", "(?>a)", "a++", "(a", "a)", "[a"] {
            assert!(translate(pattern).is_err(), "{pattern}");
        }
    }

    #[test]
    fn expands_classes_with_counts() {
        assert_eq!(
            expand("^[é-ê]{3}x?$").unwrap(),
            "[faker.string.fromCharacters('éê', 3), 'x'.repeat(faker.number.int({ min: 0, max: 1 }))].join('')"
        );
        assert_eq!(expand("(a)"), None);
    }
}
