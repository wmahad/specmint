use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fmt::Debug;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Output, Stdio};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tracing::debug;

use crate::config::{OutputConfig, PostGenerateCommand, ToolSetting};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Prettier,
    Biome,
    Oxfmt,
    Bun,
    Eslint,
    Oxlint,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Prettier => "prettier",
            Tool::Biome => "biome",
            Tool::Oxfmt => "oxfmt",
            Tool::Bun => "bun",
            Tool::Eslint => "eslint",
            Tool::Oxlint => "oxlint",
        }
    }

    fn package(self) -> &'static str {
        match self {
            Tool::Biome => "@biomejs/biome",
            other => other.name(),
        }
    }

    fn config_files(self) -> &'static [&'static str] {
        match self {
            Tool::Prettier => &[
                ".prettierrc",
                ".prettierrc.json",
                ".prettierrc.json5",
                ".prettierrc.yaml",
                ".prettierrc.yml",
                ".prettierrc.toml",
                ".prettierrc.js",
                ".prettierrc.cjs",
                ".prettierrc.mjs",
                ".prettierrc.ts",
                ".prettierrc.cts",
                ".prettierrc.mts",
                "prettier.config.js",
                "prettier.config.cjs",
                "prettier.config.mjs",
                "prettier.config.ts",
                "prettier.config.cts",
                "prettier.config.mts",
            ],
            Tool::Biome => &["biome.json", "biome.jsonc"],
            Tool::Oxfmt => &[
                ".oxfmtrc.json",
                ".oxfmtrc.jsonc",
                "oxfmt.config.ts",
                "oxfmt.config.mts",
                "oxfmt.config.cts",
                "oxfmt.config.js",
                "oxfmt.config.mjs",
                "oxfmt.config.cjs",
            ],
            Tool::Oxlint => &[".oxlintrc.json", "oxlint.config.ts"],
            Tool::Eslint => &[
                "eslint.config.js",
                "eslint.config.cjs",
                "eslint.config.mjs",
                "eslint.config.ts",
                "eslint.config.cts",
                "eslint.config.mts",
                ".eslintrc",
                ".eslintrc.js",
                ".eslintrc.cjs",
                ".eslintrc.json",
                ".eslintrc.yaml",
                ".eslintrc.yml",
            ],
            Tool::Bun => &[],
        }
    }

    fn package_json_key(self) -> Option<&'static str> {
        match self {
            Tool::Prettier => Some("prettier"),
            Tool::Eslint => Some("eslintConfig"),
            _ => None,
        }
    }
}

pub trait PassTool: Copy + Debug + Eq + 'static {
    const KIND: PassKind;
    const SETTING: &'static str;
    const ALL: &'static [Self];
    const PREFERENCE: &'static [Self];

    fn tool(self) -> Tool;

    fn args(self, target: &str) -> Vec<String>;

    fn check_args(self) -> Option<&'static [&'static str]>;

    fn name(self) -> &'static str {
        self.tool().name()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Formatter {
    Prettier,
    Biome,
    Oxfmt,
    Bun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Linter {
    Eslint,
    Biome,
    Oxlint,
    Bun,
}

impl PassTool for Formatter {
    const KIND: PassKind = PassKind::Format;
    const SETTING: &'static str = "FormatSetting";
    const ALL: &'static [Self] = &[Self::Prettier, Self::Biome, Self::Oxfmt, Self::Bun];
    const PREFERENCE: &'static [Self] = &[Self::Oxfmt, Self::Biome, Self::Prettier];

    fn tool(self) -> Tool {
        match self {
            Self::Prettier => Tool::Prettier,
            Self::Biome => Tool::Biome,
            Self::Oxfmt => Tool::Oxfmt,
            Self::Bun => Tool::Bun,
        }
    }

    fn args(self, target: &str) -> Vec<String> {
        let args: &[&str] = match self {
            Self::Prettier => &[
                "--ignore-unknown",
                "--write",
                "--ignore-path=.prettierignore",
            ],
            Self::Biome => &[
                "format",
                "--write",
                "--vcs-enabled=false",
                "--no-errors-on-unmatched",
            ],
            Self::Oxfmt => &["--no-ignore=vcs", "--no-error-on-unmatched-pattern"],
            Self::Bun => &["fmt", "--no-script", "--ignore-path=.prettierignore"],
        };
        with_target(args, target)
    }

    fn check_args(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Biome => Some(&["format", "--vcs-enabled=false", "--no-errors-on-unmatched"]),
            Self::Oxfmt => Some(&[
                "--no-ignore=vcs",
                "--no-error-on-unmatched-pattern",
                "--check",
            ]),
            Self::Prettier | Self::Bun => None,
        }
    }
}

