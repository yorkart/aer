#!/usr/bin/env bash
set -euo pipefail

cargo fmt --all -- --check
cargo check --workspace
cargo clippy --workspace --all-targets --tests -- -D warnings
RUST_MIN_STACK="${RUST_MIN_STACK:-8388608}" cargo test --workspace
