use std::fmt;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::error::{Error, Result};

const INLINE_SOURCE_NAME: &str = "text content";

#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    Path(PathBuf),
    Url(String),
    Git(GitInput),
    Inline(String),
    Object(Map<String, Value>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitInput {
    pub repo: String,
    pub git_ref: Option<String>,
    pub path: String,
}

impl Input {
    pub fn parse(text: &str) -> Result<Self> {
        if text.trim().is_empty() {
            return Err(Error::config("input must not be empty"));
        }
        let start = text.trim_start();
        if start.starts_with(['{', '[']) || text.contains('\n') || opens_with_version_key(start) {
            return Ok(Self::Inline(text.to_owned()));
        }
        let text = text.trim();
        if has_prefix_ignore_case(text, "git+") {
            return GitInput::parse(text).map(Self::Git);
        }
        if is_http_url(text) {
            return Ok(Self::Url(text.to_owned()));
        }
        Ok(Self::Path(PathBuf::from(text)))
    }

    pub fn is_remote(&self) -> bool {
        matches!(self, Self::Url(_) | Self::Git(_))
    }

    pub fn source_name(&self) -> String {
        let name = match self {
            Self::Path(path) => path.to_string_lossy().into_owned(),
            Self::Url(url) => url.split(['?', '#']).next().unwrap_or(url).to_owned(),
            Self::Git(git) => git.path.clone(),
            Self::Inline(_) | Self::Object(_) => return INLINE_SOURCE_NAME.to_owned(),
        };
        let name = name.trim_end_matches(['/', '\\']);
        name.rsplit(['/', '\\']).next().unwrap_or(name).to_string()
    }
}

impl fmt::Display for Input {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Path(path) => write!(f, "{}", path.display()),
            Self::Url(url) => f.write_str(url),
            Self::Git(git) => write!(f, "{git}"),
            Self::Inline(_) => f.write_str("the inline spec"),
            Self::Object(_) => f.write_str("the spec object"),
        }
    }
}

fn is_http_url(value: &str) -> bool {
    has_prefix_ignore_case(value, "http://") || has_prefix_ignore_case(value, "https://")
}

fn has_prefix_ignore_case(value: &str, prefix: &str) -> bool {
    value
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

fn opens_with_version_key(text: &str) -> bool {
    ["openapi", "swagger"].iter().any(|key| {
        has_prefix_ignore_case(text, key) && text[key.len()..].trim_start().starts_with(':')
    })
}

impl GitInput {
    pub fn parse(text: &str) -> Result<Self> {
        let rest = &text["git+".len()..];
        let (repo, fragment) = rest.split_once('#').unwrap_or((rest, ""));
        let (git_ref, path) = match fragment.split_once(':') {
            Some((git_ref, path)) => (Some(git_ref), path),
            None => (None, fragment),
        };
        let path = path.trim_start_matches("./").trim_start_matches('/');
        let malformed = |what: &str| {
            Error::config(format!(
                "the git input for {} {what}: write it as git+<repo>#<ref>:<path>",
                redact(repo)
            ))
        };
        if repo.is_empty() {
            return Err(malformed("has no repository"));
        }
        if path.is_empty() {
            return Err(malformed("has no spec path after `#`"));
        }
        if git_ref == Some("") {
            return Err(malformed("has an empty ref before `:`"));
        }
        if repo.starts_with('-') || git_ref.is_some_and(|r| r.starts_with('-')) {
            return Err(malformed("starts its repository or ref with `-`"));
        }
        if path.split('/').any(|part| part == "..") {
            return Err(malformed("points outside the repository"));
        }
        Ok(Self {
            repo: repo.to_owned(),
            git_ref: git_ref.map(str::to_owned),
            path: path.to_owned(),
        })
    }

    pub fn wanted_ref(&self) -> &str {
        self.git_ref.as_deref().unwrap_or("HEAD")
    }

    pub fn pins_a_commit(&self) -> bool {
        self.git_ref.as_deref().is_some_and(|r| {
            (r.len() == 40 || r.len() == 64) && r.bytes().all(|b| b.is_ascii_hexdigit())
        })
    }

    pub fn redacted_repo(&self) -> String {
        redact(&self.repo)
    }
}

impl fmt::Display for GitInput {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "git+{}#", self.redacted_repo())?;
        if let Some(git_ref) = &self.git_ref {
            write!(f, "{git_ref}:")?;
        }
        f.write_str(&self.path)
    }
}

pub(crate) fn redact(repo: &str) -> String {
    match reqwest::Url::parse(repo) {
        Ok(mut url)
            if url.has_host() && (!url.username().is_empty() || url.password().is_some()) =>
        {
            let _ = url.set_username("");
            let _ = url.set_password(None);
            url.to_string()
        }
        _ => repo.to_owned(),
    }
}

