set positional-arguments

rust_min_stack := "8388608" # 8 MiB

# Display help.
help:
    just -l

# Format Rust sources.
fmt:
    cargo fmt --all

# Check formatting without modifying files.
fmt-check:
    cargo fmt --all -- --check

# Check the workspace.
check:
    cargo check --workspace

# Build the release binary and the Linux sandbox helper when needed.
build:
    cargo build --release -p aer-cli
    if [ "$(uname -s)" = "Linux" ]; then cargo build --release -p codex-linux-sandbox; fi

# Install the release binaries into ~/.local/bin.
install: build
    mkdir -p "$HOME/.local/bin"
    install -m 755 target/release/aer "$HOME/.local/bin/aer"
    if [ "$(uname -s)" = "Linux" ]; then install -m 755 target/release/codex-linux-sandbox "$HOME/.local/bin/codex-linux-sandbox"; fi

# Run clippy using workspace lint settings.
clippy *args:
    cargo clippy --workspace --all-targets --tests {{args}}

# Apply clippy fixes to the working tree.
fix *args:
    cargo clippy --fix --workspace --all-targets --tests --allow-dirty {{args}}

# Run workspace tests.
test *args:
    RUST_MIN_STACK={{ rust_min_stack }} cargo test --workspace {{args}}

# Run dependency/license/advisory checks. Requires `cargo install cargo-deny`.
deny *args:
    cargo deny check {{args}}

# Submission-quality harness for local commits and CI.
quality:
    just fmt-check
    just check
    just clippy -- -D warnings
    just test
