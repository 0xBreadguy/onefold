<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/kith-lockup-dark.svg" />
  <source media="(prefers-color-scheme: light)" srcset="assets/kith-lockup-light.svg" />
  <img alt="kith" src="assets/kith-lockup-light.svg" width="176" height="64" />
</picture>

# kith

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](Cargo.toml)

*Now kith.* — a single-binary **portable context compiler** for [T3 Code](https://github.com/pingdotgg/t3code).

`kith` compiles your always-loaded principles (`core.md`) and on-demand judgment modules (`modules/`) into the global instruction files of Codex, Claude Code, OpenCode, Antigravity, and Grok Build—with explicit byte-budget visibility, zero clobbering of existing dotfiles, and real drift verification.

## What kith owns (and doesn't)

- **T3 Code owns:** threads, worktrees, provider orchestration, delegation, and native MCP wiring.
- **MCP gateways & skill managers own:** remote MCP token vaulting/approvals (e.g., Executor) and procedural skill packages (`npx skills` / `SKILL.md`).
- **Project repositories own:** codebase-specific architecture, commands, and repo rules.
- **`kith` owns:** your portable personal judgment, operating principles, and taste—getting the right parts into the right runtime at the right time. `#![forbid(unsafe_code)]`, zero credentials, and zero edits to runtime auth/MCP configs.

## How it works: two loading tiers, one modular primitive

```text
~/.config/kith/
├── kith.toml            # enabled runtimes, flat overlays, T3 settings
├── core.md              # Tier 1: always loaded on every turn (keep lean)
└── modules/             # Tier 2: on-demand, triggered by `when:`
    ├── engineering.md   # single-file module
    ├── writing.md
    └── visual/          # folder module with references/examples
        ├── module.md
        └── references/
            └── examples.md
```

Every module declares strict flat frontmatter right at the top of its Markdown file:

```markdown
---
when: Designing, building, or reviewing user-facing UI, layouts, or visual polish
inline: Prefer dense tables for repeated comparison over card grids; lock one visual direction and verify rendered output directly.
runtimes: [codex, claude, antigravity] # optional; omit for all enabled runtimes
---
```

- **`when:`** tells agents when to load the full module (multiple modules can trigger on the same task).
- **`inline:`** (optional) ships a crisp 1–2 line axiom directly in the compiled index so your sharpest judgment is always in context even if an agent skips opening the file.
- **`references/`** (optional) installs alongside `module.md` under `~/.local/share/kith/modules/<id>/references/`—supporting Markdown, exemplary code, and binary screenshots hashed as opaque blobs.

## Quick start

Build from source (Rust 1.85+):

```sh
cargo install --path .
```

Initialize `~/.config/kith/` (scans existing runtime files without modifying them):

```sh
kith init                  # neutral core.md + empty modules/
kith init --examples       # adds editable engineering, writing, and visual taste examples
kith init --import claude  # copies an existing runtime file into core.md (non-destructive)
```

Inspect what your agent always knows, what it can discover, and what each piece costs against Antigravity's 24,000-byte limit:

```sh
kith render --explain
kith why "restyle the settings UI layout"
kith why --runtime claude "refactor database module"
```

Preview every change before writing a byte, then apply atomically with first-touch backups and SHA-256 receipts:

```sh
kith install               # dry-run preview (shows preserved user lines & byte counts)
kith install --apply       # atomic write + backups + receipts
kith doctor                # verifies receipts (outdated vs tampered), 24 KB cap, T3 links
```

If you run Antigravity inside T3 Code, bridge T3's per-instance `<profile>/config/AGENTS.md` to `~/.gemini/config/AGENTS.md` (fail-closed; never overwrites a regular file):

```sh
kith t3 link-antigravity          # preview
kith t3 link-antigravity --apply  # create missing symlinks
```

Cleanly remove `kith`-managed blocks without touching your hand-written content:

```sh
kith uninstall             # preview
kith uninstall --apply     # strip managed blocks and owned module assets
```

## Overlays & safety invariants

- **Flat, content-only overlays:** Add `overlays = ["~/private-kith"]` (or `[[overlays]]` with `allow_override = true`) in `kith.toml`, or pass `--overlay <dir>`. Overlays cannot carry a nested `kith.toml` or alter install destinations; overriding a module replaces it whole by ID (never file-level merge).
- **Marked-block preservation:** Existing text outside `<!-- kith:begin -->` / `<!-- kith:end -->` stays untouched, with automatic first-touch backups under `~/.local/share/kith/backups/`.
- **Dual-hash receipts:** `~/.local/share/kith/receipts.json` stores hashes only (`input_sha256` and per-target `block_sha256`), distinguishing `outdated` config edits from `tampered` external edits inside a managed block.
- **T3-aware read-only safety:** Never writes inside `~/.t3/userdata/providers/codex/*/shadow` (where replacing a symlink with a regular file breaks Codex startup), flags `~/.codex/AGENTS.override.md` shadowing, and warns about custom per-instance `homePath` configs.

## Platform notes

- **Linux, macOS, & Windows:** Pure safe Rust (`#![forbid(unsafe_code)]`), cross-platform advisory locking (`fd-lock`), atomic replace with Windows sharing-violation retries, and CRLF-normalized text hashing.
- **Windows symlink note:** Creating single-file symlinks via `kith t3 link-antigravity` requires Windows Developer Mode or elevated privileges; `kith` reports that prerequisite clearly instead of failing silently.

## License

[MIT](LICENSE) — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for crate licenses.
