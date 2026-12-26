use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::channel;

use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

use specmint::config::GenerateMode;
use specmint::generate::{
    ConfigEntry, ConfigSource, GenerateOptions, GenerateReport, LogLevel, generate, name_prefix,
};
use specmint::report::{ConfigReport, Reporter, run_json};
use specmint::validate::{ValidateOptions, validate};
use specmint::watch::{DEBOUNCE, WatchEvent, WatchTargets, Watcher, changed_line, watch_targets};

#[derive(Debug, Parser)]
#[command(
    name = "specmint",
    version,
    about = "OpenAPI → TypeScript generator (Kubb drop-in)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    #[command(about = "Generate TypeScript files from an OpenAPI spec")]
    Generate {
        #[arg(help = "Spec file, URL or git input to read instead of the config's input")]
        input: Option<String>,

        #[arg(
            long,
            short = 'c',
            default_value = "specmint.config.json",
            help = "Config file"
        )]
        config: PathBuf,

        #[arg(
            long,
            value_parser = GenerateMode::parse,
            help = "full (default), or types to skip the plugins that write test data"
        )]
        mode: Option<GenerateMode>,

        #[arg(
            long,
            value_delimiter = ',',
            help = "Comma-separated plugins to run, ignoring the config's on/off switches"
        )]
        plugins: Option<Vec<String>>,

        #[arg(long, help = "Regenerate even when the spec is unchanged")]
        force: bool,

        #[arg(long, help = "Print how long each stage took")]
        timings: bool,

        #[arg(
            long,
            short = 'w',
            help = "Generate again whenever the config or a local spec file changes"
        )]
        watch: bool,

        #[arg(
            long,
            short = 'l',
            default_value = "info",
            value_parser = LogLevel::parse,
            help = "silent prints only errors, info (default) also prints the files written, debug also prints each stage"
        )]
        log_level: LogLevel,

        #[arg(
            long,
            help = "List the files a run would create, change or remove, without writing anything"
        )]
        dry_run: bool,

        #[arg(
            long,
            default_value = "text",
            value_parser = Reporter::parse,
            help = "text (default), or json to print one JSON report per run on stdout"
        )]
        reporter: Reporter,

        #[arg(
            long,
            conflicts_with = "dry_run",
            help = "Also write the resolved schema bytes to this path (debug); an array config writes one file per name, such as schema.<name>.json"
        )]
        write_schema: Option<std::path::PathBuf>,
    },
    #[command(about = "Check an OpenAPI spec for problems without generating anything")]
    Validate {
        #[arg(help = "Spec file, URL or git input to check instead of the config's input")]
        input: Option<String>,

        #[arg(
            long,
            short = 'c',
            help = "Config file (default: specmint.config.json when it exists)"
        )]
        config: Option<std::path::PathBuf>,

        #[arg(
            long,
            short = 'l',
            default_value = "info",
            value_parser = LogLevel::parse,
            help = "silent prints only the problems, info (default) also prints notes and says when the spec is valid"
        )]
        log_level: LogLevel,
    },
}

fn init_logging(level: LogLevel) {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level.filter()));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code,
        Err(err) => {
            print_error(err.as_ref());
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<ExitCode> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Generate {
            input,
            config,
            mode,
            plugins,
            force,
            timings,
            watch,
            log_level,
            dry_run,
            reporter,
            write_schema,
        } => {
            init_logging(log_level);
            let args = GenerateArgs {
                input,
                config,
                mode,
                plugins,
                timings,
                log_level,
                dry_run,
                reporter,
                write_schema,
            };
            if watch {
                watch_and_generate(&args, force)
            } else {
                let entries = config_entries(&args).inspect_err(|err| {
                    print_json(&args, &[err.to_string()], &[]);
                })?;
                let only: Vec<usize> = (0..entries.len()).collect();
                Ok(
                    if generate_entries(&args, &entries, &only, force).is_empty() {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    },
                )
            }
        }
        Commands::Validate {
            input,
            config,
            log_level,
        } => {
            init_logging(log_level);
            let default_config = std::path::PathBuf::from("specmint.config.json");
            let config = config.or_else(|| default_config.exists().then_some(default_config));
            let entries = match config {
                Some(config) => ConfigSource::Path(config)
                    .entries(input.as_deref())?
                    .into_iter()
                    .map(Some)
                    .collect(),
                None => vec![None],
            };
            let mut valid = true;
            for entry in entries {
                let prefix = name_prefix(entry.as_ref().and_then(|entry| entry.name.as_deref()));
                let report = validate(ValidateOptions {
                    config: entry.map(|entry| entry.source),
                    input: input.clone(),
                    cache_dir_without_config: std::env::temp_dir().join("specmint-validate"),
                    plugins: specmint_plugins::builtin(),
                })?;
                if log_level.prints_more_than_errors() {
                    for finding in report.findings() {
                        eprintln!("{finding}");
                    }
                } else {
                    for problem in &report.problems {
                        eprintln!("error: {problem}");
                    }
                }
                if report.is_valid() {
                    if log_level.prints_more_than_errors() {
                        println!("specmint: {prefix}{} is valid", report.input);
                    }
                } else {
                    valid = false;
                    eprintln!(
                        "specmint: {prefix}{} has {} problem(s)",
                        report.input,
                        report.problems.len()
                    );
                }
            }
            Ok(if valid {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            })
        }
    }
}

