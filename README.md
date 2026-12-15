<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/onefold-hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/onefold-hero-light.svg">
  <img alt="onefold compiles one core.md and on-demand modules folder into five native coding-agent instruction files while preserving existing user lines" src="assets/onefold-hero-dark.svg" width="100%">
</picture>

# onefold

[![Release](https://img.shields.io/badge/release-v0.2.1-E85D3F?style=flat-square&labelColor=0D0E11)](https://github.com/0xBreadguy/onefold/releases)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%C2%B7%20Linux%20%C2%B7%20Windows-262933?style=flat-square&labelColor=0D0E11)](https://github.com/0xBreadguy/onefold/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-262933?style=flat-square&labelColor=0D0E11)](LICENSE)

**Write your coding rules once. Every agent reads them.**

Tell Claude Code how you like your code written. Open Codex, OpenCode, Antigravity, or Grok Build tomorrow and bring those same rules with you — without clobbering the instructions you've already tuned in each tool. `onefold` is a single-binary portable context compiler that works standalone or alongside [T3 Code](https://github.com/pingdotgg/t3code).

[How it works](#how-it-works) · [Why not symlink?](#why-not-just-symlink-one-file) · [Get started](#get-started) · [Migrate an existing setup](docs/migrating.md)

---

## Your existing files stay yours

The first question anyone asks before pointing a tool at their `~/.claude/CLAUDE.md` is simple: **is this going to mess up the rules I've spent months tuning?**

No. `onefold` only writes inside its own `<!-- onefold:begin -->` / `<!-- onefold:end -->` markers. Everything you already wrote stays untouched, line endings and Unix permissions stay intact, and a backup is saved before the first edit.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/onefold-splice-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/onefold-splice-light.svg">
  <img alt="Before and after comparison of CLAUDE.md showing existing user lines staying stationary while onefold splices, updates, and cleanly removes its managed block" src="assets/onefold-splice-dark.svg" width="100%">
</picture>

Every install previews first (`--apply` is always opt-in):

```text
onefold install (preview — pass --apply to write)
  runtime instruction files:
    - [create] codex:       ~/.codex/AGENTS.md (2242 B)
    - [append] claude:      ~/.claude/CLAUDE.md (2309 B)
                            preserved 4 existing user lines (0 modified/deleted)
                            [backup before first edit]
    - [create] antigravity: ~/.gemini/config/AGENTS.md (2242 / 24000 B Antigravity limit)
  skipped runtimes:
    - [skipped] grok:       skipped by `skip_runtimes` in ~/.local/share/onefold/host.toml
```

---

## How it works

Instead of cramming every preference and checklist into one giant always-loaded file, `onefold` splits your judgment into two tiers:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/onefold-architecture-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/onefold-architecture-light.svg">
  <img alt="Two-tier architecture diagram showing always-loaded core.md and module index flowing into the managed block, on-demand module bodies and references staying on disk at zero upfront cost, and a to-scale 24,000-byte Antigravity budget ruler" src="assets/onefold-architecture-dark.svg" width="100%">
</picture>

- **Tier 1 (`core.md`)** stays lean and gets compiled into every enabled agent's global file.
- **Tier 2 (`modules/`)** holds your deeper domain taste — checklists, code examples, and reference screenshots — and stays on disk at **0 bytes upfront** until an agent opens it.

Each module declares simple flat frontmatter at the top of its Markdown file:

```markdown
---
when: Designing, building, or reviewing user-facing UI, layouts, or visual polish
inline: Prefer dense tables for repeated comparison over card grids; verify rendered output directly.
runtimes: [codex, claude, antigravity] # optional; omit for all enabled runtimes
---
```

- **`when:`** tells agents when to open the full module (natural-language guidance; `onefold why` previews matches deterministically).
- **`inline:`** (optional) puts a 1–2 line rule directly into the always-loaded index so your sharpest taste still lands even if an agent skips opening the file.
- **`references/`** (optional) installs alongside `module.md` and hashes both text and binary screenshots with SHA-256.

<details>
<summary><strong>See the exact compiled Markdown <code>onefold</code> writes</strong></summary>

Captured directly from `onefold init --examples && onefold render --runtime claude`:

```markdown
<!-- onefold:begin -->
# Core context

Keep this file lean—it is loaded on every turn across every enabled runtime. Put domain-specific judgment, aesthetics, and detailed examples into `modules/`.

- Lead with the outcome, verification status, and any real uncertainty.
- Inspect the repository and existing files before asking the user to repeat context.
- Preserve existing work and unrelated edits. Ask before destructive or external actions that are not already authorized.
- Verify changes against actual command exit codes and observable behavior rather than assumptions.

# On-demand context modules

Multiple modules may apply to a single task. Load every relevant module with your file-read tool before starting:

- **engineering** — *when:* Designing architecture, refactoring modules, or reviewing code changes
  Introduce an abstraction only when independent implementations actually vary; keep tests focused on behavior rather than mirroring implementation details.
  *read:* `~/.local/share/onefold/modules/engineering.md`
- **onefold** — *when:* Inspecting, updating, diffing, or auditing the user's persistent onefold instructions, taste modules, or multi-machine setup
  Edit shared rules in ~/.config/onefold/ and host overrides in ~/.local/share/onefold/host.toml; run `onefold install --diff` before `--apply` and verify with `onefold doctor --json`.
  *read:* `~/.local/share/onefold/modules/onefold.md`
- **visual** — *when:* Designing, building, or reviewing user-facing UI, landing pages, dashboards, or visual layouts
  Prefer dense tables for repeated comparison over card grids; lock one coherent visual direction before coding and verify rendered output directly.
  *read:* `~/.local/share/onefold/modules/visual/module.md` (+ 1 reference file(s) in `~/.local/share/onefold/modules/visual/references`)
- **writing** — *when:* Writing READMEs, technical explanations, commit messages, PR descriptions, or UI copy
  Lead with the concrete outcome; lead with uncertainty when evidence is incomplete; prefer plain verbs over corporate filler.
  *read:* `~/.local/share/onefold/modules/writing.md`
<!-- onefold:end -->
```

</details>

---

## Why not just symlink one file?

| What goes wrong with symlinks | What `onefold` does instead |
|---|---|
| Every agent gets identical prose, even tool-specific quirks | Scope modules per agent with `runtimes: [codex, claude]` and skip runtimes per machine in `host.toml`. |
| Antigravity silently truncates files past 24,000 bytes | Checks total projected size (your rules + managed block) before writing and fails closed if you're over. |
| One mega-file bloats every turn with rules you rarely need | Splits lean `core.md` + 1-line `inline:` axioms from on-demand `modules/` and `references/`. |
| No warning when a tool or script edits your file behind your back | Tracks incremental SHA-256 receipts so `onefold doctor` distinguishes `outdated` config edits from `tampered` direct edits. |

---

## Get started

### 1. Install the binary (no Rust toolchain needed)

```sh
# macOS (arm64/x64) & Linux (x64/arm64) — verifies SHA-256 checksum
curl -fsSL https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.1/scripts/install.sh | sh
```

```powershell
# Windows (x64) — verifies SHA-256 checksum
irm https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.1/scripts/install.ps1 | iex
```

<details>
<summary><strong>Build from source (Rust 1.88+) or download release archives manually</strong></summary>

Install Rust 1.88+ via `rustup` (distro `apt`/`dnf` packages are often older), then:

```sh
cargo install --locked --git https://github.com/0xBreadguy/onefold --tag v0.2.1
# or from a local checkout:
cargo install --locked --path .
```

Prebuilt archives, `SHA256SUMS.txt`, and bundled third-party licenses are also available on [GitHub Releases](https://github.com/0xBreadguy/onefold/releases).

</details>

### 2. Set it up — pick your style

**Option A: Paste this straight into Claude Code, Codex, or T3 Code**

```text
Install onefold from https://github.com/0xBreadguy/onefold, run `onefold init --examples` and `onefold install --diff`, show me the preview, and wait for my OK before running `onefold install --apply`.
```

**Option B: Run it yourself (preview first, apply when it looks right)**

```sh
# Create starter files and preview every diff (writes nothing to agent files)
onefold init --examples
onefold install --diff
```

Happy with the preview? Apply atomically and verify:

```sh
onefold install --apply
onefold doctor
```

> **Changed your mind?** Run `onefold uninstall` to preview removing every managed block, owned module asset, and owned T3 link. Your own rules, `~/.config/onefold/`, and backups stay untouched. Already have a big `CLAUDE.md` or `AGENTS.md` you want to migrate? Start with **[Migrating an existing setup](docs/migrating.md)**.

---

## One setup, multiple machines

`onefold` keeps portable rules strictly separate from host-local state, so one private Git repo works across macOS, Linux, Windows, and headless boxes without hostname branches:

| Synced with Git (`~/.config/onefold/`) | Stays on each machine (`~/.local/share/onefold/`) |
|---|---|
| `onefold.toml` (shared runtimes & overlays) | `host.toml` (`skip_runtimes`, work overlays, `[t3]` overrides) |
| `core.md` (Tier 1 principles) | `modules/` (installed Tier 2 bodies & `references/`) |
| `modules/` (Tier 2 source & `references/`) | `receipts.json` (local paths & SHA-256 tamper/drift receipts) |
| `.gitattributes` (cross-OS LF & binary safety) | `backups/` (collision-resistant first-touch & override backups) |

By default, `onefold` presence-gates runtimes to what's actually installed on that host (or enabled in T3 Code), skipping absent runtimes instead of spraying unused dotfiles. See the **[Multi-machine guide](docs/multi-machine.md)** for `systemd`/`launchd`/Windows schedulers, `--unattended` pulls, and fleet checks.

---

## Where `onefold` fits

`onefold` is intentionally one sharp puzzle piece — pure safe Rust (`#![forbid(unsafe_code)]`), zero credentials, and zero edits to runtime auth, MCP configs, or Codex shadow homes. Your repo keeps its own `AGENTS.md`/`CLAUDE.md`, your skill manager (`npx skills`) keeps procedural workflows, your memory MCP keeps growing facts, and T3 Code keeps orchestration and native MCP wiring.

Two quick rules of thumb: **if it grows every week, put it in a memory MCP (not `core.md`); if it must be enforced mechanically, put it in a hook or shell guard (not Markdown prose).** Read the full boundary breakdown in **[The composable stack](docs/stack.md)**.

<details>
<summary><strong>See every file <code>onefold</code> reads and writes</strong></summary>

- **Reads:** `~/.config/onefold/` (`onefold.toml`, `core.md`, `modules/`), `~/.local/share/onefold/host.toml`, any configured flat overlays, and (read-only) `~/.t3/userdata/settings.json` + Codex shadow homes.
- **Writes (only on `--apply`):** marked blocks inside native global instruction files (`~/.codex/AGENTS.md`, `~/.claude/CLAUDE.md`, `~/.config/opencode/AGENTS.md`, `~/.gemini/config/AGENTS.md`, `~/.grok/GROK.md`), installed Tier 2 assets under `~/.local/share/onefold/modules/`, backups under `~/.local/share/onefold/backups/`, and receipts in `~/.local/share/onefold/receipts.json`.
- **Opt-in only (`onefold t3 link-antigravity --apply`):** symlinks T3 Antigravity profile homes back to `~/.gemini/config/AGENTS.md` (fail-closed; never overwrites regular files; cleanly removed on uninstall or Antigravity retirement).

</details>

---

## Guides by situation

- **Just getting started?** → **[Getting started & CLI guide](docs/getting-started.md)** (`--import`, `host.toml`, `render --explain`, `why`, `install --diff`, T3 Antigravity bridge, `--json` & exit codes, `uninstall`)
- **Already have a sprawling `CLAUDE.md` or `AGENTS.md`?** → **[Migrating an existing setup](docs/migrating.md)** (audit rubric + copy-paste agent migration prompt)
- **Syncing across laptops, desktops, and servers?** → **[Multi-machine guide](docs/multi-machine.md)** (Git workflow, `host.toml`, OS schedulers, cross-OS fleet digests)
- **Wondering what belongs in `onefold` vs. skills, memory, or hooks?** → **[The composable stack](docs/stack.md)**

## License

[MIT](LICENSE) — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for crate licenses. Prebuilt release archives also bundle full third-party license texts in `THIRD_PARTY_LICENSES.txt`.
