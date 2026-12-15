![onefold](assets/onefold-header.svg)

# onefold

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](Cargo.toml)

**One identity, every runtime** — a single-binary portable context compiler for coding agents.

If you bounce between **Codex, Claude Code, OpenCode, Antigravity, and Grok Build** (standalone or inside [T3 Code](https://github.com/pingdotgg/t3code)), keeping your global instructions in sync turns into copy-paste drift fast. `onefold` lets you maintain your always-loaded principles (`core.md`) and on-demand taste modules (`modules/`) in one folder, then compiles them into each agent's native global instruction file without clobbering what you already wrote.

## How it works

```text
~/.config/onefold/  (one secret-free Git repo)
├── onefold.toml            enabled runtimes, overlays, T3 settings
├── core.md                 Tier 1: always loaded on every turn (keep lean)
└── modules/                Tier 2: on-demand, triggered by `when:`
    ├── engineering.md      single-file module
    └── visual/             folder module with examples/screenshots
        ├── module.md
        └── references/
               │
               ▼  onefold install --apply
┌───────────────────────────────────────────────────────────────────┐
│ Native global instruction files (spliced inside managed markers)  │
│  • ~/.codex/AGENTS.md            • ~/.claude/CLAUDE.md            │
│  • ~/.config/opencode/AGENTS.md  • ~/.gemini/config/AGENTS.md     │
│  • ~/.grok/GROK.md                                                │
├───────────────────────────────────────────────────────────────────┤
│ ~/.local/share/onefold/  (host-local, never synced)               │
│  • modules/      installed Tier 2 bodies & references/            │
│  • host.toml     per-machine overrides & skip_runtimes            │
│  • receipts.json SHA-256 drift & tamper receipts                  │
│  • backups/      collision-resistant first-touch & override backups│
└───────────────────────────────────────────────────────────────────┘
```

### Two loading tiers, one modular primitive

Rather than dumping everything into one giant prompt file, `onefold` splits your context into two tiers:

- **Tier 1 (`core.md`)** is always compiled into every agent's global instruction file. Keep it lean.
- **Tier 2 (`modules/`)** stays on disk under `~/.local/share/onefold/modules/` and gets indexed inside the compiled block using flat frontmatter at the top of each Markdown file:

```markdown
---
when: Designing, building, or reviewing user-facing UI, layouts, or visual polish
inline: Prefer dense tables for repeated comparison over card grids; lock one visual direction and verify rendered output directly.
runtimes: [codex, claude, antigravity] # optional; omit for all enabled runtimes
---
```

- **`when:`** tells agents when to open the full module (multiple modules can apply to a task).
- **`inline:`** (optional) puts a crisp 1–2 line rule right into the always-loaded index so your sharpest judgment still lands even if an agent doesn't open the file.
- **`references/`** (optional) installs alongside `module.md`, supporting Markdown, exemplary code, and binary screenshots hashed as opaque blobs.

### What `onefold` actually writes

Each runtime instruction file gets a single managed block spliced around whatever hand-written rules you already have:

```markdown
<!-- onefold:begin -->
# Core principles
Lead with the outcome. Verify behavior with real checks before claiming done.

## On-demand context modules
When a task matches a module below, read the full module file before acting:

- **engineering** — when: Designing, implementing, refactoring, or debugging code
  > Prefer direct, small abstractions over premature indirection; fail closed on invalid state.
  *read:* `/Users/you/.local/share/onefold/modules/engineering.md`
- **visual** — when: Designing, building, or reviewing user-facing UI or visual polish
  > Prefer dense tables for repeated comparison over card grids; verify rendered output directly.
  *read:* `/Users/you/.local/share/onefold/modules/visual/module.md` *(+references)*
<!-- onefold:end -->
```

And `onefold install` always previews first (`--apply` is opt-in):

```text
onefold install (preview — pass --apply to write)
  runtime instruction files:
    - [append] codex:       ~/.codex/AGENTS.md (1842 B), preserved 14 existing user lines (0 modified/deleted) [backup before first edit]
    - [append] claude:      ~/.claude/CLAUDE.md (1842 B), preserved 22 existing user lines (0 modified/deleted) [backup before first edit]
    - [create] antigravity: ~/.gemini/config/AGENTS.md (1842 / 24000 B Antigravity limit)
  skipped runtimes (not present or excluded on this host):
    - grok: excluded in host.toml
```

## Why not just symlink one `AGENTS.md` everywhere?

- **Per-runtime scoping & real byte caps:** Scope modules to specific agents with `runtimes: [codex, claude]`, and enforce Antigravity's 24,000-byte limit before anything gets silently truncated.
- **Two-tier loading with inline axioms:** Keep your always-loaded footprint small while shipping 1-line `inline:` axioms in the index and full bodies + `references/` on disk.
- **Safe coexistence & drift checks:** Existing text, line endings, and Unix permissions outside `<!-- onefold:begin -->` / `<!-- onefold:end -->` stay untouched. `onefold` backs up files before first edit or override, and incremental SHA-256 receipts separate `outdated` source changes from `tampered` direct edits.

## Where `onefold` fits in a composable stack

`onefold` is intentionally just one piece of the stack. It's pure safe Rust (`#![forbid(unsafe_code)]`), touches zero credentials or runtime auth/MCP configs, and stays out of every neighboring layer's lane:

| Layer | Owns | Example shape |
|---|---|---|
| **Orchestrator** | Threads, worktrees, delegation, native MCP wiring | T3 Code |
| **Personal judgment** | Slow-changing principles (`core.md`) & domain taste (`modules/` + `references/`) | **`onefold`** |
| **Procedural skills** | Multi-step tool workflows & playbooks loaded by name | `npx skills` / `SKILL.md` |
| **Durable memory** | Growing facts, session history, searchable project notes | Basic Memory / memory MCP |
| **Tool & credential gateway** | Remote APIs, OAuth/token vaults, per-action approvals | Executor / MCP servers |
| **Deterministic guardrails** | Hard command enforcement, output bounding, formatting | Shell guards, pre-tool hooks |
| **Project repo rules** | Codebase-specific architecture, build/test commands | Repo `AGENTS.md` / `CLAUDE.md` |

Two quick rules of thumb: **if it grows every week, put it in a memory MCP (not `core.md`); if it must be enforced mechanically, put it in a hook or shell guard (not Markdown prose).**

## Built for real multi-machine setups

- **Portable config vs. host-local state:** Sync `~/.config/onefold/` (`%APPDATA%\onefold`) with Git across Linux, macOS, and Windows. Keep `~/.local/share/onefold/` (`%LOCALAPPDATA%\onefold`) local to each machine for `host.toml`, `receipts.json`, installed modules, and backups.
- **Presence-gated by default:** `onefold` only writes to runtimes actually present on the machine (or enabled in T3 Code), skipping the rest instead of spraying unused dotfiles.
- **Flat, content-only overlays:** Layer work or machine-specific modules via `host.toml`, `onefold.toml`, or `--overlay <dir>` without nested manifests or fragile file merges.
- **First-class read-only T3 Code awareness:** Never writes into Codex shadow homes, flags `~/.codex/AGENTS.override.md` shadowing, warns on custom `homePath` configs, and offers an opt-in, receipt-tracked bridge for T3 Antigravity profiles.

## Get started

**Install a prebuilt binary (no Rust toolchain needed):**

```sh
# macOS (arm64/x64) & Linux (x64/arm64) — verifies SHA-256 checksum
curl -fsSL https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.1/scripts/install.sh | sh
```

```powershell
# Windows (x64) — verifies SHA-256 checksum
irm https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.1/scripts/install.ps1 | iex
```

*(Or build from source with Rust 1.88+: `cargo install --locked --git https://github.com/0xBreadguy/onefold --tag v0.2.1`. Archives and `SHA256SUMS.txt` are on [GitHub Releases](https://github.com/0xBreadguy/onefold/releases).)*

**Initialize, preview, apply, and verify:**

```sh
onefold init --examples     # creates ~/.config/onefold/ with editable starter modules
onefold install             # dry-run preview (writes nothing)
onefold install --apply     # atomic writes + backups + incremental receipts
onefold doctor              # verifies receipts, 24 KB cap, and T3 links
```

## Documentation

- **[Getting started & CLI guide](docs/getting-started.md)** — `--import`, `host.toml` (`skip_runtimes`), `render --explain`, `why`, `install --diff`, T3 Antigravity bridging, `--json` & exit codes, and `uninstall`.
- **[The composable stack](docs/stack.md)** — boundaries between `onefold`, T3 Code, `npx skills`, memory MCPs, gateways, and shell guards.
- **[Migrating an existing setup](docs/migrating.md)** — step-by-step audit rubric and copy-paste agent prompt for consolidating existing `CLAUDE.md`/`AGENTS.md` files.
- **[Multi-machine guide](docs/multi-machine.md)** — Git sync across Linux, macOS, Windows, and headless boxes, `host.toml`, OS scheduler templates, and fleet checks.

## License

[MIT](LICENSE) — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for crate licenses. Prebuilt release archives also include full third-party license texts in `THIRD_PARTY_LICENSES.txt`.
