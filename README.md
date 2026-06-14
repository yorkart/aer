# aer
Agent Execution Runtime

This repository is being structured as a Codex-derived agent execution runtime.
Copied Codex modules are kept as independent crates where possible so upstream
updates can be synchronized with small, reviewable diffs.
AER-owned crates provide the work-order, event, exec-policy adapter,
orchestrator, process-runtime, and facade APIs that compose those copied modules
without polluting their upstream sync boundary.

See [docs/codex-sync-boundaries.md](docs/codex-sync-boundaries.md).
