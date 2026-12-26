use std::path::{Component, Path};

use schemars::JsonSchema;
use serde::Serialize;

use crate::adapter::{SpecNote, SpecProblem};
use crate::generate::{GenerateReport, name_prefix};
use crate::passes::{OutputPass, absolute};
use crate::write::FileStatus;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reporter {
    Text,
    Json,
}

impl Reporter {
    pub fn parse(value: &str) -> std::result::Result<Self, String> {
        match value {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            other => Err(format!(
                "unknown reporter `{other}` (expected text or json)"
            )),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
struct ReportVersion(u32);

impl JsonSchema for ReportVersion {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "ReportVersion".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({ "const": REPORT_VERSION })
    }
}

const REPORT_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum RunStatus {
    Ok,
    Error,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "File")]
struct JsonFile {
    path: String,
    status: FileStatus,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "Finding")]
struct JsonFinding {
    message: String,
    location: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConfigReport {
    name: Option<String>,
    skipped: bool,
    error: Option<String>,
    files: Vec<JsonFile>,
    problems: Vec<JsonFinding>,
    warnings: Vec<String>,
    notes: Vec<JsonFinding>,
    passes: Vec<OutputPass>,
}

impl ConfigReport {
    pub fn failed(name: Option<&str>, message: &str) -> Self {
        Self {
            name: name.map(str::to_string),
            skipped: false,
            error: Some(format!("{}{message}", name_prefix(name))),
            files: Vec::new(),
            problems: Vec::new(),
            warnings: Vec::new(),
            notes: Vec::new(),
            passes: Vec::new(),
        }
    }

    pub fn json(&self) -> String {
        to_line(self)
    }
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(title = "specmint generate --reporter json")]
struct JsonReport {
    version: ReportVersion,
    status: RunStatus,
    dry_run: bool,
    errors: Vec<String>,
    #[schemars(with = "Vec<ConfigReport>")]
    configs: Vec<serde_json::Value>,
}

pub fn run_json(dry_run: bool, errors: &[String], configs: &[String]) -> String {
    let mut errors = errors.to_vec();
    let configs = configs
        .iter()
        .filter_map(|config| match serde_json::from_str(config) {
            Ok(config) => Some(config),
            Err(e) => {
                errors.push(format!("could not read a config's report: {e}"));
                None
            }
        })
        .collect();
    to_line(&JsonReport {
        version: ReportVersion(REPORT_VERSION),
        status: if errors.is_empty() {
            RunStatus::Ok
        } else {
            RunStatus::Error
        },
        dry_run,
        errors,
        configs,
    })
}

fn relative_to(root: &Path, path: &Path) -> String {
    let path = absolute(path);
    let from: Vec<Component> = root.components().collect();
    let to: Vec<Component> = path.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    if shared == 0 {
        return path.display().to_string();
    }
    std::iter::repeat_n("..".to_string(), from.len() - shared)
        .chain(
            to[shared..]
                .iter()
                .map(|part| part.as_os_str().to_string_lossy().into_owned()),
        )
        .collect::<Vec<_>>()
        .join("/")
}

fn problem_json(problem: &SpecProblem) -> JsonFinding {
    JsonFinding {
        message: problem.message.clone(),
        location: problem.location.clone(),
    }
}

fn note_json(note: &SpecNote) -> JsonFinding {
    JsonFinding {
        message: note.message.clone(),
        location: note.location.clone(),
    }
}

fn to_line<T: Serialize>(report: &T) -> String {
    serde_json::to_string(report).unwrap_or_else(|e| {
        format!(
            r#"{{"version":{REPORT_VERSION},"status":"error","dryRun":false,"errors":["{e}"],"configs":[]}}"#
        )
    })
}

impl GenerateReport {
    pub fn config_report(&self) -> ConfigReport {
        ConfigReport {
            name: self.name.clone(),
            skipped: self.skipped,
            error: self
                .error
                .as_ref()
                .map(|error| format!("{}{error}", name_prefix(self.name.as_deref()))),
            files: self
                .files
                .iter()
                .map(|change| JsonFile {
                    path: relative_to(&self.root, &change.path),
                    status: change.status,
                })
                .collect(),
            problems: self.problems.iter().map(problem_json).collect(),
            warnings: self.warnings.clone(),
            notes: self.notes.iter().map(note_json).collect(),
            passes: self.passes.clone(),
        }
    }

    pub fn change_lines(&self) -> Vec<String> {
        self.files
            .iter()
            .filter(|change| change.status != FileStatus::Unchanged)
            .map(|change| format!("{} {}", change.status.as_str(), change.path.display()))
            .collect()
    }

    pub fn pass_lines(&self) -> Vec<String> {
        self.passes
            .iter()
            .flat_map(|pass| std::iter::once(pass.line(self.dry_run)).chain(pass.output.clone()))
            .collect()
    }

    pub fn dry_run_summary(&self) -> String {
        let count = |status: FileStatus| {
            self.files
                .iter()
                .filter(|change| change.status == status)
                .count()
        };
        format!(
            "specmint: dry run, {} created, {} changed, {} removed, {} unchanged; nothing was written",
            count(FileStatus::Created),
            count(FileStatus::Changed),
            count(FileStatus::Removed),
            count(FileStatus::Unchanged),
        )
    }
}

pub fn report_schema() -> serde_json::Value {
    let mut schema =
        serde_json::to_value(schemars::schema_for!(JsonReport)).unwrap_or(serde_json::Value::Null);
    close_objects(&mut schema);
    schema
}

fn close_objects(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::Object(properties)) = map.get("properties") {
                let required: Vec<serde_json::Value> =
                    properties.keys().cloned().map(Into::into).collect();
                map.insert("required".into(), required.into());
                map.insert("additionalProperties".into(), false.into());
            }
            map.values_mut().for_each(close_objects);
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(close_objects),
        _ => {}
    }
}
