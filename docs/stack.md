# The composable stack

`onefold` is intentionally **one puzzle piece**, not an all-in-one agent framework.

Knowing what sits beside `onefold` keeps your setup fast, debuggable, and under Antigravity's 24,000-byte rule cap—and stops you from accidentally stacking an overlapping harness that fights `onefold` for `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md`.

---

## Where each layer belongs

| Layer | What belongs here | What does **not** belong here | Example shape *(illustrative, not required)* |
|---|---|---|---|
| **Orchestrator** | Threads, worktrees, multi-model delegation, native MCP wiring | Personal prose or taste | [T3 Code](https://github.com/pingdotgg/t3code) |
| **Personal judgment (`onefold`)** | Slow-changing principles (`core.md`) & domain taste (`modules/` + `references/`) | Growing facts, session history, secrets, mechanical command bans | **`onefold`** |
| **Procedural skills** | Multi-step tool workflows & domain playbooks invoked by name | Always-loaded personality/principles | Skill managers (`npx skills` / `SKILL.md`) |
| **Durable memory** | Fast-changing or growing facts, project history, searchable lessons retrieved via tools | Timeless operating principles | [Basic Memory](https://github.com/basicmachines-co/basic-memory) or a scoped memory MCP |
| **Tool & credential gateway** | Remote APIs, OAuth/token vaults, per-action approvals | Instruction Markdown | MCP gateways (e.g., Executor) or native MCP servers |
| **Deterministic guardrails** | Hard enforcement (blocking unsafe commands, bounding noisy output, formatting) | Subtle taste or prose guidance | Shell guards, runtime pre-tool hooks, linters |
| **Project repo rules** | Codebase-specific architecture, build/test commands, invariants | Personal cross-repo preferences | Repo-local `AGENTS.md` / `CLAUDE.md` |

---

## Two rules of thumb

### 1. Judgment (`onefold`) vs. Memory (MCP memory server)
- Put **stable personal judgment** in `onefold`: how you review code, how you write, how you judge visual density, what you want checked before claiming done. It stays compact and changes slowly.
- Put **accumulating facts and history** in a dedicated memory tool (such as Basic Memory or another scoped MCP memory server): project notes, debugging lessons, environment details, past decisions, and anything that grows week over week.
- **Smell test:** If you are appending dated notes or project-specific facts to `core.md`, move them to a memory MCP—not `onefold`.

### 2. Guidance (`onefold`) vs. Enforcement (hooks & shell guards)
- Markdown instructions in `onefold` **guide** judgment—they are probabilistic, not a security or mechanical boundary.
- Deterministic rules—blocking destructive commands, rejecting piped exit-code masking, capping noisy command output, or enforcing formatting—belong in **runtime hooks, shell guards, or CI checks**, not inside `core.md`.

---

## `onefold` modules vs. `SKILL.md` packages

Both `onefold` modules and `SKILL.md` packages load on demand, so it helps to draw a clean line:

- **Use a `onefold` module (`~/.config/onefold/modules/`)** for *how you judge* a domain—taste, tradeoffs, before/after examples, and short `inline:` axioms that you want active across every runtime from one Git repo.
- **Use a `SKILL.md` package (via a skill manager like `npx skills`)** for *how to execute* a repeatable multi-step workflow or third-party tool playbook (often shipped by a framework, CLI, or team alongside helper scripts). `onefold` never writes to or syncs runtime `skills/` directories (or T3 Antigravity's `config/skills`), so a skill manager snaps in beside `onefold` with zero overlap.
- **Avoid duplicating the same file in both places.** For example, this repo ships [skills/onefold/SKILL.md](../skills/onefold/SKILL.md) and also embeds it as `modules/onefold.md` when you run `onefold init --examples`—pick one or the other.

---

## Anti-patterns to avoid

1. **Stacking an overlapping dotfile/harness manager on top of `onefold`:** If you are looking for memory, skill syncing, or command guardrails, reach for a dedicated memory MCP, skill manager, or shell hook rather than a second tool that also rewrites `~/.claude/CLAUDE.md` or `~/.codex/AGENTS.md`.
2. **Dumping session memory or secrets into `~/.config/onefold/`:** Keep `~/.config/onefold/` secret-free, portable, and small enough that Antigravity's 24,000-byte limit always has comfortable headroom.
3. **Putting repo-specific build commands into `core.md`:** Repo architecture, test commands, and invariants belong in that repository's own `AGENTS.md` / `CLAUDE.md`.

---

Ready to sort an existing `CLAUDE.md` / `AGENTS.md` + `skills/` setup into these layers? See **[Migrating an existing setup](migrating.md)** for the 4-bucket audit rubric, safe cutover steps, and a copy-paste agent audit prompt.
