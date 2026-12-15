![onefold](assets/onefold-header.svg)

# onefold

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](Cargo.toml)

One identity, every runtime — a single-binary **portable context compiler** for coding agents.

Write your always-loaded principles (`core.md`) and on-demand taste modules (`modules/`) once, and compile them into the global instruction files of **Codex, Claude Code, OpenCode, Antigravity, and Grok Build**—standalone or alongside [T3 Code](https://github.com/pingdotgg/t3code)—with explicit byte budgets, zero clobbering of existing dotfiles, and SHA-256 drift verification.

### What `onefold` actually writes

Every runtime instruction file gets one managed block spliced around your existing hand-written rules:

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

And every install starts with a read-only preview (`--apply` is always opt-in):

```text
onefold install (preview — pass --apply to write)
  runtime instruction files:
    - [append] codex:       ~/.codex/AGENTS.md (1842 B), preserved 14 existing user lines (0 modified/deleted) [backup before first edit]
    - [append] claude:      ~/.claude/CLAUDE.md (1842 B), preserved 22 existing user lines (0 modified/deleted) [backup before first edit]
    - [create] antigravity: ~/.gemini/config/AGENTS.md (1842 / 24000 B Antigravity limit)
  skipped runtimes (not present or excluded on this host):
    - grok: excluded in host.toml
```

**Why not just symlink one `AGENTS.md` everywhere?**
- **Per-runtime scoping & byte budgets:** Filter modules with `runtimes: [codex, claude]` and enforce Antigravity's 24,000-byte truncation cap before anything gets silently cut off.
- **Two-tier loading with inline axioms:** Keep `core.md` lean while shipping crisp 1-line `inline:` axioms in the index and full bodies + `references/` on disk for agents to read on demand.
- **Safe coexistence & drift receipts:** Preserves your existing rules outside `<!-- onefold:begin -->` / `<!-- onefold:end -->`, takes collision-resistant backups, and distinguishes `outdated` config edits from `tampered` external edits.

## Quick start

### Install

**Prebuilt binaries (recommended — no Rust toolchain required):**

```sh
# macOS (arm64/x64) & Linux (x64/arm64) — verifies SHA-256 checksum
curl -fsSL https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.1/scripts/install.sh | sh
```

```powershell
# Windows (x64) — verifies SHA-256 checksum
irm https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.1/scripts/install.ps1 | iex
```

Archives and `SHA256SUMS.txt` are also published on [GitHub Releases](https://github.com/0xBreadguy/onefold/releases).

**From source (Rust 1.88+ via `rustup` — distro `apt`/`dnf` Rust is often older than 1.88):**

```sh
cargo install --locked --git https://github.com/0xBreadguy/onefold --tag v0.2.1
# or from a local checkout:
cargo install --locked --path .
```

### Initialize, inspect, and apply

Initialize `~/.config/onefold/` (pick one; scans existing runtime files without modifying them):

```sh
onefold init                  # neutral core.md + empty modules/
onefold init --examples       # adds editable engineering, writing, visual, and onefold operator examples
onefold init --import claude  # copies an existing runtime file into core.md (non-destructive)
```

> Note: `--import <runtime>` leaves the original file untouched, so that runtime will see the imported rules twice after `onefold install --apply` until you trim the unmanaged copy outside `<!-- onefold:begin --> ... <!-- onefold:end -->`. Already have sprawling `CLAUDE.md`/`AGENTS.md` files and dozens of skills? See **[Migrating an existing setup](docs/migrating.md)** for what to import into `onefold` vs. keep in `npx skills` or a memory MCP.

By default, `onefold` targets every enabled runtime whose config directory exists on this machine. To exclude a runtime on one machine—for example, if Grok Build already reads `~/.claude/CLAUDE.md` via its compatibility setting—create `~/.local/share/onefold/host.toml` (`%LOCALAPPDATA%\onefold\host.toml` on Windows; run `mkdir -p ~/.local/share/onefold` first if you haven't installed yet):

```toml
skip_runtimes = ["grok"]
```

Inspect what your agent always loads, which modules match a task (deterministic keyword/stem matching against `when:`, which agents read as guidance), and what each piece costs against Antigravity's 24,000-byte limit:

```sh
onefold render --explain
onefold why --runtime claude "restyle the settings UI layout"
onefold why --runtime codex "refactor database module"
```

Preview every change before writing a byte, inspect exact line diffs across blocks and module assets, then apply with per-file atomic writes, first-touch/override backups, and incremental SHA-256 receipts:

```sh
onefold install               # dry-run preview (shows preserved user lines & byte counts)
onefold install --diff        # read-only diff (blocks, module assets, retirements, bridges)
onefold install --apply       # atomic per-file writes + backups + incremental receipts
```

If you run Antigravity inside T3 Code, bridge T3's per-instance `<profile>/config/AGENTS.md` to `~/.gemini/config/AGENTS.md` after installing (fail-closed; never overwrites a regular file):

```sh
onefold t3 link-antigravity          # preview
onefold t3 link-antigravity --apply  # create missing symlinks
```

Verify live receipts, 24 KB caps, and T3 links:

```sh
onefold doctor                # verifies receipts (outdated vs tampered), 24 KB cap, T3 links
```

Cleanly remove `onefold`-managed blocks, owned module assets, and `onefold`-created Antigravity links without touching your hand-written content (your `~/.config/onefold/` sources and `~/.local/share/onefold/backups/` remain):

```sh
onefold uninstall             # preview
onefold uninstall --apply     # strip managed blocks, owned assets, and owned links
# remove the binary (depending on how you installed it):
rm -f ~/.local/bin/onefold    # or: cargo uninstall onefold
```

## How it works: two loading tiers, one modular primitive

```text
~/.config/onefold/
├── onefold.toml         # enabled runtimes, flat overlays, T3 settings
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
- **`references/`** (optional) installs alongside `module.md` under `~/.local/share/onefold/modules/<id>/references/`—supporting Markdown, exemplary code, and binary screenshots hashed as opaque blobs.

## How onefold fits in a composable stack

`onefold` is deliberately one puzzle piece—it compiles your portable personal judgment (`#![forbid(unsafe_code)]`, zero credentials, zero edits to runtime auth/MCP configs) and stays out of every neighboring layer's way:

| Layer | Owns | Example shape |
|---|---|---|
| **Orchestrator** | Threads, worktrees, delegation, native MCP wiring | T3 Code |
| **Personal judgment** | Slow-changing principles (`core.md`) & domain taste (`modules/` + `references/`) | **`onefold`** |
| **Procedural skills** | Multi-step tool workflows & playbooks loaded by name | `npx skills` / `SKILL.md` |
| **Durable memory** | Growing facts, session history, searchable project notes | Basic Memory / memory MCP |
| **Tool & credential gateway** | Remote APIs, OAuth/token vaults, per-action approvals | Executor / MCP servers |
| **Deterministic guardrails** | Hard command enforcement, output bounding, formatting | Shell guards, pre-tool hooks |
| **Project repo rules** | Codebase-specific architecture, build/test commands | Repo `AGENTS.md` / `CLAUDE.md` |

Two rules of thumb: **if it grows every week, put it in a memory MCP (not `core.md`); if it must be enforced mechanically, put it in a hook or shell guard (not Markdown prose).** See **[The composable stack](docs/stack.md)** for boundaries and **[Migrating an existing setup](docs/migrating.md)** for a step-by-step audit rubric and copy-paste agent migration prompt.

## Multi-machine setup

Keep `~/.config/onefold/` (`%APPDATA%\onefold` on Windows) as a clean, secret-free Git repository and keep `~/.local/share/onefold/` (`%LOCALAPPDATA%\onefold`) strictly host-local:

- **Zero-config heterogeneous hosts:** By default, `onefold` presence-gates runtimes to those actually installed on the machine (existing config home or enabled T3 Code provider instance), marking absent runtimes `skipped` instead of creating unused dotfiles.
- **Host-local overrides (`<data_dir>/host.toml`):** Put machine-specific overlays (e.g., `~/work-onefold`), explicit `runtimes` / `skip_runtimes`, or `[t3]` overrides in `~/.local/share/onefold/host.toml` (`%LOCALAPPDATA%\onefold\host.toml`) so `onefold.toml` stays identical across machines and host settings never leak across sync tools.
- **Daily sync & fleet checks:** Pull with `git -C ~/.config/onefold pull --ff-only && onefold install --apply && onefold doctor`, use `onefold install --apply --unattended` for pull-only headless automation (refuses `--adopt` and retirements), and audit fleets with `onefold doctor --json` (exit `0` ok, `1` drift, `2` error, with cross-OS `base_input_sha256` and `layers`).

See the full **[Multi-machine guide](docs/multi-machine.md)** for bootstrap steps, OS scheduler templates (`systemd`, `launchd`, Windows Task Scheduler), live-session caveats, and SSH/T3 fleet auditing.

## Overlays & safety invariants

- **Flat, content-only overlays:** Put host-specific overlays in `~/.local/share/onefold/host.toml` (or shared overlays in `onefold.toml` via `overlays = [...]` / `[[overlays]]` with `allow_override = true`, or one-off `--overlay <dir>`). Overlays cannot carry nested manifests (`onefold.toml` / `host.toml`) or alter install destinations; overriding a module replaces it whole by ID (never file-level merge).
- **Marked-block preservation:** Existing text and line endings outside `<!-- onefold:begin -->` / `<!-- onefold:end -->` stay untouched (preserving existing Unix file permissions on rewritten targets), with collision-resistant first-touch and override backups under `~/.local/share/onefold/backups/`.
- **Dual-hash receipts:** `~/.local/share/onefold/receipts.json` tracks local paths, backup/bridge metadata, and SHA-256 digests (`input_sha256` and per-target `block_sha256`, never source contents or secrets), persisted incrementally per write to prevent partial-apply drift and distinguishing `outdated` config edits from `tampered` external edits inside a managed block.
- **T3-aware read-only safety:** Never writes inside `~/.t3/userdata/providers/codex/*/shadow` (where replacing a symlink with a regular file breaks Codex startup), flags `~/.codex/AGENTS.override.md` shadowing, and warns about custom per-instance `homePath` configs.

## Agent & automation ergonomics

- **Global `--json` parity:** Every subcommand (`init`, `render`, `why`, `install`, `install --diff`, `uninstall`, `doctor`, `t3 link-antigravity`) accepts `--json` and emits a single flat JSON object on stdout (including structured error envelopes with `error.kind`, `error.message`, optional `error.path`, and `error.hint`).
- **Predictable exit codes:** `onefold doctor` exits `0` (ok), `1` (drift/findings), or `2` (evaluation error or CLI usage). All other commands exit `0` (ok/preview), `1` (error, conflict, or bridge failure), or `2` (CLI usage).
- **Operator skill vs. example module:** The repo includes [skills/onefold/SKILL.md](skills/onefold/SKILL.md), and `onefold init --examples` embeds that same body as an editable `modules/onefold.md` snapshot. Pick one (either install the skill or keep `modules/onefold.md`) rather than loading both, and trim or customize the example modules so their `inline:` rules match your own taste.

## Platform notes

- **Linux, macOS, & Windows:** Pure safe Rust (`#![forbid(unsafe_code)]`), cross-platform advisory locking (`fd-lock`), atomic replace with Windows sharing-violation retries, portable case-collision / reserved-name checks, and CRLF-normalized text hashing.
- **Windows symlink note:** Creating single-file symlinks via `onefold t3 link-antigravity` requires Windows Developer Mode or elevated privileges; `onefold` reports that prerequisite clearly instead of failing silently.

## License

[MIT](LICENSE) — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for crate licenses (prebuilt release archives also bundle full third-party license texts in `THIRD_PARTY_LICENSES.txt`).