impl PassTool for Linter {
    const KIND: PassKind = PassKind::Lint;
    const SETTING: &'static str = "LintSetting";
    const ALL: &'static [Self] = &[Self::Eslint, Self::Biome, Self::Oxlint, Self::Bun];
    const PREFERENCE: &'static [Self] = &[Self::Oxlint, Self::Biome, Self::Eslint];

    fn tool(self) -> Tool {
        match self {
            Self::Eslint => Tool::Eslint,
            Self::Biome => Tool::Biome,
            Self::Oxlint => Tool::Oxlint,
            Self::Bun => Tool::Bun,
        }
    }

    fn args(self, target: &str) -> Vec<String> {
        match self {
            Self::Eslint => vec![
                target.to_string(),
                "--fix".to_string(),
                "--no-error-on-unmatched-pattern".to_string(),
            ],
            Self::Biome => with_target(
                &[
                    "lint",
                    "--fix",
                    "--vcs-enabled=false",
                    "--no-errors-on-unmatched",
                ],
                target,
            ),
            Self::Oxlint => with_target(&["--fix", "--no-ignore"], target),
            Self::Bun => with_target(&["lint", "--fix", "--no-script", "--no-ignore"], target),
        }
    }

    fn check_args(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Biome => Some(&["lint", "--vcs-enabled=false", "--no-errors-on-unmatched"]),
            Self::Eslint => Some(&["--format", "json"]),
            Self::Oxlint | Self::Bun => None,
        }
    }
}

