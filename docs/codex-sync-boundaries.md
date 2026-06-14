# Codex Sync Boundaries

This repository is organized as a Codex-derived execution runtime. Code that is
expensive or risky to reimplement should stay in small crates whose shape is
close to upstream Codex, so future Codex updates can be reviewed with direct
crate/file diffs.

Upstream source root:

```text
~/workspace/github.com/openai/codex/codex-rs
```

## Copied Crates

These crates are copied from upstream with minimal structural changes:

- `crates/codex-shell-command`
  - upstream: `shell-command`
  - purpose: conservative shell parsing and safe/dangerous command heuristics
- `crates/codex-execpolicy`
  - upstream: `execpolicy`
  - purpose: prefix policy parsing, decisions, and amendments
- `crates/codex-file-system`
  - upstream: `file-system`
  - purpose: filesystem trait and sandbox context used by Codex file tools
- `crates/codex-apply-patch`
  - upstream: `apply-patch`
  - purpose: Codex patch parser/applier and committed textual delta capture
- `crates/codex-sandboxing`
  - upstream: `sandboxing`
  - purpose: sandbox selection and platform policy transforms
- `crates/codex-network-proxy`
  - upstream: `network-proxy`
  - purpose: managed proxy, network policy decisions, and blocked request observation
- `crates/codex-install-context`
  - upstream: `install-context`
  - purpose: detecting Codex install/runtime context needed by sandbox helpers
- `crates/codex-linux-sandbox`
  - upstream: `linux-sandbox`
  - purpose: Linux sandbox launch helpers for Landlock/bubblewrap/seccomp paths
  - note: upstream integration tests that depend on the full Codex core agent
    stack are intentionally not copied into this crate; source and unit tests
    remain upstream-shaped.
- `crates/codex-windows-sandbox`
  - upstream: `windows-sandbox-rs`
  - purpose: Windows sandbox setup, helper process, ACL/capability, deny-read,
    WFP/firewall, and command-runner implementation
  - note: the manifest is platform-layered so the crate can participate in
    macOS workspace checks while keeping Windows-only API dependencies behind a
    Windows target dependency block.
- `crates/codex-process-hardening`
  - upstream: `process-hardening`
  - purpose: process launch hardening
- `crates/codex-utils-pty`
  - upstream: `utils/pty`
  - purpose: cross-platform PTY process spawning, stdin, resize, and termination support
- `crates/codex-utils-absolute-path`
  - upstream: `utils/absolute-path`
- `crates/codex-utils-path-uri`
  - upstream: `utils/path-uri`
- `crates/codex-utils-home-dir`
  - upstream: `utils/home-dir`
- `crates/codex-utils-rustls-provider`
  - upstream: `utils/rustls-provider`
- `crates/codex-utils-string`
  - upstream: `utils/string`
  - purpose: string helpers referenced by copied sandbox/logging code

Prefer upstream-shaped patches inside these crates. AER-specific behavior should
usually live in adapter crates instead of being mixed into copied modules.

`crates/codex-exec-server` is currently a narrow compatibility shim, not a full
copy of upstream `exec-server`. It re-exports `codex-file-system` and provides a
local `LOCAL_FS` implementation needed by `codex-apply-patch`, avoiding the
larger remote execution/server dependency surface until AER needs it.

`crates/codex-otel` is currently a narrow compatibility shim, not a full copy of
upstream `otel`. It preserves the small API surface used by
`codex-windows-sandbox` for optional WFP setup metrics, but the local provider is
no-op and `global_statsig_metrics_settings()` returns `None`. If AER later needs
real telemetry, either copy upstream `otel` as its own crate or replace the shim
behind the same crate boundary.

## Permission Profile Crate

`crates/permission-profile` is intentionally packaged as
`codex-permission-profile` while exporting the library name `codex_protocol`.
This keeps upstream imports such as `codex_protocol::models::PermissionProfile`
working for copied crates, without importing the full upstream `codex-protocol`
product surface.

Current copied/thin-adapted modules:

- `permissions.rs`: copied from upstream `protocol/src/permissions.rs`
- `parse_command.rs`: copied from upstream `protocol/src/parse_command.rs`
- `models.rs`: thin extraction of upstream permission-profile types from
  `protocol/src/models.rs`
- `protocol.rs`: thin legacy sandbox compatibility surface used by permissions
  and sandboxing
- `config_types.rs`: thin Windows sandbox level compatibility surface
- `error.rs`: minimal error compatibility surface for sandboxing integration

AER-owned snapshot types should not be added to these upstream-shaped types.
Use a wrapper in an AER crate, for example:

```text
PermissionProfileSnapshot {
  id,
  extends,
  profile,
  workspace_roots,
  source,
  created_at,
  content_hash,
}
```

## AER-Owned Crates

- `crates/aer-diff-tracker`: turn/session diff aggregation. The turn-level
  tracker is extracted from Codex `core/src/turn_diff_tracker.rs` and adapted to
  AER-owned `FileDeltaSet` inputs, while the session ledger is AER-owned glue for
  grouping multiple turns under one session. It also accepts
  `codex-apply-patch` committed deltas via conversion.
- `crates/aer-events`: stable execution-runtime event payloads that are not tied
  to any Codex UI/session protocol.
- `crates/aer-exec-policy`: AER assessment adapter over copied
  `codex-execpolicy` and `codex-shell-command`, keeping Codex config/session
  logic out of the runtime API.
- `crates/aer-execution-orchestrator`: minimal work-order orchestration that
  routes policy outcomes to denied, awaiting-approval, or runtime execution.
- `crates/aer-protocol`: serializable public DTOs for Agent-facing execution
  APIs. Keep it as a thin wire/API contract over runtime types; execution logic
  belongs in `agent-execution-runtime` and lower runtime crates. Its adapter
  methods should stay mechanical DTO-to-runtime mappings.
- `crates/aer-process-runtime`: local process runtime adapter over copied
  `codex-utils-pty`, currently covering non-interactive pipe execution, exit
  status, timeout, capped stdout/stderr collection, and background pipe process
  management with list/read/write/interrupt/terminate operations, PTY
  spawn/resize, and optional managed-process event sinks for output deltas and
  exit state.
- `crates/aer-work-order`: immutable request snapshots, status machine, audit
  events, approval records, event-derived process audit records, output delta
  events, terminal results, and serializable store snapshots for audit/state
  persistence.
- `crates/agent-execution-runtime`: small facade crate that re-exports the
  current AER-owned API and the permission profile surface. Its
  `AgentExecutionRuntime` type is the agent-facing composition layer for local
  execution, background/PTY process control, running background terminal
  listing, and work-order/event reads. Keep policy, process, and copied Codex
  implementation details in their own crates; the facade should stay thin.

## AER-Owned Crates To Add Next

- `aer-process-runtime` richer lifecycle support: continue adapting
  `codex-rs/core/src/unified_exec` concepts for durable process metadata if the
  runtime later needs restart-aware inspection. `aer-work-order` snapshots can
  persist request/audit state, but do not pretend OS process handles can be
  restored after runtime restart.
- `aer-protocol` request/response expansion as Agent-layer needs become
  concrete.

## Do Not Copy Into Runtime

Do not copy Codex TUI, model provider, session/model context, prompt logic,
plugin marketplace, skills, or backend client crates into the execution runtime.
Those are Agent/product-layer concerns.
