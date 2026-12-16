# Getting started with `onefold`

This guide walks through installing `onefold`, initializing your context folder, inspecting what gets compiled, applying changes safely, and cleanly uninstalling if you ever want out.

---

## 1. Install

**Prebuilt binaries (recommended — no Rust toolchain needed):**

```sh
# macOS (arm64/x64) & Linux (x64/arm64) — verifies SHA-256 checksum
curl -fsSL https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.3/scripts/install.sh | sh
```

```powershell
# Windows (x64) — verifies SHA-256 checksum
irm https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.3/scripts/install.ps1 | iex
```

Both installers verify the downloaded archive against `SHA256SUMS.txt` before placing the binary in `~/.local/bin/onefold` (Unix) or `%LOCALAPPDATA%\onefold\bin\onefold.exe` (Windows). You can also grab archives directly from [GitHub Releases](https://github.com/0xBreadguy/onefold/releases).

**From source (Rust 1.88+ via `rustup`):**

Distro packages (`apt`, `dnf`, etc.) are often older than Rust 1.88, so install Rust with `rustup` if building from source:

```sh
cargo install --locked --git https://github.com/0xBreadguy/onefold --tag v0.2.3
# or from a local checkout:
cargo install --locked --path .
```

---

## 2. Initialize `~/.config/onefold/`

Pick the starting mode that fits your machine. `init` scans your existing runtime instruction files without modifying them:

```sh
onefold init                  # neutral core.md + empty modules/
onefold init --examples       # adds editable engineering, writing, visual, and onefold operator examples
onefold init --import claude  # copies an existing runtime file into core.md (leaves the original intact)
```

> **Note on `--import`:** It copies your existing file without editing it. After `onefold install --apply`, that runtime will see the imported rules twice until you trim the unmanaged copy outside `<!-- onefold:begin --> ... <!-- onefold:end -->`. If you already have sprawling `CLAUDE.md`/`AGENTS.md` files and dozens of skills, see **[Migrating an existing setup](migrating.md)** for a practical split between `onefold`, `npx skills`, and a memory MCP.

**Operator skill vs. example module:** The repo includes [skills/onefold/SKILL.md](../skills/onefold/SKILL.md), and `onefold init --examples` embeds that same guide as an editable `modules/onefold.md`. Pick one rather than loading both, and customize the starter modules so their `inline:` rules match how you actually work.

---

## 3. Skip or scope runtimes per machine (`host.toml`)

By default, `onefold` targets `codex`, `claude`, `opencode`, `antigravity`, and `cursor` (`~/.cursor/rules/onefold.mdc` with `alwaysApply: true`, used by Cursor, `cursor-agent`, and T3 Code's Grok Build), and only writes to runtimes whose config directory exists on this host (or that are enabled in T3 Code), marking absent runtimes as `skipped` instead of creating unused dotfiles. Standalone `grok` CLI (`~/.grok/AGENTS.md`), `pi` (`~/.pi/agent/AGENTS.md`), and `kiro` (`~/.kiro/steering/onefold.md`) remain supported as opt-in runtimes; because `grok` reads `~/.claude/CLAUDE.md` (`compat.claude.agents`) and `~/.cursor/rules/onefold.mdc` (`compat.cursor.rules`) by default, `onefold doctor` warns whenever standalone `grok` would load `onefold` 0x, 2x, or 3x.

If you want to exclude a runtime or manage additional account/profile homes on a specific machine, create `~/.local/share/onefold/host.toml` (`%LOCALAPPDATA%\onefold\host.toml` on Windows; create the directory first if you haven't installed yet):

```toml
schema = 1
skip_runtimes = ["cursor"]

# Optional: manage extra account/profile homes (e.g. T3 custom homePath or multi-account shims)
# [[extra_homes]]
# runtime = "claude"
# path = "~/.claude-work"
```

You can also attach machine-specific overlays (like `~/work-onefold`) or `[t3]` overrides in `host.toml` so your Git-synced `onefold.toml` stays identical across machines. See the **[Multi-machine guide](multi-machine.md)** for details.

---

## 4. Inspect before writing a byte

Check your always-loaded byte budget, test which modules match a task, and see how much headroom you have left under Antigravity's 24,000-byte limit:

```sh
onefold render --explain
onefold why --runtime claude "restyle the settings UI layout"
onefold why --runtime codex "refactor database module"
```

- `when:` is natural-language guidance read by your agents when deciding whether to open a module.
- `onefold why` uses deterministic keyword and stem matching to preview which modules line up with a task and flag missing or tampered module assets.

Next, preview the install and inspect exact line diffs across blocks, module assets, retirements, and bridges:

```sh
onefold install               # dry-run preview (shows preserved user lines & byte counts)
onefold install --diff        # read-only diff across blocks, modules, retirements, and bridges
```

---

## 5. Apply and verify

When the preview looks right, apply atomically:

```sh
onefold install --apply       # atomic writes + backups + incremental SHA-256 receipts
```

### T3 Code Antigravity bridge (optional)

If you use Antigravity inside T3 Code, T3 isolates each provider profile under `~/.t3/userdata/providers/antigravity/<id>/config/AGENTS.md`. You can opt in to symlinking those profiles back to `~/.gemini/config/AGENTS.md` (fail-closed — it never overwrites a regular file):

```sh
onefold t3 link-antigravity          # preview
onefold t3 link-antigravity --apply  # create missing symlinks
```

*(On Windows, creating file symlinks requires Developer Mode or elevated privileges; `onefold` reports that clearly instead of failing silently.)*

### Verify live state

Check receipts (`outdated` vs. `tampered`), module/reference hashes, Antigravity's 24 KB cap, and T3 links anytime:

```sh
onefold doctor
```

---

## 6. Overlays, `--json`, and exit codes

- **Flat, content-only overlays:** Layer work or host-specific modules via `host.toml`, shared `onefold.toml` (`overlays = [...]` or `[[overlays]]` with `allow_override = true`), or one-off `--overlay <dir>`. Overlays can't carry nested manifests (`onefold.toml` / `host.toml`) or change install destinations, and overriding a module replaces it whole by ID.
- **Global `--json` parity:** Every subcommand (`init`, `render`, `why`, `install`, `install --diff`, `uninstall`, `doctor`, `t3 link-antigravity`) accepts `--json` and prints a single flat JSON object to stdout, including structured error envelopes (`error.kind`, `error.message`, optional `error.path`, and `error.hint`).
- **Predictable exit codes:**

| Command | `0` | `1` | `2` |
|---|---|---|---|
| `onefold doctor` | Healthy | Drift or findings | Evaluation error or CLI usage |
| All other commands | Success / preview | Error, conflict, or bridge failure | CLI usage |

---

## 7. Uninstall cleanly

If you ever want to remove `onefold`, `uninstall` strips `onefold`-managed blocks, owned module assets, and `onefold`-created Antigravity links while leaving your own rules, `~/.config/onefold/`, and backups untouched:

```sh
onefold uninstall             # preview
onefold uninstall --apply     # strip managed blocks, owned assets, and owned links

# Remove the binary (depending on how you installed it):
rm -f ~/.local/bin/onefold    # or: cargo uninstall onefold
```
