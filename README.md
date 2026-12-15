![onefold](assets/onefold-header.svg)

# onefold

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.88%2B-orange.svg)](Cargo.toml)

One identity, every runtime — a single-binary **portable context compiler** for coding agents.

If you bounce between **Codex, Claude Code, OpenCode, Antigravity, and Grok Build** (standalone or inside [T3 Code](https://github.com/pingdotgg/t3code)), keeping your global instructions in sync turns into copy-paste drift fast. `onefold` lets you maintain your always-loaded principles (`core.md`) and on-demand modules (`modules/`) in one folder, then compiles them into each agent's native instruction file without clobbering what you already wrote.

### What `onefold` actually writes

Each runtime instruction file gets a single managed block spliced alongside your existing rules:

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

Running `onefold install` never writes until you pass `--apply`, so you can see what'll change first:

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
- **Per-runtime scoping & real byte caps:** You can scope modules with `runtimes: [codex, claude]`, and `onefold` checks Antigravity's 24,000-byte limit before anything gets silently truncated.
- **Two-tier loading with inline axioms:** Keep `core.md` lean while putting crisp 1-line `inline:` rules in the compiled index and keeping full module bodies + `references/` on disk for agents to open when a task calls for them.
- **No clobbering, real drift checks:** Everything outside `<!-- onefold:begin -->` / `<!-- onefold:end -->` stays untouched. `onefold` takes backups before first edit or override, and SHA-256 receipts tell you whether a file is simply `outdated` (you edited your source) or `tampered` (something edited the managed block directly).

## Quick start

### Install

**Prebuilt binaries (recommended — no Rust toolchain needed):**

```sh
# macOS (arm64/x64) & Linux (x64/arm64) — verifies SHA-256 checksum
curl -fsSL https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.1/scripts/install.sh | sh
```

```powershell
# Windows (x64) — verifies SHA-256 checksum
irm https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.1/scripts/install.ps1 | iex
```

Release archives, `SHA256SUMS.txt`, and bundled third-party licenses are also on [GitHub Releases](https://github.com/0xBreadguy/onefold/releases).

**From source (Rust 1.88+ via `rustup` — distro packages like `apt` or `dnf` are often older than 1.88):**

```sh
cargo install --locked --git https://github.com/0xBreadguy/onefold --tag v0.2.1
# or from a local checkout:
cargo install --locked --path .
```

### Initialize, inspect, and apply

Start by initializing `~/.config/onefold/`. This scans your existing runtime files without touching them:

```sh
onefold init                  # neutral core.md + empty modules/
onefold init --examples       # adds editable engineering, writing, visual, and onefold operator examples
onefold init --import claude  # copies an existing runtime file into core.md (leaves the original intact)
```

> **Note on `--import`:** It copies your existing file without editing it. After `onefold install --apply`, that runtime will see the imported rules twice until you trim the unmanaged copy outside `<!-- onefold:begin --> ... <!-- onefold:end -->`. If you already have sprawling `CLAUDE.md`/`AGENTS.md` files and dozens of skills, check out **[Migrating an existing setup](docs/migrating.md)** for a practical split between `onefold`, `npx skills`, and a memory MCP.

By default, `onefold` only targets runtimes whose config directory actually exists on this machine (or that are enabled in T3 Code). If you want to skip a runtime on one host—say Grok Build already reads `~/.claude/CLAUDE.md` through its compatibility toggle—put a `host.toml` in `~/.local/share/onefold/host.toml` (`%LOCALAPPDATA%\onefold\host.toml` on Windows; create the folder first if you haven't installed yet):

```toml
skip_runtimes = ["grok"]
```

Before installing, you can inspect what every agent always loads, test which modules match a task, and see how much room you have left under Antigravity's 24,000-byte cap:

```sh
onefold render --explain
onefold why --runtime claude "restyle the settings UI layout"
onefold why --runtime codex "refactor database module"
```

(`when:` is natural-language guidance for your agents; `onefold why` uses deterministic keyword and stem matching to preview which modules line up with a task.)

Next, preview the install, inspect line-by-line diffs if you want, and apply when it looks right:

```sh
onefold install               # dry-run preview (shows preserved user lines & byte counts)
onefold install --diff        # read-only diff across blocks, modules, retirements, and bridges
onefold install --apply       # atomic writes + backups + incremental receipts
```

If you use Antigravity inside T3 Code, T3 isolates each provider profile under `~/.t3/userdata/providers/antigravity/`. You can opt in to symlinking those profiles back to `~/.gemini/config/AGENTS.md` (fail-closed — it'll never overwrite a regular file):

```sh
onefold t3 link-antigravity          # preview
onefold t3 link-antigravity --apply  # create missing symlinks
```

Check live receipts, 24 KB caps, and T3 links anytime:

```sh
onefold doctor
```

If you ever want out, `uninstall` strips `onefold`-managed blocks, owned module assets, and `onefold`-created Antigravity links while leaving your own rules, `~/.config/onefold/`, and backups untouched:

```sh
onefold uninstall             # preview
onefold uninstall --apply     # strip managed blocks, owned assets, and owned links
# remove the binary (depending on how you installed it):
rm -f ~/.local/bin/onefold    # or: cargo uninstall onefold
```

## How it works: two loading tiers, one modular layout

```text
~/.config/onefold/
├── onefold.toml         # enabled runtimes, flat overlays, T3 settings
├── core.md              # Tier 1: always loaded on every turn (keep it lean)
└── modules/             # Tier 2: on-demand, triggered by `when:`
    ├── engineering.md   # single-file module
    ├── writing.md
    └── visual/          # folder module with references/examples
        ├── module.md
        └── references/
            └── examples.md
```

Each module uses simple flat frontmatter at the top of its Markdown file:

```markdown
---
when: Designing, building, or reviewing user-facing UI, layouts, or visual polish
inline: Prefer dense tables for repeated comparison over card grids; lock one visual direction and verify rendered output directly.
runtimes: [codex, claude, antigravity] # optional; omit for all enabled runtimes
---
```

- **`when:`** tells agents when to open the full module (multiple modules can apply to one task).
- **`inline:`** (optional) puts a 1–2 line rule directly into the always-loaded index, so your sharpest judgment still lands even if an agent doesn't open the file.
- **`references/`** (optional) installs alongside `module.md` under `~/.local/share/onefold/modules/<id>/references/`. It handles Markdown, code snippets, and binary screenshots (hashed as opaque blobs).

## Where `onefold` fits in a composable stack

`onefold` is intentionally just one piece of the stack. It only handles your portable personal judgment (`#![forbid(unsafe_code)]`, zero credentials, zero edits to runtime auth or MCP configs) and stays out of every neighboring layer's lane:

| Layer | Owns | Example shape |
|---|---|---|
| **Orchestrator** | Threads, worktrees, delegation, native MCP wiring | T3 Code |
| **Personal judgment** | Slow-changing principles (`core.md`) & domain taste (`modules/` + `references/`) | **`onefold`** |
| **Procedural skills** | Multi-step tool workflows & playbooks loaded by name | `npx skills` / `SKILL.md` |
| **Durable memory** | Growing facts, session history, searchable project notes | Basic Memory / memory MCP |
| **Tool & credential gateway** | Remote APIs, OAuth/token vaults, per-action approvals | Executor / MCP servers |
| **Deterministic guardrails** | Hard command enforcement, output bounding, formatting | Shell guards, pre-tool hooks |
| **Project repo rules** | Codebase-specific architecture, build/test commands | Repo `AGENTS.md` / `CLAUDE.md` |

Two quick rules of thumb: **if it grows every week, put it in a memory MCP (not `core.md`); if it must be enforced mechanically, put it in a hook or shell guard (not Markdown prose).** See **[The composable stack](docs/stack.md)** for full boundaries and **[Migrating an existing setup](docs/migrating.md)** for an audit rubric and copy-paste migration prompt.

## Multi-machine setup

Keep `~/.config/onefold/` (`%APPDATA%\onefold` on Windows) in a secret-free Git repo, and keep `~/.local/share/onefold/` (`%LOCALAPPDATA%\onefold`) strictly local to each machine:

- **Presence-gated by default:** `onefold` skips runtimes that aren't installed on a given host instead of spraying empty dotfiles everywhere.
- **Machine-local overrides (`host.toml`):** Put host-specific overlays (like `~/work-onefold`), `runtimes` / `skip_runtimes`, or `[t3]` settings in `~/.local/share/onefold/host.toml` (`%LOCALAPPDATA%\onefold\host.toml`) so your shared `onefold.toml` stays identical across machines.
- **Sync & fleet checks:** Pull with `git -C ~/.config/onefold pull --ff-only && onefold install --apply && onefold doctor`. For headless boxes, `onefold install --apply --unattended` fails closed if a pull would require `--adopt` or retire a target. Across a fleet, `onefold doctor --json` gives you cross-OS `base_input_sha256` and `layers` digests.

See the **[Multi-machine guide](docs/multi-machine.md)** for bootstrap steps, OS scheduler templates (`systemd`, `launchd`, Windows Task Scheduler), live-session caveats, and SSH/T3 fleet auditing.

## Overlays & safety guarantees

- **Flat, content-only overlays:** Layer work or machine-specific modules via `host.toml`, `onefold.toml` (`overlays = [...]` / `[[overlays]]` with `allow_override = true`), or `--overlay <dir>`. Overlays can't carry nested manifests (`onefold.toml` / `host.toml`) or change install paths, and overriding a module replaces it whole by ID rather than doing fragile file merges.
- **Marked-block preservation:** Text and line endings outside `<!-- onefold:begin -->` / `<!-- onefold:end -->` stay untouched, existing Unix file permissions are preserved, and collision-resistant first-touch and override backups go to `~/.local/share/onefold/backups/`.
- **Incremental dual-hash receipts:** `~/.local/share/onefold/receipts.json` records local paths, backup/bridge metadata, and SHA-256 digests (`input_sha256` and per-target `block_sha256`, never source contents or secrets). Saving after each write prevents partial-apply drift and separates `outdated` config edits from `tampered` edits inside a managed block.
- **Read-only T3 safety:** Never writes into `~/.t3/userdata/providers/codex/*/shadow` (replacing a shadow symlink with a regular file breaks Codex startup), flags `~/.codex/AGENTS.override.md` shadowing, and warns when a T3 provider uses a custom `homePath`.

## Scripting & agent ergonomics

- **Consistent `--json` output:** Every subcommand (`init`, `render`, `why`, `install`, `install --diff`, `uninstall`, `doctor`, `t3 link-antigravity`) supports `--json` and prints a single flat JSON object to stdout, including structured errors (`error.kind`, `error.message`, optional `error.path`, and `error.hint`).
- **Predictable exit codes:** `onefold doctor` exits `0` (ok), `1` (drift/findings), or `2` (evaluation error or CLI usage). Every other command exits `0` (ok/preview), `1` (error, conflict, or bridge failure), or `2` (CLI usage).
- **Operator skill vs. example module:** The repo ships [skills/onefold/SKILL.md](skills/onefold/SKILL.md), and `onefold init --examples` includes the same guide as an editable `modules/onefold.md`. Pick one rather than loading both, and edit the example modules so their `inline:` rules actually reflect how you work.

## Platform notes

- **Linux, macOS, and Windows:** Pure safe Rust (`#![forbid(unsafe_code)]`), cross-platform advisory locks (`fd-lock`), atomic writes with Windows sharing-violation retries, portable case-collision and reserved-name checks, and LF-normalized text hashing.
- **Windows symlinks:** Creating file symlinks with `onefold t3 link-antigravity` requires Windows Developer Mode or elevated privileges; `onefold` reports that clearly instead of failing silently.

## License

[MIT](LICENSE) — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for crate licenses. Prebuilt release archives also include full third-party license texts in `THIRD_PARTY_LICENSES.txt`.
