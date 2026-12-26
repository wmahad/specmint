use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tracing::debug;

use crate::config::{OutputConfig, PostGenerateCommand, ToolSetting};
use crate::error::{Error, Result};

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
    pub const FORMATTERS: &'static [Tool] = &[Tool::Prettier, Tool::Biome, Tool::Oxfmt, Tool::Bun];
    pub const LINTERS: &'static [Tool] = &[Tool::Eslint, Tool::Biome, Tool::Oxlint, Tool::Bun];
    pub const FORMAT_PREFERENCE: &'static [Tool] = &[Tool::Oxfmt, Tool::Biome, Tool::Prettier];
    pub const LINT_PREFERENCE: &'static [Tool] = &[Tool::Oxlint, Tool::Biome, Tool::Eslint];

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

    pub fn format_args(self, target: &str) -> Vec<String> {
        let args: &[&str] = match self {
            Tool::Prettier => &["--ignore-unknown", "--write"],
            Tool::Biome => &["format", "--write"],
            Tool::Bun => &["fmt", "--no-script", "--ignore-path=.prettierignore"],
            Tool::Oxfmt | Tool::Eslint | Tool::Oxlint => &[],
        };
        with_target(args, target)
    }

    pub fn lint_args(self, target: &str) -> Vec<String> {
        match self {
            Tool::Eslint => vec![target.to_string(), "--fix".to_string()],
            Tool::Biome => with_target(&["lint", "--fix"], target),
            Tool::Oxlint => with_target(&["--fix", "--no-ignore"], target),
            Tool::Bun => with_target(&["lint", "--fix", "--no-script", "--no-ignore"], target),
            Tool::Prettier | Tool::Oxfmt => Vec::new(),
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

fn with_target(args: &[&str], target: &str) -> Vec<String> {
    args.iter()
        .map(|arg| (*arg).to_string())
        .chain(std::iter::once(target.to_string()))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    Format,
    Lint,
    PostGenerate,
}

impl Pass {
    pub fn option(self) -> &'static str {
        match self {
            Pass::Format => "output.format",
            Pass::Lint => "output.lint",
            Pass::PostGenerate => "output.postGenerate",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Pass::Format => "format",
            Pass::Lint => "lint",
            Pass::PostGenerate => "postGenerate",
        }
    }

    fn preference(self) -> &'static [Tool] {
        match self {
            Pass::Format => Tool::FORMAT_PREFERENCE,
            Pass::Lint => Tool::LINT_PREFERENCE,
            Pass::PostGenerate => &[],
        }
    }

    fn args(self, tool: Tool, target: &str) -> Vec<String> {
        match self {
            Pass::Format => tool.format_args(target),
            Pass::Lint => tool.lint_args(target),
            Pass::PostGenerate => Vec::new(),
        }
    }

    fn past(self) -> &'static str {
        match self {
            Pass::Format => "formatted",
            Pass::Lint => "linted",
            Pass::PostGenerate => "ran",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepStatus {
    Ran,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub pass: Pass,
    pub name: String,
    pub command: Option<String>,
    pub detected: bool,
    pub status: StepStatus,
}

impl Step {
    pub fn line(&self) -> String {
        match (&self.status, self.pass) {
            (StepStatus::Skipped, _) => format!(
                "specmint: dry run, {} not run{}",
                self.pass.option(),
                self.command
                    .as_deref()
                    .map(|command| format!(" (`{command}`)"))
                    .unwrap_or_default()
            ),
            (StepStatus::Ran, Pass::PostGenerate) => {
                format!("specmint: ran {}", self.name)
            }
            (StepStatus::Ran, pass) => format!(
                "specmint: {} with {}{}",
                pass.past(),
                self.name,
                if self.detected { " (auto)" } else { "" }
            ),
        }
    }
}

pub struct Project {
    root: PathBuf,
    output: PathBuf,
    bins: Vec<PathBuf>,
}

impl Project {
    pub fn new(root: &Path, output: &Path) -> Self {
        let root = std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf());
        let output = std::path::absolute(output).unwrap_or_else(|_| output.to_path_buf());
        let bins = root
            .ancestors()
            .map(|dir| dir.join("node_modules").join(".bin"))
            .filter(|dir| dir.is_dir())
            .collect();
        Self { root, output, bins }
    }

    fn target(&self) -> String {
        match self.output.strip_prefix(&self.root) {
            Ok(relative) if relative.as_os_str().is_empty() => ".".to_string(),
            Ok(relative) => relative.display().to_string(),
            Err(_) => self.output.display().to_string(),
        }
    }

    fn search_path(&self) -> OsString {
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs = self.bins.clone();
        dirs.extend(std::env::split_paths(&inherited));
        std::env::join_paths(dirs).unwrap_or(inherited)
    }

    pub fn find_program(&self, name: &str) -> Option<PathBuf> {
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

    pub fn uses(&self, tool: Tool) -> bool {
        self.config_dirs().into_iter().any(|dir| {
            tool.config_files()
                .iter()
                .any(|file| dir.join(file).is_file())
                || package_json_mentions(&dir.join("package.json"), tool)
        })
    }

    fn run(&self, program: &Path, args: &[String], shown: &str, what: &str) -> Result<()> {
        debug!(command = shown, cwd = %self.root.display(), "running");
        let output = Command::new(program)
            .args(args)
            .current_dir(&self.root)
            .env("PATH", self.search_path())
            .stdin(Stdio::null())
            .output()
            .map_err(|e| Error::step(format!("{what}: could not run `{shown}`: {e}")))?;
        if output.status.success() {
            return Ok(());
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
        Err(Error::step(format!("{what}: `{shown}` {status}{body}")))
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

pub fn tokenize(command: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    for c in command.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                in_token = true;
            }
            None if c.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            None => {
                current.push(c);
                in_token = true;
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
}

pub fn planned_steps(output: &OutputConfig) -> Vec<Step> {
    let mut steps = Vec::new();
    for (pass, setting) in [(Pass::Format, output.format.0), (Pass::Lint, output.lint.0)] {
        let name = match setting {
            ToolSetting::Off => continue,
            ToolSetting::Auto => "auto".to_string(),
            ToolSetting::Use(tool) => tool.name().to_string(),
        };
        steps.push(Step {
            pass,
            name,
            command: None,
            detected: false,
            status: StepStatus::Skipped,
        });
    }
    for entry in &output.post_generate {
        steps.push(Step {
            pass: Pass::PostGenerate,
            name: entry.label().to_string(),
            command: Some(entry.command().to_string()),
            detected: false,
            status: StepStatus::Skipped,
        });
    }
    steps
}

pub fn run_passes(
    output: &OutputConfig,
    root: &Path,
    warnings: &mut Vec<String>,
) -> Result<Vec<Step>> {
    let project = Project::new(root, &output.path);
    let mut steps = Vec::new();
    for (pass, setting) in [(Pass::Format, output.format.0), (Pass::Lint, output.lint.0)] {
        if let Some(step) = run_tool(&project, pass, setting, warnings)? {
            steps.push(step);
        }
    }
    for entry in &output.post_generate {
        steps.push(run_post_generate(&project, entry)?);
    }
    Ok(steps)
}

fn run_tool(
    project: &Project,
    pass: Pass,
    setting: ToolSetting,
    warnings: &mut Vec<String>,
) -> Result<Option<Step>> {
    let (tool, program, detected) = match setting {
        ToolSetting::Off => return Ok(None),
        ToolSetting::Use(tool) => match project.find_program(tool.name()) {
            Some(program) => (tool, program, false),
            None => {
                return Err(Error::step(format!(
                    "{}: {} is not installed: there is no node_modules/.bin/{} in {} or a folder above it, and none on the PATH",
                    pass.option(),
                    tool.name(),
                    tool.name(),
                    project.root.display()
                )));
            }
        },
        ToolSetting::Auto => match detect(project, pass, warnings) {
            Some((tool, program)) => (tool, program, true),
            None => return Ok(None),
        },
    };
    let target = project.target();
    let args = pass.args(tool, &target);
    let shown = std::iter::once(tool.name().to_string())
        .chain(args.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ");
    project.run(&program, &args, &shown, pass.option())?;
    Ok(Some(Step {
        pass,
        name: tool.name().to_string(),
        command: Some(shown),
        detected,
        status: StepStatus::Ran,
    }))
}

fn detect(project: &Project, pass: Pass, warnings: &mut Vec<String>) -> Option<(Tool, PathBuf)> {
    let preference = pass.preference();
    let mut missing = Vec::new();
    for tool in preference {
        if !project.uses(*tool) {
            continue;
        }
        match project.find_program(tool.name()) {
            Some(program) => return Some((*tool, program)),
            None => missing.push(tool.name()),
        }
    }
    let names: Vec<&str> = preference.iter().map(|tool| tool.name()).collect();
    let verb = match pass {
        Pass::Format => "formatted",
        _ => "linted",
    };
    let warning = if missing.is_empty() {
        format!(
            "{} is \"auto\" but the project uses none of {} (no config file or package.json dependency from {} up), so the files are not {verb}",
            pass.option(),
            names.join(", "),
            project.root.display()
        )
    } else {
        format!(
            "{} is \"auto\" and the project uses {}, but no node_modules/.bin or PATH has it, so the files are not {verb}; install the project's dependencies",
            pass.option(),
            missing.join(", ")
        )
    };
    warnings.push(warning);
    None
}

fn run_post_generate(project: &Project, entry: &PostGenerateCommand) -> Result<Step> {
    let command = entry.command();
    let what = Pass::PostGenerate.option();
    let mut tokens = tokenize(command).into_iter();
    let Some(executable) = tokens.next() else {
        return Err(Error::step(format!("{what}: a command is empty")));
    };
    let args: Vec<String> = tokens.collect();
    let program = project.find_program(&executable).ok_or_else(|| {
        Error::step(format!(
            "{what}: `{command}` failed: {executable} is not in node_modules/.bin or on the PATH"
        ))
    })?;
    project.run(&program, &args, command, what)?;
    Ok(Step {
        pass: Pass::PostGenerate,
        name: entry.label().to_string(),
        command: Some(command.to_string()),
        detected: false,
        status: StepStatus::Ran,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokenize_groups_quoted_text_without_a_shell() {
        assert_eq!(
            tokenize(r#"git commit -m "initial commit""#),
            ["git", "commit", "-m", "initial commit"]
        );
        assert_eq!(
            tokenize(r#"prettier --config="my config.json" ."#),
            ["prettier", "--config=my config.json", "."]
        );
        assert_eq!(tokenize("a && b | c"), ["a", "&&", "b", "|", "c"]);
        assert_eq!(tokenize(r#"echo '' x"#), ["echo", "", "x"]);
        assert!(tokenize("   ").is_empty());
    }

    #[test]
    fn tool_arguments_match_kubb() {
        assert_eq!(
            Tool::Prettier.format_args("gen"),
            ["--ignore-unknown", "--write", "gen"]
        );
        assert_eq!(Tool::Biome.format_args("gen"), ["format", "--write", "gen"]);
        assert_eq!(Tool::Oxfmt.format_args("gen"), ["gen"]);
        assert_eq!(
            Tool::Bun.format_args("gen"),
            ["fmt", "--no-script", "--ignore-path=.prettierignore", "gen"]
        );
        assert_eq!(Tool::Eslint.lint_args("gen"), ["gen", "--fix"]);
        assert_eq!(Tool::Biome.lint_args("gen"), ["lint", "--fix", "gen"]);
        assert_eq!(
            Tool::Oxlint.lint_args("gen"),
            ["--fix", "--no-ignore", "gen"]
        );
        assert_eq!(
            Tool::Bun.lint_args("gen"),
            ["lint", "--fix", "--no-script", "--no-ignore", "gen"]
        );
    }
}