fn with_target(args: &[&str], target: &str) -> Vec<String> {
    args.iter()
        .map(|arg| (*arg).to_string())
        .chain(std::iter::once(target.to_string()))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PassKind {
    Format,
    Lint,
    PostGenerate,
}

impl PassKind {
    pub fn option(self) -> &'static str {
        match self {
            PassKind::Format => "output.format",
            PassKind::Lint => "output.lint",
            PassKind::PostGenerate => "output.postGenerate",
        }
    }

    fn past(self) -> &'static str {
        match self {
            PassKind::Format => "formatted",
            PassKind::Lint => "linted",
            PassKind::PostGenerate => "ran",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum PassStatus {
    Ran,
    Ignored,
    Failed,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct OutputPass {
    pub kind: PassKind,
    pub name: String,
    pub command: Option<String>,
    pub detected: bool,
    pub status: PassStatus,
    pub output: Option<String>,
}

impl OutputPass {
    pub fn line(&self, dry_run: bool) -> String {
        let command = self
            .command
            .as_deref()
            .map(|command| format!(" (`{command}`)"))
            .unwrap_or_default();
        let option = self.kind.option();
        match (self.status, self.kind) {
            (PassStatus::Skipped, _) if dry_run => {
                format!("specmint: dry run, {option} not run{command}")
            }
            (PassStatus::Skipped, _) => format!("specmint: {option} not run{command}"),
            (PassStatus::Failed, _) => format!("specmint: {option} failed{command}"),
            (PassStatus::Ignored, _) => {
                format!(
                    "specmint: {} ran but skipped every generated file",
                    self.name
                )
            }
            (PassStatus::Ran, PassKind::PostGenerate) => {
                format!("specmint: ran {}", self.name)
            }
            (PassStatus::Ran, kind) => format!(
                "specmint: {} with {}{}",
                kind.past(),
                self.name,
                if self.detected { " (auto)" } else { "" }
            ),
        }
    }
}

pub(crate) fn absolute(path: &Path) -> PathBuf {
    let path = if path.as_os_str().is_empty() {
        Path::new(".")
    } else {
        path
    };
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    if !absolute
        .components()
        .any(|part| part == Component::ParentDir)
    {
        return absolute;
    }
    for existing in absolute.ancestors() {
        if let (Ok(real), Ok(rest)) = (existing.canonicalize(), absolute.strip_prefix(existing)) {
            return real.join(rest);
        }
    }
    absolute
}

fn relative_target(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(relative) if relative.as_os_str().is_empty() => ".".to_string(),
        Ok(relative) => relative.display().to_string(),
        Err(_) => path.display().to_string(),
    }
}

struct Project {
    root: PathBuf,
    bins: Vec<PathBuf>,
}

impl Project {
    fn new(root: &Path) -> Self {
        let root = absolute(root);
        let bins = root
            .ancestors()
            .map(|dir| dir.join("node_modules").join(".bin"))
            .filter(|dir| dir.is_dir())
            .collect();
        Self { root, bins }
    }

    fn target(&self, path: &Path) -> String {
        relative_target(&self.root, &absolute(path))
    }

    fn target_of_real(&self, path: &Path) -> String {
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        relative_target(&real(&self.root), &real(path))
    }

    fn search_path(&self) -> OsString {
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs = self.bins.clone();
        dirs.extend(std::env::split_paths(&inherited));
        std::env::join_paths(dirs).unwrap_or(inherited)
    }

    fn find_program(&self, name: &str) -> Option<PathBuf> {
        let candidates: Vec<String> = if cfg!(windows) {
            [".cmd", ".exe", ".bat", ""]
                .iter()
                .map(|ext| format!("{name}{ext}"))
                .collect()
        } else {
            vec![name.to_string()]
        };
        let path = self.search_path();
        std::env::split_paths(&path)
            .flat_map(|dir| candidates.iter().map(move |file| dir.join(file)))
            .find(|candidate| candidate.is_file())
            .map(|candidate| absolute(&candidate))
    }

    fn config_dirs(&self) -> Vec<&Path> {
        let mut dirs = Vec::new();
        for dir in self.root.ancestors() {
            dirs.push(dir);
            if dir.join(".git").exists() {
                break;
            }
        }
        dirs
    }

    fn uses(&self, tool: Tool) -> bool {
        self.config_dirs().into_iter().any(|dir| {
            tool.config_files()
                .iter()
                .any(|file| dir.join(file).is_file())
                || package_json_mentions(&dir.join("package.json"), tool)
        })
    }

    fn capture(&self, mut command: Command, shown: &str) -> Result<Output, String> {
        debug!(command = shown, cwd = %self.root.display(), "running");
        command
            .current_dir(&self.root)
            .env("PATH", self.search_path())
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("could not run `{shown}`: {e}"))
    }

    fn run(&self, command: Command, shown: &str) -> Result<Output, String> {
        let output = self.capture(command, shown)?;
        if output.status.success() {
            return Ok(output);
        }
        let status = match output.status.code() {
            Some(code) => format!("exited with code {code}"),
            None => "was stopped by a signal".to_string(),
        };
        let mut text = String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_string();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !stderr.trim().is_empty() {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(stderr.trim_end());
        }
        let body = if text.is_empty() {
            String::new()
        } else {
            format!(":\n{text}")
        };
        Err(format!("`{shown}` {status}{body}"))
    }
}

fn package_json_mentions(path: &Path, tool: Tool) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return false;
    };
    let declared = [
        "dependencies",
        "devDependencies",
        "peerDependencies",
        "optionalDependencies",
    ]
    .iter()
    .any(|section| {
        json.get(section)
            .and_then(|deps| deps.get(tool.package()))
            .is_some()
    });
    declared
        || tool
            .package_json_key()
            .is_some_and(|key| json.get(key).is_some())
}

#[cfg(unix)]
fn shell(command: &str) -> Command {
    let mut shell = Command::new("/bin/sh");
    shell.arg("-c").arg(command);
    shell
}

#[cfg(windows)]
fn shell(command: &str) -> Command {
    use std::os::windows::process::CommandExt;

    let mut shell =
        Command::new(std::env::var_os("COMSPEC").unwrap_or_else(|| OsString::from("cmd.exe")));
    shell.raw_arg(format!("/S /C \"{command}\""));
    shell
}

#[derive(Debug, Clone, Copy)]
enum AnyTool {
    Formatter(Formatter),
    Linter(Linter),
}

