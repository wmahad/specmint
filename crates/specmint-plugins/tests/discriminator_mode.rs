use std::path::PathBuf;

use specmint::config::{Config, DiscriminatorMode};
use specmint::generate::{ConfigSource, GenerateOptions, generate};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../specmint-core/tests/fixtures/discriminators.openapi.yaml")
}

fn types_for(adapter: serde_json::Value) -> String {
    let dir = tempfile::tempdir().unwrap();
    let config = serde_json::json!({
        "input": fixture(),
        "cache": { "dir": dir.path().join("cache") },
        "output": { "path": dir.path().join("gen") },
        "adapter": adapter,
        "plugins": { "ts": true }
    });
    let config_path = dir.path().join("specmint.config.json");
    std::fs::write(&config_path, config.to_string()).unwrap();
    generate(GenerateOptions {
        config: ConfigSource::Path(config_path),
        input: None,
        plugins: specmint_plugins::builtin(),
        mode: None,
        plugin_filter: None,
        force: true,
        write_schema: None,
        dry_run: false,
    })
    .unwrap();
    std::fs::read_to_string(dir.path().join("gen/types.ts")).unwrap()
}

fn adapter(raw: serde_json::Value) -> specmint::Result<Config> {
    Config::from_json_str(
        &serde_json::json!({ "input": "spec.yaml", "output": { "path": "out" }, "adapter": raw })
            .to_string(),
    )
}

#[test]
fn the_discriminator_mode_defaults_to_preserve_and_takes_propagate() {
    assert_eq!(
        adapter(serde_json::json!({}))
            .unwrap()
            .adapter
            .discriminator,
        DiscriminatorMode::Preserve
    );
    assert_eq!(
        adapter(serde_json::json!({ "discriminator": "propagate" }))
            .unwrap()
            .adapter
            .discriminator,
        DiscriminatorMode::Propagate
    );
    let err = adapter(serde_json::json!({ "discriminator": "strict" }))
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown variant `strict`"), "{err}");
}

#[test]
fn preserve_narrows_at_the_union_and_propagate_narrows_the_member() {
    let preserved = types_for(serde_json::json!({}));
    assert!(
        preserved.contains(
            "export type Payment = (CardPayment & { method: 'card' }) | (WalletPayment & { method: 'wallet' });"
        ),
        "{preserved}"
    );
    assert!(
        preserved.contains("  method: string;\n  last4: string;"),
        "{preserved}"
    );

    let propagated = types_for(serde_json::json!({ "discriminator": "propagate" }));
    assert!(
        propagated.contains("export type Payment = CardPayment | WalletPayment;"),
        "{propagated}"
    );
    assert!(
        propagated.contains("  method: 'card';\n  last4: string;"),
        "{propagated}"
    );
}
