# Migrating an existing setup into `kith`

If you already have a growing `~/.claude/CLAUDE.md`, an older `~/.codex/AGENTS.md`, and a pile of `skills/` folders, the hardest part of adopting `kith` is deciding **what to import** and **what to leave elsewhere**.

Use this guide to audit your current setup once, cut over without losing a byte, and keep every layer cleanly separated going forward.

---

## 1. Audit & sort into four buckets

Inspect your existing global instruction files (`~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`, `~/.gemini/config/AGENTS.md`, `~/.config/opencode/AGENTS.md`, `~/.grok/AGENTS.md`) and native `skills/` directories, then sort every piece using this rubric:

| Bucket | Destination | Put here | Examples |
|---|---|---|---|
| **1. Universal every-turn rules** | `~/.config/kith/core.md` *(keep ~1–3 KB)* | Persona, concise communication rules, verification discipline, safety/privacy boundaries, GitHub/Git conventions | "Lead with the outcome", "Judge checks by real numeric exit codes", "Ask before pushing or destructive actions" |
| **2. Domain judgment & role profiles** | `~/.config/kith/modules/*.md` *(on-demand via `when:` + `inline:`)* | Engineering/writing/UI taste, review rubrics, architecture recommendations, single-file prose-only "skills", runtime-scoped profiles (`runtimes: [codex]`) | Code review taste, editorial voice, CSS detail recipes, public-release audit checklist, stack guardrails |
| **3. Procedural tool playbooks** | Skill manager (`npx skills` / `SKILL.md`) or OS/tool symlinks | Upstream-maintained third-party skills, multi-file skills with helper scripts/assets/CLI integrations, OS-provided skill symlinks | `remotion-*`, `animate`, `emil-design-eng`, local CLI drivers with `scripts/` or `references/` |
| **4. Out of prompt files entirely** | Dedicated neighboring tool | Growing episodic notes/history → **memory MCP** (e.g., Basic Memory); hard command bans → **shell guards / pre-tool hooks**; credentials/MCP JSONs → **T3 Code / MCP gateway**; codebase commands → **repo `AGENTS.md`** | Yesterday's debugging notes, staging URLs, command blockers, API tokens, repo test commands |

### Quick smell tests
- **Should a skill become a `kith` module?** If it is **your own single-file prose/judgment** (no helper scripts, no upstream package to track) and you want it enforced consistently across Claude, Codex, OpenCode, and Antigravity—yes, make it a `kith` module with a crisp `inline:` axiom.
- **Should a skill stay in `npx skills`?** If an upstream repo maintains it, or it ships scripts/assets—leave it with `npx skills` so `npx skills update -g` pulls upstream improvements automatically.
- **Is `core.md` getting fat?** Move domain-specific paragraphs into `modules/<topic>.md` and check `kith render --explain` to keep generous headroom under Antigravity's 24,000-byte limit.

---

## 2. Safe zero-clobber cutover

`kith` never overwrites content outside `<!-- kith:begin --> ... <!-- kith:end -->` and takes automatic first-touch backups before modifying any existing file.

1. **Initialize `~/.config/kith/`:**
   - Starting fresh (and copying sections manually into `core.md` + `modules/`):
     ```sh
     kith init
     ```
   - Or copying one existing file into `core.md` non-destructively to refactor in place:
     ```sh
     kith init --import claude
     ```
2. **Draft your lean `core.md` and `modules/*.md`** (split heavy sections out of `core.md` into `modules/`).
3. **Optional host overrides** (e.g., if Grok Build already reads `~/.claude/CLAUDE.md` via its compatibility setting):
   ```sh
   mkdir -p ~/.local/share/kith
   cat > ~/.local/share/kith/host.toml <<'EOF'
   skip_runtimes = ["grok"]

   [t3]
   link_antigravity = true
   EOF
   ```
4. **Inspect budgets, triggers, and exact diffs before writing a byte:**
   ```sh
   kith render --explain
   kith why --runtime claude "your realistic test task"
   kith install --diff
   ```
5. **Apply and verify:**
   ```sh
   kith install --apply
   kith t3 link-antigravity --apply   # if not enabled in kith.toml / host.toml
   kith doctor
   ```
6. **Trim duplicated unmanaged lines:** Once `kith doctor` is green, open your original `~/.claude/CLAUDE.md` (or `~/.codex/AGENTS.md`) and delete the old hand-written lines outside `<!-- kith:begin --> ... <!-- kith:end -->` that you moved into `kith`—otherwise that runtime will load them twice. Keep any machine-local unmanaged notes you intentionally want outside `kith`.
7. **Turn `~/.config/kith/` into a private Git repo** (see [Multi-machine guide](multi-machine.md#4-bootstrap--daily-manual-workflow)) so every other machine gets the same compiled judgment via `git clone` + `kith install --apply`.

---

## 3. Companion multi-machine skills sync (`npx skills`)

Because `kith` deliberately does not touch runtime `skills/` directories, keep a small declarative script in your personal dotfiles or private skills repo to keep procedural `SKILL.md` packages in sync across machines:

```sh
#!/usr/bin/env sh
set -eu

# Pass explicit `-a` targets so running from inside one agent shell
# (e.g. Claude Code or Antigravity) does not skip your other runtimes.
AGENTS="-a claude-code -a codex -a opencode -a antigravity"

# Your own private bespoke skills repo (if you have one):
npx --yes skills add you/my-private-skills -g -y $AGENTS

# Selected upstream public skills:
npx --yes skills add remotion-dev/skills -g -y $AGENTS --skill remotion-best-practices
npx --yes skills add emilkowalski/skills -g -y $AGENTS --skill emil-design-eng

npx --yes skills update -g
```

> **Tip:** Always pass explicit `-a` flags in non-interactive sync scripts. Without `-a`, `skills` auto-detects only the currently active agent environment and can skip non-universal skill directories like `~/.claude/skills`.

---

## 4. Let your agent do the first-pass audit

If you want Claude, Codex, or Antigravity to audit your existing setup and propose a clean split before touching anything, paste this prompt into a fresh session:

```text
Audit my existing global agent instruction files (~/.claude/CLAUDE.md, ~/.codex/AGENTS.md,
~/.gemini/config/AGENTS.md, ~/.config/opencode/AGENTS.md) and native skills/ directories
without modifying anything yet.

Propose a migration plan into kith (https://github.com/0xBreadguy/kith) sorted into 4 buckets:
1. Lean core.md (~1-3 KB universal every-turn rules)
2. On-demand kith modules/ (domain taste, role profiles, runtime-scoped rules, prose-only personal skills)
3. Skills to keep in npx skills (upstream-maintained packages, multi-file script/asset skills, OS symlinks)
4. Things to move out of prompt files entirely (growing history -> memory MCP, hard bans -> shell hooks, repo rules -> repo AGENTS.md)

Show projected byte budgets against Antigravity's 24,000-byte limit and wait for my approval
before initializing or applying kith.
```
