# The minimum-version check pins its toolchain by hand

CI's "Rust minimum version" job passes the crates' `rust-version` (`1.88`) as the toolchain of `.github/actions/setup-rust`, which runs `dtolnay/rust-toolchain`. Dependabot ignores `dtolnay/rust-toolchain` and does not read action inputs, so the version is bumped by hand whenever `rust-version` changes.
