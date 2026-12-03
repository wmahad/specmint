# The minimum-version check pins its toolchain by hand

CI's "Rust minimum version" job installs `dtolnay/rust-toolchain` at the tag that matches the crates' `rust-version` (`@1.88`). Dependabot reads that tag as an action version and would bump it to the newest toolchain, which turns the check into a second "latest" build. Dependabot ignores `dtolnay/rust-toolchain`, so the tag is bumped by hand whenever `rust-version` changes.
