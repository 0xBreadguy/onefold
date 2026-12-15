---
name: onefold
description: Operate onefold to inspect, update, verify, and audit portable personal agent instructions across T3 Code runtimes and multiple machines.
---

# Operating onefold

Use `onefold` when inspecting which global instructions apply to a task, recording or updating durable personal principles/taste modules, checking byte budgets, or verifying drift across runtimes and machines.

## Source vs. host state boundaries

- **Edit shared judgment in `config_dir`** (`~/.config/onefold/` on Linux/macOS, `%APPDATA%\onefold\` on Windows, or `config_dir` from `onefold render --explain --json`):
  - `core.md` — always loaded on every turn across enabled runtimes. Keep it lean.
  - `modules/<id>.md` or `modules/<id>/module.md` (+ optional `references/`) — on-demand domain judgment. Every module requires flat frontmatter:
    ```markdown
    ---
    when: Concrete task description for when to load this module
    inline: Optional 1-2 line axiom (<= 320 chars) always shown in the compiled index
    runtimes: [codex, claude] # optional; omit to target all enabled runtimes
    ---
    ```
  - Never put literal onefold block markers or Git merge-conflict markers in `core.md` or module `when:`/`inline:`.
  - Keep `onefold` for durable personal judgment—don't dump growing session history/facts (use a memory MCP such as Basic Memory), repeatable multi-step tool playbooks (install via a skill manager such as `npx skills` / `SKILL.md`), or hard mechanical command bans (use runtime hooks or shell guards) into `core.md` or `modules/`.
- **Keep host-specific config in `<data_dir>/host.toml`** (`~/.local/share/onefold/host.toml` / `%LOCALAPPDATA%\onefold\host.toml`):
  - Put machine-only overlays, `runtimes` / `skip_runtimes`, or `[t3]` overrides here—never pollute shared `onefold.toml` with host paths.
- **Never edit compiled outputs directly:** Do not hand-edit inside onefold-managed blocks in `~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`, or `~/.cursor/rules/onefold.mdc`, or under `~/.local/share/onefold/modules/`, and never write inside `~/.t3/userdata/providers/codex/*/shadow`.

## Standard micro-moment workflow

Pass `--json` on any command for structured stdout output (including error envelopes with `error.kind` and `error.hint`):

1. **Discover paths, modules, and byte budgets** (check Antigravity's 24,000-byte cap):
   ```sh
   onefold render --explain --json
   ```
2. **Check heuristic triggers and verified live health for a task:**
   ```sh
   onefold why --json "<task description>"
   ```
   Check each matched module's `asset_health` before trusting its installed path. If any match is `tampered`, `outdated`, or `missing`, run `onefold doctor --json` first.
3. **Edit source files** (`core.md` or `modules/<id>.md`), then **preview before writing**:
   ```sh
   onefold install --json
   onefold install --diff
   ```
4. **Apply and verify** (only when authorized to update the user's global instruction files):
   ```sh
   onefold install --apply --json
   onefold doctor --json
   ```

## Safety & multi-machine rules

- **Exit codes:** `doctor` returns `0` (ok), `1` (drift/findings), `2` (evaluation error or CLI usage). All other commands return `0` (ok/preview), `1` (error/conflict/bridge failure), `2` (CLI usage).
- **Never escalate blindly to `--adopt` or `--force`:** If `install` reports an `ownership_conflict` or `doctor` reports `tampered`, run `onefold install --diff` first (which diffs targets, module assets, retirements, and bridges) and confirm with the user before overwriting external edits. Both `install --adopt --apply` and `uninstall --force --apply` save a fresh `.override.bak` snapshot under `<data_dir>/backups/` before replacing or deleting external edits.
- **Presence gating:** Absent runtimes are marked `skipped` on the host instead of creating unused dotfiles. Disabled runtimes with prior receipts appear as `orphaned` until retired with `onefold install --apply`.
- **Fleet & pull-only sync:** On pull-only hosts, use `onefold install --apply --unattended` (refuses `--adopt` and retirements). Compare hosts with `onefold doctor --json` via `base_input_sha256`, `onefold_version`, and `next_action` (`none` | `install` | `review`).

## Migrating an existing setup

When asked to migrate a user's existing `CLAUDE.md`, `AGENTS.md`, and `skills/` into `onefold`:

1. **Audit read-only first** and propose a 4-bucket split before writing anything: lean `core.md` (~1–3 KB universal rules), on-demand `modules/` (domain taste, role profiles, runtime-scoped rules, prose-only personal skills), `npx skills` (upstream-maintained or script/asset skills, passing explicit `-a` runtime flags in non-interactive sync scripts), and external tools (growing history → memory MCP, hard bans → shell hooks, repo commands → repo `AGENTS.md`).
2. **Cut over safely:** scaffold `core.md` + `modules/`, verify `onefold render --explain` (24 KB Antigravity headroom) and `onefold install --diff`, apply with `onefold install --apply` + `onefold t3 link-antigravity --apply` (if needed), verify `onefold doctor`, and only then trim duplicated unmanaged lines from the original runtime files.
