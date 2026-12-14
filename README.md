```text
 _    _ _   _
| | _(_) |_| |__
| |/ / | __| '_ \
|   <| | |_| | | |
|_|\_\_|\__|_| |_|
```

# kith

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.85%2B-orange.svg)](Cargo.toml)

*Now kith.* — a single-binary companion harness for [T3 Code](https://github.com/pingdotgg/t3code) that keeps your agent identity, working agreements, and on-demand role profiles consistent across Codex, Claude Code, OpenCode, Antigravity, and Grok Build without patching T3 or clobbering your existing dotfiles.

## Why kith exists

T3 Code handles orchestration: threads, worktrees, provider instances, delegation, and MCP wiring. Underneath T3, each runtime still reads its own global instruction file (`~/.codex/AGENTS.md`, `~/.claude/CLAUDE.md`, `~/.config/opencode/AGENTS.md`, `~/.gemini/config/AGENTS.md`, `~/.grok/AGENTS.md`) with its own quirks—like Antigravity's 24 KB rule truncation limit, T3's per-instance Antigravity homes, and Codex's `AGENTS.override.md` shadowing.

`kith` gives you one portable source of truth in `~/.config/kith/` and installs it safely across every runtime you use:

- **Preserves your existing rules.** Every managed section is wrapped in `<!-- kith:begin -->` / `<!-- kith:end -->` markers. Anything you already wrote outside those markers stays untouched, with automatic first-touch backups and clean `kith uninstall`.
- **Lean core + on-demand profiles & reference docs.** Keep always-loaded instructions small (well under Antigravity's 24 KB cap), store specialized role profiles (`coder`, `coordinator`, or your own) in `~/.local/share/kith/profiles/`, optionally scope any profile to specific runtimes (`[profiles.<id>].runtimes`), and install auxiliary reference docs (`docs/*.md`) to `~/.local/share/kith/docs/`.
- **Flat, content-only overlays.** Keep personal or work rules in a separate private directory (`overlays = ["~/private-kith"]` or `--overlay <dir>`) while local `kith.toml` retains strict install authority.
- **Real drift `doctor`.** Dual-hash receipts (`input_sha256` and `block_sha256`) distinguish outdated source changes from external tampering inside a managed block, check Antigravity's 24 KB cap, flag `AGENTS.override.md` shadowing, and inspect T3 Antigravity/Codex provider homes read-only.
- **Bounded verification runner (`kith check`).** Streams full test/build output to owner-only scratch logs, strips ANSI codes, prints a bounded diagnostic summary, kills timed-out process trees cleanly (Unix process groups + Windows Job Objects), and always exits with the child's exact numeric exit code.

## Scope boundaries

- **T3 Code owns:** threads, worktrees, delegation, and native MCP server wiring.
- **MCP gateways & skill managers own:** remote MCP token vaulting/approvals (e.g., Executor) and skill package installation (e.g., `npx skills`).
- **`kith` owns:** portable Markdown identity/agreements, on-demand profiles, drift verification, T3 Antigravity bridge checks, and `kith check`. `kith` never stores credentials or edits runtime MCP/auth files.

## Quick start

Build from source (Rust 1.85+):

```sh
cargo install --path .
```

Initialize `~/.config/kith/` (scans existing runtime files without modifying them):

```sh
kith init
# Or import an existing runtime file into ~/.config/kith/agreements.md:
kith init --import claude
```

Preview every change before writing a single byte:

```sh
kith render --explain
kith install
```

Apply atomically (with first-touch backups and SHA-256 receipts):

```sh
kith install --apply
kith doctor
```

If you run Antigravity inside T3 Code, bridge T3's per-instance `<profile>/config/AGENTS.md` to `~/.gemini/config/AGENTS.md` (fail-closed; never overwrites a regular file):

```sh
kith t3 link-antigravity          # preview
kith t3 link-antigravity --apply  # create missing symlinks
```

Run noisy verification commands with bounded output and exact exit codes:

```sh
kith check -- cargo test
kith check --timeout 120 --label build -- cargo build --release
```

Cleanly remove `kith`-managed blocks without touching your hand-written content:

```sh
kith uninstall          # preview
kith uninstall --apply  # remove managed blocks and owned profiles
```

## Configuration layout

```text
~/.config/kith/
├── kith.toml        # enabled runtimes, T3 discovery, ordered overlays, per-runtime profile scoping, check defaults
├── identity.md      # lean persona/voice (always loaded)
├── agreements.md    # lean working agreements (always loaded)
├── profiles/        # on-demand role profiles (installed to ~/.local/share/kith/profiles/)
│   ├── coder.md
│   └── coordinator.md
└── docs/            # optional reference docs (installed to ~/.local/share/kith/docs/)
```

To scope a profile to specific runtimes only, add a `[profiles.<id>]` entry in `kith.toml`:

```toml
[profiles.personal-assistant]
runtimes = ["codex"]
```

Inspect any runtime's exact rendered block with `kith render --runtime codex --explain`.

Runtime state (`receipts.json`, `writer.lock`, `backups/`, installed `profiles/`, and installed `docs/`) lives in `~/.local/share/kith/` (`%LOCALAPPDATA%\kith\` on Windows), separate from your `~/.config/kith/` dotfiles repo.

## Platform notes

- **Linux & macOS:** Full support for all commands, POSIX `0700`/`0600` private directories/files, process-group timeout termination (including macOS `EPERM` handling on exiting groups), and T3 Antigravity symlinks.
- **Windows:** Full support for `init`, `render`, `install`, `uninstall`, `doctor`, and `kith check` (using Win32 Job Objects for process-tree timeouts and `%LOCALAPPDATA%\kith\check-logs\`). Creating single-file symlinks via `kith t3 link-antigravity` requires Windows Developer Mode or elevated privileges; `kith` reports that prerequisite clearly instead of failing silently.

## License

[MIT](LICENSE) — see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for crate licenses.
