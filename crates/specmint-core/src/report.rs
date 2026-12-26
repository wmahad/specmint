use schemars::JsonSchema;
use serde::Serialize;

use crate::adapter::{SpecNote, SpecProblem};
use crate::generate::GenerateReport;
use crate::passes::{Pass, Step, StepStatus};
use crate::write::{FileChange, FileStatus};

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

#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "FileStatus")]
enum JsonFileStatus {
    Created,
    Changed,
    Unchanged,
    Removed,
}

#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "StepKind")]
enum JsonStepKind {
    Format,
    Lint,
    PostGenerate,
}

#[derive(Debug, Clone, Copy, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "StepStatus")]
enum JsonStepStatus {
    Ran,
    Skipped,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(rename = "File")]
struct JsonFile {
    path: String,
    status: JsonFileStatus,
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
#[schemars(rename = "Step")]
struct JsonStep {
    kind: JsonStepKind,
    name: String,
    command: Option<String>,
    detected: bool,
    status: JsonStepStatus,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(title = "specmint generate --reporter json")]
struct JsonReport {
    version: ReportVersion,
    status: RunStatus,
    dry_run: bool,
    skipped: bool,
    error: Option<String>,
    files: Vec<JsonFile>,
    problems: Vec<JsonFinding>,
    warnings: Vec<String>,
    notes: Vec<JsonFinding>,
    steps: Vec<JsonStep>,
}

fn file_json(change: &FileChange) -> JsonFile {
    JsonFile {
        path: change.path.display().to_string(),
        status: match change.status {
            FileStatus::Created => JsonFileStatus::Created,
            FileStatus::Changed => JsonFileStatus::Changed,
            FileStatus::Unchanged => JsonFileStatus::Unchanged,
            FileStatus::Removed => JsonFileStatus::Removed,
        },
    }
}

fn step_json(step: &Step) -> JsonStep {
    JsonStep {
        kind: match step.pass {
            Pass::Format => JsonStepKind::Format,
            Pass::Lint => JsonStepKind::Lint,
            Pass::PostGenerate => JsonStepKind::PostGenerate,
        },
        name: step.name.clone(),
        command: step.command.clone(),
        detected: step.detected,
        status: match step.status {
            StepStatus::Ran => JsonStepStatus::Ran,
            StepStatus::Skipped => JsonStepStatus::Skipped,
        },
    }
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

fn to_line(report: &JsonReport) -> String {
    serde_json::to_string(report).unwrap_or_else(|e| {
        format!(r#"{{"version":{REPORT_VERSION},"status":"error","error":"{e}"}}"#)
    })
}

impl GenerateReport {
    pub fn json(&self) -> String {
        to_line(&JsonReport {
            version: ReportVersion(REPORT_VERSION),
            status: RunStatus::Ok,
            dry_run: self.dry_run,
            skipped: self.skipped,
            error: None,
            files: self.files.iter().map(file_json).collect(),
            problems: self.problems.iter().map(problem_json).collect(),
            warnings: self.warnings.clone(),
            notes: self.notes.iter().map(note_json).collect(),
            steps: self.steps.iter().map(step_json).collect(),
        })
    }

    pub fn plan_lines(&self) -> Vec<String> {
        self.files
            .iter()
            .filter(|change| change.status != FileStatus::Unchanged)
            .map(|change| format!("{} {}", change.status.as_str(), change.path.display()))
            .collect()
    }

    pub fn step_lines(&self) -> Vec<String> {
        self.steps.iter().map(Step::line).collect()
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

pub fn error_json(message: &str, dry_run: bool) -> String {
    to_line(&JsonReport {
        version: ReportVersion(REPORT_VERSION),
        status: RunStatus::Error,
        dry_run,
        skipped: false,
        error: Some(message.to_string()),
        files: Vec::new(),
        problems: Vec::new(),
        warnings: Vec::new(),
        notes: Vec::new(),
        steps: Vec::new(),
    })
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