impl AnyTool {
    fn name(self) -> &'static str {
        match self {
            Self::Formatter(tool) => tool.name(),
            Self::Linter(tool) => tool.name(),
        }
    }

    fn args(self, target: &str) -> Vec<String> {
        match self {
            Self::Formatter(tool) => tool.args(target),
            Self::Linter(tool) => tool.args(target),
        }
    }

    fn check_args(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Formatter(tool) => tool.check_args(),
            Self::Linter(tool) => tool.check_args(),
        }
    }
}

enum Choice {
    Found {
        tool: AnyTool,
        program: PathBuf,
        detected: bool,
    },
    Missing {
        name: &'static str,
        message: String,
    },
    Undetected,
}

struct ToolPass {
    kind: PassKind,
    choice: Choice,
}

impl ToolPass {
    fn unrun(&self, status: PassStatus) -> OutputPass {
        let (name, detected) = match &self.choice {
            Choice::Found { tool, detected, .. } => (tool.name(), *detected),
            Choice::Missing { name, .. } => (*name, false),
            Choice::Undetected => ("auto", false),
        };
        OutputPass {
            kind: self.kind,
            name: name.to_string(),
            command: None,
            detected,
            status,
            output: None,
        }
    }
}

fn command_pass(entry: &PostGenerateCommand, status: PassStatus) -> OutputPass {
    OutputPass {
        kind: PassKind::PostGenerate,
        name: entry.label().to_string(),
        command: Some(entry.command().to_string()),
        detected: false,
        status,
        output: None,
    }
}

pub struct OutputPasses {
    project: Project,
    output: PathBuf,
    tools: Vec<ToolPass>,
    commands: Vec<PostGenerateCommand>,
}

#[derive(Debug, Default)]
pub struct PassOutcome {
    pub passes: Vec<OutputPass>,
    pub ignored_files: bool,
    pub failure: Option<String>,
}

