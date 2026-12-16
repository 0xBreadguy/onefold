<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/onefold-hero-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/onefold-hero-light.svg">
  <img alt="onefold compiles your personal preferences, voice, and domain taste from one folder and fans them out across Claude Code, Codex, OpenCode, Antigravity, and Grok Build while keeping existing rules intact" src="assets/onefold-hero-dark.svg" width="100%">
</picture>

# onefold

[![Release](https://img.shields.io/badge/release-v0.2.2-E85D3F?style=flat-square&labelColor=0D0E11)](https://github.com/0xBreadguy/onefold/releases)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%C2%B7%20Linux%20%C2%B7%20Windows-262933?style=flat-square&labelColor=0D0E11)](https://github.com/0xBreadguy/onefold/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-262933?style=flat-square&labelColor=0D0E11)](LICENSE)

**One preferences and identity layer for every AI harness you run.**

You've probably already spent real time dialing in how you like your AI to work inside `CLAUDE.md` or `AGENTS.md`: your tone, your standards, what to verify, what annoys you. Now tools like [T3 Code](https://github.com/pingdotgg/t3code) make it effortless to bounce between **Claude Code, Codex, OpenCode, Antigravity, and Grok Build** for coding, writing, design, research, or ops. Without a shared layer, every harness drifts into its own stale copy.

`onefold` fixes that. Pull in the rules you already wrote (or start clean), keep your core principles and domain taste in one folder, and fan them out consistently to every harness on every machine you use.

[How it works](#how-it-works) · [Why not just symlink?](#why-not-just-symlink-one-file) · [Get started](#get-started) · [Bring your existing setup](docs/migrating.md)

---

## Fan out your setup without losing what you already tuned

When you point `onefold` at your machine, it doesn't ask you to throw away what you've already built. You can import an existing file (`onefold init --import claude`) or keep per-tool rules right where they are. `onefold` only writes inside its own `<!-- onefold:begin -->` / `<!-- onefold:end -->` markers, preserves your line endings and permissions, and saves a backup before touching anything for the first time.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/onefold-splice-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/onefold-splice-light.svg">
  <img alt="Animated view of CLAUDE.md showing your existing rules staying untouched while onefold installs, updates in place, and cleanly removes its managed block" src="assets/onefold-splice-dark.svg" width="100%">
</picture>

Every install previews first (`--apply` is always opt-in):

```text
onefold install (preview - pass --apply to write)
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

Most people end up stuffing everything (writing style, UI taste, engineering habits, edge cases) into one giant prompt file that burns context on every single turn. `onefold` splits your setup into two tiers instead:

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/onefold-architecture-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/onefold-architecture-light.svg">
  <img alt="Two-tier architecture showing lean always-loaded core rules and module index versus zero-upfront-cost on-demand modules and references, plus a to-scale 24,000-byte Antigravity budget bar" src="assets/onefold-architecture-dark.svg" width="100%">
</picture>

- **Tier 1 (`core.md`)** holds your short, universal defaults and gets compiled into every enabled harness.
- **Tier 2 (`modules/`)** holds deeper domain taste (writing voice, visual standards, code review checklists, reference examples, screenshots). Those files sit on disk at **0 bytes upfront** until an agent actually needs them.

Each module just has a tiny frontmatter header at the top of its Markdown file:

```markdown
---
when: Designing, building, or reviewing user-facing UI, layouts, or visual polish
inline: Prefer dense tables for repeated comparison over card grids; verify rendered output directly.
runtimes: [codex, claude, antigravity] # optional; omit to include in every enabled harness
---
```

- **`when:`** tells your agents when to open the full module. (`onefold why` lets you test matches deterministically before installing.)
- **`inline:`** (optional) puts a 1-2 line rule right in the always-loaded index, so your sharpest preferences still stick even if an agent skips opening the file.
- **`references/`** (optional) travels right alongside `module.md` and handles both text examples and binary screenshots, verified by SHA-256.

<details>
<summary><strong>See the exact compiled Markdown <code>onefold</code> writes</strong></summary>

Captured straight from `onefold init --examples && onefold render --runtime claude`:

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

| What breaks with symlinks | What `onefold` does instead |
|---|---|
| Every harness gets the exact same prose, even tool-specific quirks | Scope modules per harness with `runtimes: [codex, claude]` and skip harnesses per machine in `host.toml`. |
| Antigravity silently chops off anything past 24,000 bytes | Checks the full projected size (your existing rules + managed block) before writing and stops you if you're over. |
| One mega-file bloats every turn with rules you only need occasionally | Splits lean `core.md` + 1-line `inline:` rules from on-demand `modules/` and `references/`. |
| No idea when something edits your file behind your back | Tracks incremental SHA-256 receipts so `onefold doctor` tells you whether a file is just `outdated` (you edited source) or `tampered` (edited directly). |

---

## Get started

### 1. Install the binary (no Rust toolchain needed)

```sh
# macOS (arm64/x64) & Linux (x64/arm64) - verifies SHA-256 checksum
curl -fsSL https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.2/scripts/install.sh | sh
```

```powershell
# Windows (x64) - verifies SHA-256 checksum
irm https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.2/scripts/install.ps1 | iex
```

<details>
<summary><strong>Build from source (Rust 1.88+) or grab release archives manually</strong></summary>

Install Rust 1.88+ via `rustup` (distro `apt`/`dnf` packages are often older), then:

```sh
cargo install --locked --git https://github.com/0xBreadguy/onefold --tag v0.2.2
# or from a local checkout:
cargo install --locked --path .
```

Prebuilt archives, `SHA256SUMS.txt`, and bundled third-party licenses live on [GitHub Releases](https://github.com/0xBreadguy/onefold/releases).

</details>

### 2. Set it up (pick your style)

**Option A: Paste this straight into Claude Code, Codex, or T3 Code**

```text
Install onefold from https://github.com/0xBreadguy/onefold, run `onefold init --examples` (or `--import claude` if I already have a CLAUDE.md), show me `onefold install --diff`, and wait for my OK before running `onefold install --apply`.
```

**Option B: Run it yourself (preview first, apply when it looks right)**

```sh
# Pull in your existing CLAUDE.md, or start with editable examples:
onefold init --import claude   # or: onefold init --examples
onefold install --diff         # read-only preview of every change
```

Looks good? Apply it and verify:

```sh
onefold install --apply
onefold doctor
```

> **Want out later?** Run `onefold uninstall` to preview stripping every managed block, owned module, and owned T3 link. Your own rules, `~/.config/onefold/`, and backups stay right where they are. Already sitting on a big `CLAUDE.md` or `AGENTS.md`? Start with **[Migrating an existing setup](docs/migrating.md)**.

---

## One setup, every machine

`onefold` splits portable rules from host-local state so one private Git repo works cleanly across macOS, Linux, Windows, and headless boxes with zero hostname hacks:

| Synced with Git (`~/.config/onefold/`) | Stays local on each machine (`~/.local/share/onefold/`) |
|---|---|
| `onefold.toml` (shared harnesses & overlays) | `host.toml` (`skip_runtimes`, work overlays, `[t3]` settings) |
| `core.md` (Tier 1 principles) | `modules/` (installed Tier 2 bodies & `references/`) |
| `modules/` (Tier 2 source & `references/`) | `receipts.json` (local paths & SHA-256 tamper/drift receipts) |
| `.gitattributes` (cross-OS LF & binary safety) | `backups/` (collision-resistant first-touch & override backups) |

By default, `onefold` only writes to harnesses actually installed on that machine (or enabled in T3 Code), skipping the rest instead of spraying empty dotfiles around your home directory. Check out the **[Multi-machine guide](docs/multi-machine.md)** for `systemd`/`launchd`/Windows schedulers, `--unattended` pulls, and fleet checks.

---

## Where `onefold` fits

`onefold` is intentionally one focused layer. It's pure safe Rust (`#![forbid(unsafe_code)]`), touches zero credentials, and never modifies runtime auth, MCP configs, or Codex shadow homes. Your repo keeps its own `AGENTS.md`/`CLAUDE.md`, your skill manager (`npx skills`) keeps procedural workflows, your memory MCP keeps growing facts, and T3 Code keeps orchestration and MCP wiring.

Two simple rules of thumb: **if it grows every week, put it in a memory MCP (not `core.md`); if it has to be enforced mechanically, put it in a hook or shell guard (not Markdown prose).** See **[The composable stack](docs/stack.md)** for the full breakdown.

<details>
<summary><strong>See every file <code>onefold</code> reads and writes</strong></summary>

- **Reads:** `~/.config/onefold/` (`onefold.toml`, `core.md`, `modules/`), `~/.local/share/onefold/host.toml`, any configured flat overlays, and (read-only) `~/.t3/userdata/settings.json`, Codex shadow homes, `~/.grok/config.toml` `[compat]` flags, and `~/.config/opencode/opencode.json` `instructions` entries (for duplicate-load diagnostics).
- **Writes (only on `--apply`):** marked blocks inside native global instruction files (`~/.codex/AGENTS.md`, `~/.claude/CLAUDE.md`, `~/.config/opencode/AGENTS.md`, `~/.gemini/config/AGENTS.md`, `~/.cursor/rules/onefold.mdc` with `alwaysApply: true`, plus opt-in `~/.grok/AGENTS.md`, `~/.pi/agent/AGENTS.md`, `~/.kiro/steering/onefold.md`, and any `[[extra_homes]]` declared in `host.toml`), installed Tier 2 assets under `~/.local/share/onefold/modules/`, backups under `~/.local/share/onefold/backups/`, and receipts in `~/.local/share/onefold/receipts.json`.
- **Opt-in only (`onefold t3 link-antigravity --apply`):** symlinks T3 Antigravity profile homes back to `~/.gemini/config/AGENTS.md` (fail-closed; never overwrites regular files; cleanly removed on uninstall or when Antigravity is retired).

</details>

---

## Guides by situation

- **Just getting started?** [Getting started & CLI guide](docs/getting-started.md) (`--import`, `host.toml`, `render --explain`, `why`, `install --diff`, T3 Antigravity bridge, `--json` & exit codes, `uninstall`)
- **Already have a sprawling `CLAUDE.md` or `AGENTS.md`?** [Migrating an existing setup](docs/migrating.md) (audit rubric + copy-paste agent migration prompt)
- **Syncing across laptops, desktops, and servers?** [Multi-machine guide](docs/multi-machine.md) (Git workflow, `host.toml`, OS schedulers, cross-OS fleet digests)
- **Wondering what belongs in `onefold` vs. skills, memory, or hooks?** [The composable stack](docs/stack.md)

## License

[MIT](LICENSE). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for crate licenses. Prebuilt release archives also bundle full third-party license texts in `THIRD_PARTY_LICENSES.txt`.