struct GenerateArgs {
    input: Option<String>,
    config: PathBuf,
    mode: Option<GenerateMode>,
    plugins: Option<Vec<String>>,
    timings: bool,
    log_level: LogLevel,
    dry_run: bool,
    reporter: Reporter,
    write_schema: Option<PathBuf>,
}

fn print_json(args: &GenerateArgs, errors: &[String], configs: &[String]) {
    if args.reporter == Reporter::Json {
        println!("{}", run_json(args.dry_run, errors, configs));
    }
}

fn config_entries(args: &GenerateArgs) -> anyhow::Result<Vec<ConfigEntry>> {
    Ok(ConfigSource::Path(args.config.clone()).entries(args.input.as_deref())?)
}

fn generate_entries(
    args: &GenerateArgs,
    entries: &[ConfigEntry],
    only: &[usize],
    force: bool,
) -> Vec<usize> {
    let loud = args.log_level.prints_more_than_errors();
    let schema_paths = match schema_paths(args.write_schema.as_deref(), entries) {
        Ok(paths) => paths,
        Err(err) => {
            print_json(args, &[err.to_string()], &[]);
            print_error(&err);
            return only.to_vec();
        }
    };
    let mut failed = Vec::new();
    let mut errors = Vec::new();
    let mut configs = Vec::new();
    for &index in only {
        let entry = &entries[index];
        if let (true, Some(name)) = (loud, &entry.name) {
            eprintln!("specmint: generating {name}");
        }
        let error = match generate_once(
            args,
            entry.source.clone(),
            force,
            schema_paths[index].clone(),
        ) {
            Ok(report) => {
                configs.push(present(args, &report, loud));
                None
            }
            Err(specmint::Error::Pass { message, report }) => {
                configs.push(present(args, &report, loud));
                Some(specmint::Error::Pass { message, report })
            }
            Err(err) => {
                let config = ConfigReport::failed(entry.name.as_deref(), &err.to_string());
                configs.push(config.json());
                Some(err)
            }
        };
        if let Some(err) = error {
            let named = Named(name_prefix(entry.name.as_deref()), err);
            errors.push(named.to_string());
            print_error(&named);
            failed.push(index);
        }
    }
    print_json(args, &errors, &configs);
    failed
}

fn schema_paths(
    path: Option<&Path>,
    entries: &[ConfigEntry],
) -> specmint::Result<Vec<Option<PathBuf>>> {
    let Some(path) = path else {
        return Ok(vec![None; entries.len()]);
    };
    if entries.len() == 1 {
        return Ok(vec![Some(path.to_path_buf())]);
    }
    let names: Vec<&str> = entries
        .iter()
        .map(|entry| entry.name.as_deref().unwrap_or_default())
        .collect();
    for (index, name) in names.iter().enumerate() {
        if let Some(other) = names[..index]
            .iter()
            .find(|other| other.to_lowercase() == name.to_lowercase())
        {
            return Err(specmint::Error::config(format!(
                "--write-schema writes one file per config name, and `{other}` and `{name}` differ only by case"
            )));
        }
    }
    Ok(names
        .into_iter()
        .map(|name| Some(path_for_name(path, name)))
        .collect())
}

fn path_for_name(path: &Path, name: &str) -> PathBuf {
    let name = name
        .replace('%', "%25")
        .replace('/', "%2F")
        .replace('\\', "%5C");
    let mut file = path.file_stem().unwrap_or_default().to_os_string();
    file.push(".");
    file.push(name);
    if let Some(extension) = path.extension() {
        file.push(".");
        file.push(extension);
    }
    path.with_file_name(file)
}

#[derive(Debug)]
struct Named(String, specmint::Error);

impl std::fmt::Display for Named {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}{}", self.0, self.1)
    }
}

impl std::error::Error for Named {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        std::error::Error::source(&self.1)
    }
}

