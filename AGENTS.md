# AGENTS.md — onefold

`onefold` is a `#![forbid(unsafe_code)]`, single-binary portable context compiler for T3 Code runtimes (Codex, Claude Code, OpenCode, Antigravity, Cursor / Grok Build, plus opt-in standalone Grok CLI, Pi, and Kiro CLI). It compiles `core.md` + frontmatter `modules/` into runtime instruction files with marked-block preservation, SHA-256 receipts, and multi-machine host overrides.

**Scope boundary:** T3 Code owns threads, worktrees, and native MCP wiring; MCP gateways own remote credentials; skill managers own procedural `SKILL.md` packages; project repos own repo rules. `onefold` touches zero credentials and zero runtime auth/MCP configs.

## Verification commands (must match `.github/workflows/ci.yml`)

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
python3 scripts/check_notices.py
cargo build --release --locked && ./target/release/onefold --version
```

- **Dependency trap:** Whenever `Cargo.toml` or `Cargo.lock` changes, run `python3 scripts/check_notices.py --generate` and commit `THIRD_PARTY_NOTICES.md`. Keep dependencies minimal; MSRV is Rust **1.88** (edition 2024, uses let-chains).
- **Isolated manual run:** Never test against real `$HOME`—pass `--home "$(mktemp -d)"` (and unset `ONEFOLD_HOME`, `ONEFOLD_CONFIG_DIR`, `ONEFOLD_DATA_DIR`, `ONEFOLD_T3_STATE_DIR`).

## Change routes

- **Manifest, overlays & `host.toml`:** `src/env.rs`, `src/config.rs` (`schema`-first checks, mutually exclusive `runtimes`/`skip_runtimes`, unknown-runtime warnings, no nested `onefold.toml`/`host.toml`/`onefold.local.toml` in overlays).
- **Module frontmatter & compilation:** `src/frontmatter.rs`, `src/render.rs` (LF normalization, binary-safe `references/`, cross-OS `base_input_sha256` + `layers`, reserved marker & merge-conflict refusal, unified splice-based budgets).
- **Presence gating, T3 inspection & bridges:** `src/targets.rs`, `src/t3.rs` (read-only T3 inspection; fail-closed opt-in `link-antigravity` bridge; Codex shadow homes are NEVER write targets).
- **Safe writes, ownership & receipts:** `src/markers.rs`, `src/fs_safe.rs`, `src/receipts.rs`, `src/install.rs` (advisory `fd-lock`, atomic same-dir temp rename + Windows sharing retries, incremental receipt saves, schema downgrade refusal, `--unattended` and `--diff`).
- **Diagnostics & CLI contract:** `src/doctor.rs`, `src/why.rs`, `src/init.rs`, `src/presets.rs`, `src/error.rs`, `src/main.rs`, `tests/cli_integration.rs`.

## Non-negotiable invariants

1. **Pure safe Rust:** `#![forbid(unsafe_code)]` in `src/lib.rs` and `src/main.rs`; no `println!` panics on `BrokenPipe` (`panic = "abort"` in release).
2. **Two-root multi-machine split:** `config_dir` (`~/.config/onefold` / `%APPDATA%\onefold`) is Git-synced and secret-free; `data_dir` (`~/.local/share/onefold` / `%LOCALAPPDATA%\onefold`) holds host-only `host.toml`, `receipts.json`, `backups/`, installed `modules/`, and `writer.lock`. See `docs/multi-machine.md`.
3. **Fail-closed safety:** Refuse symlinks in target paths (`assert_safe_target`), unpaired/nested onefold markers (including in frontmatter `when:`/`inline:`), Git merge-conflict markers, Antigravity files over 24,000 bytes (`ANTIGRAVITY_RULE_BYTE_LIMIT`), receipt schema downgrades (`store.schema > CURRENT_RECEIPT_SCHEMA`), and unreceipted/externally modified targets or assets without `--adopt`/`--force`.
4. **Presence gating in tests:** `resolve_targets` skips runtimes absent on the host. Integration tests in `tests/cli_integration.rs` must seed runtime dirs (`seed_runtime_dirs` / `seed_all_runtime_dirs`), clear all `ONEFOLD_*` env vars in `run_onefold`, and gate Unix symlink assertions with `#[cfg(unix)]`.
5. **CLI/JSON contract:** Global `--json` emits one flat stdout JSON object (`report_schema: 1`, `command`, `onefold_version`, `os`, `ok`, plus `error.{kind,message,path?,hint?}` on failure) preserving `doctor --json` top-level fleet fields (`base_input_sha256`, `next_action`, `layers`). Exit codes: `doctor` uses `0` ok / `1` drift / `2` error or usage; all other commands use `0` ok / `1` error or conflict / `2` usage.
6. **Docs hygiene:** Keep `README.md`, `docs/`, and `skills/onefold/SKILL.md` focused on the current artifact—never add internal build or review archaeology.
