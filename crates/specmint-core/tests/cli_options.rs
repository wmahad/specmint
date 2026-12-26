use std::time::Duration;

use specmint::config::GenerateMode;
use specmint::generate::{GenerateReport, LogLevel, StageTimings};

#[test]
fn log_levels_parse_from_their_names_and_reject_anything_else() {
    assert_eq!(LogLevel::parse("silent"), Ok(LogLevel::Silent));
    assert_eq!(LogLevel::parse("info"), Ok(LogLevel::Info));
    assert_eq!(LogLevel::parse("debug"), Ok(LogLevel::Debug));
    assert_eq!(
        LogLevel::parse("loud"),
        Err("unknown log level `loud` (expected silent, info or debug)".to_string())
    );
    assert_eq!(LogLevel::default(), LogLevel::Info);
}

#[test]
fn silent_prints_no_files_and_debug_logs_each_stage() {
    assert!(!LogLevel::Silent.prints_more_than_errors());
    assert!(LogLevel::Info.prints_more_than_errors());
    assert_eq!(LogLevel::Silent.filter(), "off");
    assert_eq!(LogLevel::Info.filter(), "warn");
    assert_eq!(LogLevel::Debug.filter(), "warn,specmint=debug");
}

#[test]
fn modes_parse_from_their_names_and_reject_anything_else() {
    assert_eq!(GenerateMode::parse("full"), Ok(GenerateMode::Full));
    assert_eq!(GenerateMode::parse("types"), Ok(GenerateMode::Types));
    assert_eq!(
        GenerateMode::parse("typo"),
        Err("unknown mode `typo` (expected full or types)".to_string())
    );
}

#[test]
fn the_summary_gives_each_stage_in_milliseconds_and_says_when_emit_was_skipped() {
    let ms = Duration::from_micros;
    let report = GenerateReport {
        written: vec![],
        skipped: true,
        spec_hash: String::new(),
        timings: StageTimings {
            total: ms(5_600),
            fetch: ms(100),
            parse: ms(4_100),
            emit: ms(400),
            write: ms(500),
        },
        from_cache: true,
        source_is_remote: true,
        schema_bytes: 3_000,
        problems: vec![],
        notes: vec![],
        warnings: vec![],
        dry_run: false,
        files: vec![],
        passes: vec![],
        root: std::path::PathBuf::new(),
        error: None,
        name: None,
    };
    assert_eq!(
        report.summary(),
        "specmint: fetch=0.1ms parse=4.1ms emit=0.4ms write=0.5ms total=5.6ms schema=3 KiB cache=hit (unchanged, skipped emit)"
    );
}

#[test]
fn reporter_parses_text_and_json_and_names_both_otherwise() {
    use specmint::report::Reporter;
    assert_eq!(Reporter::parse("text"), Ok(Reporter::Text));
    assert_eq!(Reporter::parse("json"), Ok(Reporter::Json));
    assert_eq!(
        Reporter::parse("xml"),
        Err("unknown reporter `xml` (expected text or json)".to_string())
    );
}