fn generate_once(
    args: &GenerateArgs,
    config: ConfigSource,
    force: bool,
    write_schema: Option<PathBuf>,
) -> specmint::Result<GenerateReport> {
    generate(GenerateOptions {
        config,
        input: args.input.clone(),
        mode: args.mode,
        plugins: specmint_plugins::builtin(),
        plugin_filter: args.plugins.clone(),
        force,
        write_schema,
        dry_run: args.dry_run,
    })
}

fn present(args: &GenerateArgs, report: &GenerateReport, loud: bool) -> String {
    if args.reporter == Reporter::Text {
        print_report(args, report, loud);
    }
    report.config_report().json()
}

fn print_report(args: &GenerateArgs, report: &GenerateReport, loud: bool) {
    if loud {
        for finding in report.findings() {
            eprintln!("{finding}");
        }
    }

    if args.timings || (report.skipped && loud) {
        eprintln!("{}", report.summary());
    }

    if !loud {
        return;
    }
    if report.dry_run {
        for line in report.change_lines() {
            println!("{line}");
        }
        for line in report.pass_lines() {
            eprintln!("{line}");
        }
        eprintln!("{}", report.dry_run_summary());
    } else if !report.skipped {
        for path in &report.written {
            println!("{}", path.display());
        }
        for line in report.pass_lines() {
            eprintln!("{line}");
        }
    }
}

enum Message {
    Watch(WatchEvent),
    Interrupt,
}

fn watch_and_generate(args: &GenerateArgs, force: bool) -> anyhow::Result<ExitCode> {
    let loud = args.log_level.prints_more_than_errors();
    let (tx, rx) = channel();
    let interrupt = tx.clone();
    ctrlc::set_handler(move || {
        let _ = interrupt.send(Message::Interrupt);
    })?;
    let mut watcher = Watcher::new(DEBOUNCE, move |event| {
        let _ = tx.send(Message::Watch(event));
    })?;
    let mut force = force;
    let mut announced: Option<WatchTargets> = None;
    if let Err(err) = watcher.watch(std::slice::from_ref(&args.config)) {
        print_error(&err);
    }
    let mut affected: Option<Vec<usize>> = None;
    let mut entries: Vec<ConfigEntry> = Vec::new();
    let mut failed: BTreeSet<usize> = BTreeSet::new();
    loop {
        let targets = watch_targets(&ConfigSource::Path(args.config.clone()), args.input.clone());
        if let Err(err) = watcher.watch(&targets.files) {
            print_error(&err);
        }
        let loaded = match affected.take() {
            Some(only) => {
                for index in &only {
                    failed.remove(index);
                }
                if !failed.is_empty() {
                    watcher.run_failed();
                }
                failed.extend(generate_entries(args, &entries, &only, force));
                true
            }
            None => match config_entries(args) {
                Ok(loaded) => {
                    entries = loaded;
                    let only: Vec<usize> = (0..entries.len()).collect();
                    failed = generate_entries(args, &entries, &only, force)
                        .into_iter()
                        .collect();
                    true
                }
                Err(err) => {
                    entries.clear();
                    failed.clear();
                    print_json(args, &[err.to_string()], &[]);
                    print_error(err.as_ref());
                    false
                }
            },
        };
        if !loaded || !failed.is_empty() {
            watcher.run_failed();
        }
        force = false;
        if loud && announced.as_ref() != Some(&targets) {
            eprintln!("{}", targets.announcement());
        }

        let mut changed: BTreeSet<PathBuf> = BTreeSet::new();
        while changed.is_empty() {
            match rx.recv()? {
                Message::Interrupt => return Ok(stop(watcher)),
                Message::Watch(WatchEvent::Failed(text)) => eprintln!("error: {text}"),
                Message::Watch(WatchEvent::Changed(files)) => changed.extend(files),
            }
        }
        while let Ok(message) = rx.try_recv() {
            match message {
                Message::Interrupt => return Ok(stop(watcher)),
                Message::Watch(WatchEvent::Failed(text)) => eprintln!("error: {text}"),
                Message::Watch(WatchEvent::Changed(files)) => changed.extend(files),
            }
        }
        let changed: Vec<PathBuf> = changed.into_iter().collect();
        if loud {
            eprintln!("{}", changed_line(&changed));
        }
        affected = targets
            .affected(&changed)
            .filter(|_| !entries.is_empty() && targets.specs_by_config.len() == entries.len());
        announced = Some(targets);
    }
}

fn stop(watcher: Watcher) -> ExitCode {
    drop(watcher);
    ExitCode::SUCCESS
}

fn print_error(err: &dyn std::error::Error) {
    eprintln!("error: {err}");
    let mut source = err.source();
    while let Some(cause) = source {
        eprintln!("  caused by: {cause}");
        source = cause.source();
    }
}