impl OutputPasses {
    pub fn resolve(output: &OutputConfig, root: &Path, warnings: &mut Vec<String>) -> Self {
        let project = Project::new(root);
        let tools = [
            resolve_tool(&project, output.format, AnyTool::Formatter, warnings),
            resolve_tool(&project, output.lint, AnyTool::Linter, warnings),
        ]
        .into_iter()
        .flatten()
        .collect();
        Self {
            project,
            output: output.path.clone(),
            tools,
            commands: output.post_generate.clone(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty() && self.commands.is_empty()
    }

    pub fn resolved_tools(&self) -> String {
        self.tools
            .iter()
            .map(|pass| {
                let found = match &pass.choice {
                    Choice::Found { tool, .. } => tool.name(),
                    Choice::Missing { .. } => "missing",
                    Choice::Undetected => "undetected",
                };
                format!("{}={found}", pass.kind.option())
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn missing(&self) -> impl Iterator<Item = &str> {
        self.tools.iter().filter_map(|pass| match &pass.choice {
            Choice::Missing { message, .. } => Some(message.as_str()),
            _ => None,
        })
    }

    pub fn unrun(&self) -> Vec<OutputPass> {
        let tools = self
            .tools
            .iter()
            .map(|pass| pass.unrun(PassStatus::Skipped));
        let commands = self
            .commands
            .iter()
            .map(|entry| command_pass(entry, PassStatus::Skipped));
        tools.chain(commands).collect()
    }

    pub fn run(&self, generated: &[PathBuf], warnings: &mut Vec<String>) -> PassOutcome {
        let mut outcome = PassOutcome::default();
        for pass in &self.tools {
            if outcome.failure.is_some() {
                outcome.passes.push(pass.unrun(PassStatus::Skipped));
                continue;
            }
            self.run_tool(pass, generated, warnings, &mut outcome);
        }
        for entry in &self.commands {
            if outcome.failure.is_some() {
                outcome
                    .passes
                    .push(command_pass(entry, PassStatus::Skipped));
                continue;
            }
            let done = match self.run_command(entry) {
                Ok(output) => OutputPass {
                    output: printed(PassKind::PostGenerate, &output),
                    ..command_pass(entry, PassStatus::Ran)
                },
                Err(message) => {
                    outcome.failure =
                        Some(format!("{}: {message}", PassKind::PostGenerate.option()));
                    command_pass(entry, PassStatus::Failed)
                }
            };
            outcome.passes.push(done);
        }
        self.warn_undetectable(&outcome.passes, warnings);
        outcome
    }

    fn warn_undetectable(&self, passes: &[OutputPass], warnings: &mut Vec<String>) {
        let bun: Vec<&str> = passes
            .iter()
            .filter(|pass| {
                pass.kind != PassKind::PostGenerate
                    && pass.status == PassStatus::Ran
                    && pass.name == Tool::Bun.name()
            })
            .map(|pass| pass.kind.option())
            .collect();
        if !bun.is_empty() {
            warnings.push(format!(
                "specmint cannot detect which generated files bun skips, so {} may have left some as written",
                bun.join(" and ")
            ));
        }
    }

    fn run_command(&self, entry: &PostGenerateCommand) -> Result<Output, String> {
        let command = entry.command();
        if command.trim().is_empty() {
            return Err("a command is empty".to_string());
        }
        self.project.run(shell(command), command)
    }

    fn run_tool(
        &self,
        pass: &ToolPass,
        generated: &[PathBuf],
        warnings: &mut Vec<String>,
        outcome: &mut PassOutcome,
    ) {
        let option = pass.kind.option();
        let (tool, program, detected) = match &pass.choice {
            Choice::Found {
                tool,
                program,
                detected,
            } => (*tool, program, *detected),
            Choice::Missing { message, .. } => {
                outcome.failure = Some(message.clone());
                outcome.passes.push(pass.unrun(PassStatus::Failed));
                return;
            }
            Choice::Undetected => {
                outcome.passes.push(pass.unrun(PassStatus::Skipped));
                return;
            }
        };
        let args = tool.args(&self.project.target(&self.output));
        let shown = std::iter::once(tool.name())
            .chain(args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ");
        let mut command = Command::new(program);
        command.args(&args);
        let mut done = OutputPass {
            command: Some(shown.clone()),
            ..pass.unrun(PassStatus::Ran)
        };
        done.detected = detected;
        match self.project.run(command, &shown) {
            Ok(output) => {
                done.output = printed(pass.kind, &output);
                let coverage = self.coverage(tool, program, &output, generated);
                let skipped = coverage.warn(option, tool.name(), generated.len(), warnings);
                if skipped > 0 {
                    outcome.ignored_files = true;
                    if skipped == generated.len() {
                        done.status = PassStatus::Ignored;
                    }
                }
            }
            Err(message) => {
                outcome.failure = Some(format!("{option}: {message}"));
                done.status = PassStatus::Failed;
            }
        }
        outcome.passes.push(done);
    }

    fn coverage(
        &self,
        tool: AnyTool,
        program: &Path,
        output: &Output,
        generated: &[PathBuf],
    ) -> Coverage {
        if matches!(tool, AnyTool::Formatter(Formatter::Prettier)) {
            return prettier_coverage(&self.project, output, generated);
        }
        let Some(check) = tool.check_args() else {
            return Coverage::Full;
        };
        let targets: Vec<String> = generated
            .iter()
            .map(|file| self.project.target(file))
            .collect();
        let mut processed = 0;
        let mut ignored = Vec::new();
        let by_name = matches!(tool, AnyTool::Linter(Linter::Eslint));
        for chunk in chunks(&targets, COMMAND_LINE_BUDGET) {
            let mut command = Command::new(program);
            command.args(check).args(chunk);
            let shown = format!("{} {}", tool.name(), check.join(" "));
            let Ok(output) = self.project.capture(command, &shown) else {
                return Coverage::Unknown;
            };
            if by_name {
                let Some(files) = eslint_ignored(&self.project, &output) else {
                    return Coverage::Unknown;
                };
                ignored.extend(files);
            } else {
                let Some(count) = processed_count(&text_of(&output)) else {
                    return Coverage::Unknown;
                };
                processed += count.min(chunk.len());
            }
        }
        if by_name {
            ignored.sort_by_key(|file| targets.iter().position(|target| target == file));
            return named_coverage(ignored);
        }
        match targets.len().saturating_sub(processed) {
            0 => Coverage::Full,
            count => Coverage::Skipped {
                count,
                files: Vec::new(),
            },
        }
    }
}

const COMMAND_LINE_BUDGET: usize = 6000;

#[derive(Debug, PartialEq, Eq)]
enum Coverage {
    Full,
    Unknown,
    Skipped { count: usize, files: Vec<String> },
}

impl Coverage {
    fn warn(self, option: &str, tool: &str, total: usize, warnings: &mut Vec<String>) -> usize {
        match self {
            Coverage::Full => 0,
            Coverage::Unknown => {
                warnings.push(format!(
                    "{option}: could not tell from the output of {tool} whether it processed every generated file"
                ));
                0
            }
            Coverage::Skipped { count, files } => {
                let files = if files.is_empty() {
                    String::new()
                } else {
                    format!(": {}", files.join(", "))
                };
                warnings.push(format!(
                    "{option}: {tool} skipped {count} of {total} generated files, \
                     which are left as written (check its ignore settings){files}"
                ));
                count
            }
        }
    }
}

fn prettier_coverage(project: &Project, output: &Output, generated: &[PathBuf]) -> Coverage {
    let listed: BTreeSet<PathBuf> = strip_ansi(&String::from_utf8_lossy(&output.stdout))
        .lines()
        .filter_map(|line| {
            let line = line
                .trim_end()
                .trim_end_matches(" (unchanged)")
                .trim_end_matches(" (cached)");
            let (file, time) = line.rsplit_once(' ')?;
            time.ends_with("ms")
                .then(|| absolute(&project.root.join(file)))
        })
        .collect();
    let files: Vec<String> = generated
        .iter()
        .filter(|file| !listed.contains(&absolute(file)))
        .map(|file| project.target(file))
        .collect();
    named_coverage(files)
}

fn named_coverage(files: Vec<String>) -> Coverage {
    if files.is_empty() {
        Coverage::Full
    } else {
        Coverage::Skipped {
            count: files.len(),
            files,
        }
    }
}

fn eslint_ignored(project: &Project, output: &Output) -> Option<Vec<String>> {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let results: Vec<EslintResult> = serde_json::from_str(stdout.trim()).ok()?;
    Some(
        results
            .into_iter()
            .filter(|result| {
                result
                    .messages
                    .iter()
                    .any(|message| message.message.starts_with("File ignored"))
            })
            .map(|result| project.target_of_real(&result.file_path))
            .collect(),
    )
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EslintResult {
    file_path: PathBuf,
    messages: Vec<EslintMessage>,
}

#[derive(Deserialize)]
struct EslintMessage {
    message: String,
}

fn printed(kind: PassKind, output: &Output) -> Option<String> {
    let text = match kind {
        PassKind::Format => strip_ansi(&String::from_utf8_lossy(&output.stderr)),
        PassKind::Lint | PassKind::PostGenerate => text_of(output),
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn chunks(targets: &[String], budget: usize) -> Vec<&[String]> {
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut length = 0;
    for (index, target) in targets.iter().enumerate() {
        if index > start && length + target.len() >= budget {
            chunks.push(&targets[start..index]);
            start = index;
            length = 0;
        }
        length += target.len() + 1;
    }
    if start < targets.len() {
        chunks.push(&targets[start..]);
    }
    chunks
}

fn text_of(output: &Output) -> String {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    strip_ansi(
        &[stdout.trim_end(), stderr.trim_end()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn strip_ansi(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            plain.push(c);
            continue;
        }
        for c in chars.by_ref() {
            if c.is_ascii_alphabetic() {
                break;
            }
        }
    }
    plain
}

fn processed_count(text: &str) -> Option<usize> {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(3).find_map(|window| match window {
        ["Checked" | "on", count, unit] if unit.starts_with("file") => count.parse().ok(),
        _ => None,
    })
}

fn resolve_tool<T: PassTool>(
    project: &Project,
    setting: ToolSetting<T>,
    wrap: fn(T) -> AnyTool,
    warnings: &mut Vec<String>,
) -> Option<ToolPass> {
    let option = T::KIND.option();
    let choice = match setting {
        ToolSetting::Off => return None,
        ToolSetting::Use(tool) => match project.find_program(tool.name()) {
            Some(program) => Choice::Found {
                tool: wrap(tool),
                program,
                detected: false,
            },
            None => Choice::Missing {
                name: tool.name(),
                message: format!(
                    "{option}: {name} is not installed: there is no node_modules/.bin/{name} in {} or a folder above it, and none on the PATH",
                    project.root.display(),
                    name = tool.name(),
                ),
            },
        },
        ToolSetting::Auto => match detect::<T>(project, warnings) {
            Some((tool, program)) => Choice::Found {
                tool: wrap(tool),
                program,
                detected: true,
            },
            None => Choice::Undetected,
        },
    };
    Some(ToolPass {
        kind: T::KIND,
        choice,
    })
}

fn detect<T: PassTool>(project: &Project, warnings: &mut Vec<String>) -> Option<(T, PathBuf)> {
    let option = T::KIND.option();
    let mut missing = Vec::new();
    for tool in T::PREFERENCE {
        if !project.uses(tool.tool()) {
            continue;
        }
        match project.find_program(tool.name()) {
            Some(program) => {
                if !missing.is_empty() {
                    warnings.push(format!(
                        "{option} is \"auto\" and the project uses {}, but no node_modules/.bin or PATH has it, so {} is used instead",
                        missing.join(", "),
                        tool.name()
                    ));
                }
                return Some((*tool, program));
            }
            None => missing.push(tool.name()),
        }
    }
    let names: Vec<&str> = T::PREFERENCE.iter().map(|tool| tool.name()).collect();
    let past = T::KIND.past();
    let warning = if missing.is_empty() {
        format!(
            "{option} is \"auto\" but the project uses none of {} (no config file or package.json dependency from {} up), so the files are not {past}",
            names.join(", "),
            project.root.display()
        )
    } else {
        format!(
            "{option} is \"auto\" and the project uses {}, but no node_modules/.bin or PATH has it, so the files are not {past}; install the project's dependencies",
            missing.join(", ")
        )
    };
    warnings.push(warning);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_arguments_follow_kubb_and_never_read_gitignore() {
        assert_eq!(
            Formatter::Prettier.args("gen"),
            [
                "--ignore-unknown",
                "--write",
                "--ignore-path=.prettierignore",
                "gen"
            ]
        );
        assert_eq!(
            Formatter::Biome.args("gen"),
            [
                "format",
                "--write",
                "--vcs-enabled=false",
                "--no-errors-on-unmatched",
                "gen"
            ]
        );
        assert_eq!(
            Formatter::Oxfmt.args("gen"),
            ["--no-ignore=vcs", "--no-error-on-unmatched-pattern", "gen"]
        );
        assert_eq!(
            Formatter::Bun.args("gen"),
            ["fmt", "--no-script", "--ignore-path=.prettierignore", "gen"]
        );
        assert_eq!(
            Linter::Eslint.args("gen"),
            ["gen", "--fix", "--no-error-on-unmatched-pattern"]
        );
        assert_eq!(
            Linter::Biome.args("gen"),
            [
                "lint",
                "--fix",
                "--vcs-enabled=false",
                "--no-errors-on-unmatched",
                "gen"
            ]
        );
        assert_eq!(Linter::Oxlint.args("gen"), ["--fix", "--no-ignore", "gen"]);
        assert_eq!(
            Linter::Bun.args("gen"),
            ["lint", "--fix", "--no-script", "--no-ignore", "gen"]
        );
    }

    #[test]
    fn processed_counts_are_read_from_biome_and_oxfmt() {
        assert_eq!(
            processed_count("Checked 1 file in 3ms. No fixes applied."),
            Some(1)
        );
        assert_eq!(
            processed_count("Finished in 5ms on 3 files using 8 threads."),
            Some(3)
        );
        assert_eq!(processed_count("done"), None);
    }

    #[test]
    fn long_file_lists_are_split_to_fit_a_command_line() {
        let targets: Vec<String> = ["aaaa", "bbbb", "cccc"].map(String::from).to_vec();
        assert_eq!(chunks(&targets, 10), [&targets[..2], &targets[2..]]);
        assert_eq!(chunks(&targets, 1).len(), 3);
        assert!(chunks(&[], 10).is_empty());
    }
}