impl<'de> Deserialize<'de> for Input {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        match Value::deserialize(deserializer)? {
            Value::String(text) => Input::parse(&text).map_err(|e| match e {
                Error::Config(message) => serde::de::Error::custom(message),
                other => serde::de::Error::custom(other),
            }),
            Value::Object(spec) => Ok(Self::Object(spec)),
            other => Err(serde::de::Error::custom(format!(
                "input: expected a file path, URL, git+ URL, inline spec or spec object, got {other}"
            ))),
        }
    }
}

impl JsonSchema for Input {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Input".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "anyOf": [
                { "type": "string" },
                { "type": "object", "additionalProperties": true }
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(text: &str) -> GitInput {
        match Input::parse(text).unwrap() {
            Input::Git(git) => git,
            other => panic!("{text} is not a git input: {other:?}"),
        }
    }

    #[test]
    fn strings_are_classified_as_kubb_classifies_them() {
        let cases = [
            ("./petstore.yaml", "path"),
            ("specs/openapi.json", "path"),
            ("https://example.com/openapi.json", "url"),
            ("HTTP://example.com/openapi.json", "url"),
            (
                "git+https://github.com/org/api.git#v2:specs/openapi.yaml",
                "git",
            ),
            ("{\"openapi\":\"3.0.3\"}", "inline"),
            ("  [1]", "inline"),
            ("openapi: 3.0.3", "inline"),
            ("swagger : \"2.0\"", "inline"),
            ("info:\n  title: t\n", "inline"),
            ("openapi.yaml", "path"),
        ];
        for (text, kind) in cases {
            let got = match Input::parse(text).unwrap() {
                Input::Path(_) => "path",
                Input::Url(_) => "url",
                Input::Git(_) => "git",
                Input::Inline(_) => "inline",
                Input::Object(_) => "object",
            };
            assert_eq!(got, kind, "{text}");
        }
    }

    #[test]
    fn an_inline_spec_keeps_its_text_exactly() {
        let text = "  openapi: 3.0.3\ninfo: {}\n";
        assert_eq!(Input::parse(text).unwrap(), Input::Inline(text.into()));
    }

    #[test]
    fn a_git_input_splits_into_repo_ref_and_path() {
        assert_eq!(
            git("git+https://github.com/org/api.git#v2:specs/openapi.yaml"),
            GitInput {
                repo: "https://github.com/org/api.git".into(),
                git_ref: Some("v2".into()),
                path: "specs/openapi.yaml".into(),
            }
        );
        assert_eq!(
            git("git+ssh://git@host/org/api.git#openapi.yaml"),
            GitInput {
                repo: "ssh://git@host/org/api.git".into(),
                git_ref: None,
                path: "openapi.yaml".into(),
            }
        );
        assert_eq!(git("git+file:///repo#main:./a/b.json").path, "a/b.json");
    }

    #[test]
    fn a_full_commit_sha_pins_the_spec() {
        let sha = "c8e90dfa4ccf8054db1539f7a104c5ccfb1913c3";
        assert!(git(&format!("git+https://h/r#{sha}:a.yaml")).pins_a_commit());
        assert!(!git("git+https://h/r#main:a.yaml").pins_a_commit());
        assert!(!git("git+https://h/r#c8e90df:a.yaml").pins_a_commit());
        assert!(!git("git+https://h/r#a.yaml").pins_a_commit());
    }

    #[test]
    fn a_malformed_git_input_is_a_config_error() {
        for text in [
            "git+#main:a.yaml",
            "git+https://h/r",
            "git+https://h/r#main:",
            "git+https://h/r#:a.yaml",
            "git+-upload-pack=x#a.yaml",
            "git+https://h/r#main:../secret.yaml",
        ] {
            let err = Input::parse(text).unwrap_err().to_string();
            assert!(err.contains("git+<repo>#<ref>:<path>"), "{text}: {err}");
        }
    }

    #[test]
    fn a_git_input_prints_without_credentials() {
        let input = Input::parse("git+https://user:token@github.com/org/api.git#main:a.yaml");
        let shown = input.unwrap().to_string();
        assert_eq!(shown, "git+https://github.com/org/api.git#main:a.yaml");
        assert!(!shown.contains("token"));
    }

    #[test]
    fn a_config_input_is_a_string_or_an_object() {
        let object: Input =
            serde_json::from_value(serde_json::json!({ "openapi": "3.0.3" })).unwrap();
        assert!(matches!(object, Input::Object(_)));
        let err = serde_json::from_value::<Input>(serde_json::json!(3)).unwrap_err();
        assert!(err.to_string().contains("spec object"), "{err}");
        let err = serde_json::from_value::<Input>(serde_json::json!(" ")).unwrap_err();
        assert_eq!(err.to_string(), "input must not be empty");
    }
}
