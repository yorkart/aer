# AGENTS.md

This repository is Agent Execution Runtime (AER), a Rust workspace for building
an agent-facing transparent command launcher from Codex-derived components.

## Repository Layout

- `crates/aer-cli`: the `aer` command. It exposes `aer exec` as a transparent
  launcher and `aer file` for basic filesystem operations.
- `crates/aer-*`: AER-owned crates. These contain CLI behavior, policy adapters,
  and optional session/turn diff tracking.
- `crates/codex-*`: Codex-derived crates. Keep these close to upstream shape so
  future Codex updates can be synchronized with small diffs.
- `crates/permission-profile`: extracted Codex permission profile surface. This
  crate intentionally preserves Codex-compatible names used by copied modules.
- `docs/`: project documentation. Chinese user-facing docs use `.zh.md`.
- `scripts/`: local helper scripts.

See `docs/codex-sync-boundaries.md` before making broad architectural changes or
editing copied Codex crates.

## Boundary Rules

- Prefer adding AER-specific behavior in `aer-*` crates, not inside copied
  `codex-*` crates.
- When a `codex-*` crate must change, keep the patch narrow and upstream-shaped.
  Avoid renaming upstream concepts inside copied code unless the surrounding
  crate is already an AER shim.
- Do not introduce Codex product-layer concerns into AER: model providers, TUI,
  prompts, skills, plugin marketplace, and backend clients belong above this
  runtime.
- `aer exec` should stay a transparent launcher: AER may evaluate policy and
  assemble sandboxed launch arguments before spawn, but successfully started
  commands should keep inherited stdin/stdout/stderr and return the child exit
  status.
- Do not reintroduce approval state machines, execution stores, or protocol
  adapters into the main CLI path.

## Development Commands

Use the current machine Rust toolchain; do not add a nightly requirement unless
the project explicitly decides to.

- Format: `just fmt`
- Check formatting: `just fmt-check`
- Check workspace: `just check`
- Clippy: `just clippy -- -D warnings`
- Test workspace: `just test`
- Full local quality harness: `just quality`

If `just` is unavailable, use the corresponding Cargo commands from the
`justfile`.

## Testing Guidance

- For narrow Rust changes, run the affected crate tests.
- For CLI or policy changes, prefer:
  `cargo test -p aer-cli -p aer-exec-policy`
- For submission-quality changes, run `just quality`.
- Keep CLI smoke tests aligned with realistic tool-call flow: transparent
  command execution, policy escalation, sandbox/profile behavior, and file
  operations.

## Editing Guidance

- Use `rg` for code search.
- Keep files ASCII unless an existing document or user-facing Chinese doc
  already uses non-ASCII text.
- Prefer small modules over large `lib.rs` files in `aer-*` crates.
- Keep comments sparse and useful; explain surprising behavior or sync-boundary
  decisions, not obvious assignments.
- Do not manually edit generated lockfile content except through Cargo.
- Do not commit build output, editor state, or temporary files.

## Git Guidance

- Check `git status --short` before staging.
- Stage only files that belong to the current task.
- Do not revert user changes unless explicitly requested.
- Use focused commit messages such as:
  - `refactor: expose execution handles`
  - `docs: mark user guide as Chinese`
  - `test: add mock agent tool flow`

## Documentation Guidance

- Update `docs/codex-sync-boundaries.md` when crate ownership or sync strategy
  changes.
- Update `docs/codex-sync-boundaries.md` when public runtime usage changes.
- Keep internal concepts out of user docs unless they are necessary for
  advanced integration, persistence, or debugging.
