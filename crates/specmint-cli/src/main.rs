use std::process::ExitCode;

use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

use specmint::config::GenerateMode;
use specmint::generate::{ConfigSource, GenerateOptions, LogLevel, generate};
use specmint::validate::{ValidateOptions, validate};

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
        config: std::path::PathBuf,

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
            short = 'l',
            default_value = "info",
            value_parser = LogLevel::parse,
            help = "silent prints only errors, info (default) also prints the files written, debug also prints each stage"
        )]
        log_level: LogLevel,

        #[arg(
            long,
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
            log_level,
            write_schema,
        } => {
            let level = log_level;
            init_logging(level);

            let report = generate(GenerateOptions {
                config: ConfigSource::Path(config),
                input,
                mode,
                plugins: specmint_plugins::builtin(),
                plugin_filter: plugins,
                force,
                write_schema,
            })?;

            if level.prints_more_than_errors() {
                for problem in &report.problems {
                    eprintln!("warning: {problem}");
                }
                for note in &report.notes {
                    eprintln!("note: {note}");
                }
                for warning in &report.warnings {
                    eprintln!("warning: {warning}");
                }
            }

            if timings || (report.skipped && level.prints_more_than_errors()) {
                eprintln!("{}", report.summary());
            }

            if level.prints_more_than_errors() && !report.skipped {
                for path in &report.written {
                    println!("{}", path.display());
                }
            }
            Ok(ExitCode::SUCCESS)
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
            })?;
            for problem in &report.problems {
                eprintln!("error: {problem}");
            }
            if log_level.prints_more_than_errors() {
                for note in &report.notes {
                    eprintln!("note: {note}");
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

fn print_error(err: &dyn std::error::Error) {
    eprintln!("error: {err}");
    let mut source = err.source();
    while let Some(cause) = source {
        eprintln!("  caused by: {cause}");
        source = cause.source();
    }
}
