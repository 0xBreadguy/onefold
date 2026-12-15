# Contributing to onefold

Read [AGENTS.md](AGENTS.md) first for the verification commands, change routes, and core safety invariants. This guide covers development workflow, cross-platform rules, and contribution expectations for both human contributors and coding agents.

## Scope & design bar

Before opening a PR, verify the change fits `onefold`'s boundaries:

- **In scope:** Portable context compilation (`core.md`, `modules/`, `references/`), flat content-only overlays, host-local `host.toml` overrides, presence gating, safe atomic delivery/uninstall/diff, receipts, T3 read-only diagnostics + fail-closed Antigravity symlink bridge, and machine-readable `--json` CLI ergonomics.
- **Out of scope:** Credential/token storage, modifying runtime auth or MCP configs, thread/worktree orchestration (T3 Code), skill package installation (`npx skills`), or background sync daemons.

## Local development

Requires Rust **1.88+** (`edition = "2024"`) and Python 3 (for the notices parity check).

```sh
# Fast local check loop
cargo test --locked

# Isolated manual smoke run without touching your real $HOME
tmp=$(mktemp -d)
mkdir -p "$tmp/.claude" "$tmp/.codex"
env -u ONEFOLD_HOME -u ONEFOLD_CONFIG_DIR -u ONEFOLD_DATA_DIR -u ONEFOLD_T3_STATE_DIR \
  cargo run --locked -- --home "$tmp" init --examples --json
env -u ONEFOLD_HOME -u ONEFOLD_CONFIG_DIR -u ONEFOLD_DATA_DIR -u ONEFOLD_T3_STATE_DIR \
  cargo run --locked -- --home "$tmp" install --apply --json
env -u ONEFOLD_HOME -u ONEFOLD_CONFIG_DIR -u ONEFOLD_DATA_DIR -u ONEFOLD_T3_STATE_DIR \
  cargo run --locked -- --home "$tmp" doctor --json
```

## Cross-platform & compatibility rules

CI runs on `ubuntu-latest`, `macos-latest`, and `windows-latest`:

- **Line endings & hashing:** Always normalize text files (`CRLF` → `LF`) before hashing so `base_input_sha256` and `layers[].sha256` remain identical across Linux, macOS, and Windows. Never normalize binary references.
- **Windows specifics:** Box large error types where needed (`toml::de::Error` is boxed for Clippy `result_large_err`), handle transient Windows sharing violations in atomic renames (`src/fs_safe.rs`), and gate Unix-only symlink test assertions with `#[cfg(unix)]`.
- **Forward compatibility:** Never silently ignore unknown manifest/frontmatter fields or downgrade newer `schema` versions in `onefold.toml` / `receipts.json`. Keep `doctor --json` top-level fleet fields backwards-compatible within `report_schema = 1` (see [docs/multi-machine.md](docs/multi-machine.md)).
- **Dependency discipline:** Keep the dependency tree tiny and `#![forbid(unsafe_code)]` intact. If you add or update a crate, run `python3 scripts/check_notices.py --generate` and commit `THIRD_PARTY_NOTICES.md`.

## PR checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --all-targets --locked -- -D warnings` passes
- [ ] `cargo test --locked` passes (new behavior covered by hermetic tests in `tests/cli_integration.rs` or unit tests)
- [ ] `python3 scripts/check_notices.py` passes
- [ ] `cargo build --release --locked` succeeds
- [ ] User-facing CLI flags, JSON contracts, `README.md`, `docs/multi-machine.md`, and `skills/onefold/SKILL.md` stay in sync
