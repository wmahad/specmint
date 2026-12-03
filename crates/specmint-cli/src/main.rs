use std::process::ExitCode;
use std::time::Instant;

use clap::{Parser, Subcommand, ValueEnum};
use tracing_subscriber::EnvFilter;

use specmint::generate::{ConfigSource, GenerateOptions, generate};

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
    #[command(
        about = "Load the spec, build the parsed spec, run the enabled plugins, write their files"
    )]
    Generate {
        #[arg(
            long,
            short = 'c',
            default_value = "specmint.config.json",
            help = "Path to `specmint.config.json`"
        )]
        config: std::path::PathBuf,

        #[arg(
            long,
            value_enum,
            help = "Override generation mode (types-only skips plugins that write test data, such as faker and msw, even if they are on in config)"
        )]
        mode: Option<ModeArg>,

        #[arg(
            long,
            value_delimiter = ',',
            help = "Comma-separated plugin names to run (overrides the config's on/off switches)"
        )]
        plugins: Option<Vec<String>>,

        #[arg(long, help = "Force re-fetch / re-emit even when caches match")]
        force: bool,

        #[arg(long, help = "Print stage timings to stderr")]
        timings: bool,

        #[arg(
            long,
            help = "Also write the resolved schema bytes to this path (debug)"
        )]
        write_schema: Option<std::path::PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ModeArg {
    Full,
    Types,
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::from_default_env().add_directive("specmint=info".parse().unwrap()),
        )
        .with_writer(std::io::stderr)
        .init();

    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            print_error(err.as_ref());
            ExitCode::FAILURE
        }
    }
}

fn run() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Generate {
            config,
            mode,
            plugins,
            force,
            timings,
            write_schema,
        } => {
            let started = Instant::now();
            let report = generate(GenerateOptions {
                config: ConfigSource::Path(config),
                mode: mode.map(|m| match m {
                    ModeArg::Full => specmint::config::GenerateMode::Full,
                    ModeArg::Types => specmint::config::GenerateMode::Types,
                }),
                plugins: specmint_plugins::builtin(),
                plugin_filter: plugins,
                force,
                write_schema,
            })?;

            if timings || report.skipped {
                let cache = if !report.source_is_url {
                    "file"
                } else if report.from_cache {
                    "hit"
                } else {
                    "miss"
                };
                eprintln!(
                    "specmint: fetch={:?} parse={:?} emit={:?} write={:?} total={:?} schema={} KiB cache={}{}",
                    report.timings.fetch,
                    report.timings.parse,
                    report.timings.emit,
                    report.timings.write,
                    started.elapsed(),
                    report.schema_bytes.div_ceil(1024),
                    cache,
                    if report.skipped {
                        " (unchanged, skipped emit)"
                    } else {
                        ""
                    }
                );
            }

            for path in &report.written {
                println!("{}", path.display());
            }
            Ok(())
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
