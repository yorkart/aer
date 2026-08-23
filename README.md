# AER

Agent Execution Runtime (AER) is a Codex-derived transparent command launcher.
It evaluates execution policy, applies the host sandbox where supported, keeps
the child process attached to the caller's standard streams, and returns the
child exit status.

Copied Codex modules are kept as independent crates where possible so upstream
updates can be synchronized with small, reviewable diffs. See
[docs/codex-sync-boundaries.md](docs/codex-sync-boundaries.md).

## Install

### macOS and Linux

```sh
curl -fsSL https://github.com/yorkart/aer/releases/latest/download/aer-installer.sh | sh
```

The installer detects the operating system and CPU architecture, verifies the
release checksum, and installs into `~/.local/bin` by default. Override the
destination with `AER_INSTALL_DIR` or `--install-dir`:

```sh
curl -fsSL https://github.com/yorkart/aer/releases/latest/download/aer-installer.sh \
  | sh -s -- --install-dir "$HOME/bin"
```

Linux sandboxed execution requires
[bubblewrap](https://github.com/containers/bubblewrap). Install the `bubblewrap`
package with the system package manager if `bwrap` is not already on `PATH`.
The AER release archive includes the separate `codex-linux-sandbox` helper.

### Windows

Run from PowerShell:

```powershell
irm https://github.com/yorkart/aer/releases/latest/download/aer-installer.ps1 | iex
```

The installer verifies the release checksum, installs into
`%LOCALAPPDATA%\Programs\aer\bin`, and adds that directory to the user `PATH`.
Open a new terminal after the first installation.

> [!WARNING]
> Windows support is experimental. The current AER CLI does not enable the
> Windows restricted-token sandbox, so restrictive permission profiles do not
> yet have the same enforcement semantics as macOS and Linux.

### Install a specific version

On macOS or Linux:

```sh
curl -fsSL https://github.com/yorkart/aer/releases/latest/download/aer-installer.sh \
  | sh -s -- --version 0.1.0
```

On Windows:

```powershell
$installer = irm https://github.com/yorkart/aer/releases/latest/download/aer-installer.ps1
& ([scriptblock]::Create($installer)) -Version 0.1.0
```

## Supported release targets

| Operating system | Architecture | Release target |
| --- | --- | --- |
| macOS | Apple Silicon | `aarch64-apple-darwin` |
| macOS | Intel | `x86_64-apple-darwin` |
| Linux | ARM64 | `aarch64-unknown-linux-gnu` |
| Linux | x86-64 | `x86_64-unknown-linux-gnu` |
| Windows | ARM64 | `aarch64-pc-windows-msvc` |
| Windows | x86-64 | `x86_64-pc-windows-msvc` |

Every GitHub Release includes platform archives, the two installers, and a
`SHA256SUMS` file. The installers verify the selected archive before extracting
it.

## Build locally

Build the CLI with the current stable Rust toolchain:

```sh
cargo build --release -p aer-cli
```

On Linux, also build the sandbox helper:

```sh
cargo build --release -p codex-linux-sandbox
```

Run the complete local quality harness with:

```sh
just quality
```

## Release process

Releases are automated by `.github/workflows/release.yml`.

The workflow can be run manually from the GitHub Actions page as a dry run. A
manual run builds every platform and preserves the complete release bundle as
an Actions artifact, but it does not create a GitHub Release.

1. Update the `aer-cli` version in `crates/aer-cli/Cargo.toml`.
2. Run `cargo check --workspace` so Cargo updates `Cargo.lock`.
3. Run `just quality` and commit the release change.
4. Create and push a matching tag, for example:

   ```sh
   git tag v0.1.0
   git push origin v0.1.0
   ```

The release workflow rejects a tag that does not match the `aer-cli` version.
After the quality job succeeds, GitHub-hosted runners build all supported
targets in parallel, run native smoke tests, package the binaries, generate
SHA-256 checksums, and publish the resulting assets to GitHub Releases.
