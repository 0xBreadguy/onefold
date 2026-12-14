```text
 _    _ _   _
| | _(_) |_| |__
| |/ / | __| '_ \
|   <| | |_| | | |
|_|\_\_|\__|_| |_|
```

# kith

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

*Now kith.* — an open-source, single-binary companion identity and modularity harness for [T3 Code](https://github.com/pingdotgg/t3code).

T3 Code orchestrates your threads, worktrees, and providers (Codex, Claude Code, OpenCode, Antigravity, Grok Build). `kith` sits underneath T3 and makes every runtime agree on one portable identity, one set of working agreements, modular role profiles, fast shell guardrails, and consistent capability wiring — without patching T3 or clobbering your existing config.

> **Status:** Early architecture & engineering review. No runnable release yet.

## Boundary

- **T3 Code owns:** threads, worktrees, provider orchestration, delegation, and linked environments.
- **`kith` owns:** the portable agent layer every runtime loads at startup — identity, working agreements, on-demand role profiles, safe multi-runtime installation with drift detection (`doctor`), fast `PreToolUse` shell guardrails, check-output bounding, and opt-in skill/MCP/memory adapters.

## Planned pillars

1. **Declarative manifest + optional private overlay** — choose which runtimes you run, define your persona/rules in plain Markdown, and optionally keep personal rules in a separate private directory or repo.
2. **Safe multi-runtime installer & drift `doctor`** — marked-block injection (preserving hand-written config), atomic updates with backups, T3 Antigravity provider-home link checks, and non-zero exit codes on drift.
3. **Zero-dependency native binary** — millisecond startup for `PreToolUse` shell guards (preventing masked test/build exit codes and runaway shell dumps) and bounded check wrapping.
4. **Opt-in capability modules** — reproducible skill pinning/verification, credential-free cross-runtime MCP enrollment (`0600` files, `--token-file`/stdin only), and an optional scoped shared-memory adapter (e.g. Basic Memory) kept strictly separate from project repos and personal memory.

## License

[MIT](LICENSE)
