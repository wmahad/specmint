use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::mpsc::channel;

use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

use specmint::config::GenerateMode;
use specmint::generate::{ConfigSource, GenerateOptions, GenerateReport, LogLevel, generate};
use specmint::report::{Reporter, error_json};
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
            help = "Also write the resolved schema bytes to this path (debug)"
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
                generate_once(&args, force)?;
                Ok(ExitCode::SUCCESS)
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
            let report = validate(ValidateOptions {
                config: config.map(ConfigSource::Path),
                input,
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
                    println!("specmint: {} is valid", report.input);
                }
                Ok(ExitCode::SUCCESS)
            } else {
                eprintln!(
                    "specmint: {} has {} problem(s)",
                    report.input,
                    report.problems.len()
                );
                Ok(ExitCode::FAILURE)
            }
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

fn generate_once(args: &GenerateArgs, force: bool) -> anyhow::Result<()> {
    let loud = args.log_level.prints_more_than_errors();
    let result = generate(GenerateOptions {
        config: ConfigSource::Path(args.config.clone()),
        input: args.input.clone(),
        mode: args.mode,
        plugins: specmint_plugins::builtin(),
        plugin_filter: args.plugins.clone(),
        force,
        write_schema: args.write_schema.clone(),
        dry_run: args.dry_run,
    });

    let report = match result {
        Ok(report) => report,
        Err(specmint::Error::Pass { report, .. }) => *report,
        Err(err) => {
            if args.reporter == Reporter::Json {
                println!("{}", error_json(&err.to_string(), args.dry_run));
            }
            return Err(err.into());
        }
    };

    if args.reporter == Reporter::Json {
        println!("{}", report.json());
    } else {
        print_report(args, &report, loud);
    }
    match report.error.clone() {
        Some(message) => Err(specmint::Error::Pass {
            message,
            report: Box::new(report),
        }
        .into()),
        None => Ok(()),
    }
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
    loop {
        let targets = watch_targets(&ConfigSource::Path(args.config.clone()), args.input.clone());
        if let Err(err) = watcher.watch(&targets.files) {
            print_error(&err);
        }
        if let Err(err) = generate_once(args, force) {
            print_error(err.as_ref());
            watcher.run_failed();
        }
        force = false;
        if loud && announced.as_ref() != Some(&targets) {
            eprintln!("{}", targets.announcement());
        }
        announced = Some(targets);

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
        if loud {
            let changed: Vec<PathBuf> = changed.into_iter().collect();
            eprintln!("{}", changed_line(&changed));
        }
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
