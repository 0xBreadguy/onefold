# Multi-machine guide

**Write your judgment once. Compile and verify it on every machine.**

`onefold` separates portable context from host-local installation state so the same private Git repository works across Linux, macOS, Windows, headless servers, and linked T3 Code environments without hostname branches, lockstep binary upgrades, or custom fleet daemons.

---

## 1. Binary vs. context vs. host state

| Layer | Linux / macOS | Windows | Synced? | Owned by |
|---|---|---|---|---|
| **`onefold` binary** | `~/.local/bin/onefold` or `~/.cargo/bin/onefold` | `%LOCALAPPDATA%\onefold\bin\onefold.exe` or `%USERPROFILE%\.cargo\bin\onefold.exe` | Never in config repo | GitHub Releases / Cargo (`--git`) |
| **Portable context repo** (`config_dir`) | `~/.config/onefold/` | `%APPDATA%\onefold\` | **Yes (Git)** | Your private or public Git repo (`onefold.toml`, `core.md`, `modules/`, `.gitattributes`) |
| **Host overrides & state** (`data_dir`) | `~/.local/share/onefold/` | `%LOCALAPPDATA%\onefold\` | **Never** | Local machine (`host.toml`, `receipts.json`, `backups/`, installed `modules/`, `writer.lock`) |
| **Runtime instruction files** | `~/.codex/AGENTS.md`, `~/.claude/CLAUDE.md`, … | `%USERPROFILE%\.codex\AGENTS.md`, … | **Never** | Compiled locally by `onefold install --apply` |

### Why `data_dir` and runtime outputs are strictly host-local

- Compiled instruction blocks embed **host-absolute install paths** (such as `/Users/you/.local/share/onefold/modules/visual/module.md` or `C:\Users\you\AppData\Local\onefold\modules\visual\module.md`). As a result, `block_sha256` intentionally differs across hosts and OSes.
- `receipts.json` is keyed by local absolute paths and tracks first-touch backups on that machine. Copying `receipts.json` across machines produces stale cross-home receipts.
- Cross-OS revision identity lives in **`base_input_sha256`** and **`layers[].sha256`** in `onefold doctor --json`, which normalize line endings (`CRLF` → `LF`) and relative paths (`/`) and exclude host overrides. Note that `base_input_sha256` hashes **layer 0 only** (`onefold.toml`, root `core.md`, and root `modules/`), so keep shared `onefold.toml` free of machine-specific paths and compare `layers[]` directly if you use nested overlays.

### Hard boundaries

Keep `~/.config/onefold/` strictly free of secrets, runtime auth JSONs, MCP server configs, and skill packages:

- **T3 Code** owns threads, worktrees, delegation, and native MCP wiring.
- **External MCP gateways** (e.g., Executor) own remote MCP tokens and approvals.
- **`npx skills`** owns procedural `SKILL.md` packages.
- **`onefold`** owns portable personal principles, taste modules, and verified delivery.

---

## 2. Installing & upgrading `onefold` without lockstep deployments

Install `onefold` natively on each machine from [GitHub Releases](https://github.com/0xBreadguy/onefold/releases) (no Rust toolchain required):

```sh
# Linux / macOS
curl -fsSL https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.2/scripts/install.sh | sh
```

```powershell
# Windows (PowerShell)
irm https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.2/scripts/install.ps1 | iex
```

Or build from source (Rust 1.88+ via `rustup`):

```sh
cargo install --locked --git https://github.com/0xBreadguy/onefold --tag v0.2.2
```

*(Never commit binaries into your context repo.)*

### How mixed versions coexist safely

- **Monotonic schema guards:** Both `onefold.toml` (`schema = 1`) and `receipts.json` (`schema = 1`) check `schema` first and refuse newer schemas with an explicit upgrade message—never silently miscompiling or downgrading state.
- **Forward-compatible runtime lists:** Unrecognized future runtime names in shared `onefold.toml` or module `runtimes:` frontmatter are skipped with a warning (as long as at least one recognized runtime remains), while likely typos (such as `claud`) and any unknown runtime in machine-local `host.toml` fail closed immediately.
- **Fail-closed atomic delivery:** Because `onefold` renders and validates everything before writing atomically, an older machine that encounters unsupported future syntax keeps its last known-good install untouched until upgraded.
- **Upgrade rule:** Upgrade `onefold` binaries across machines in any order. Adopt new manifest keys or frontmatter syntax only after `onefold doctor --json` shows every machine has upgraded.

---

## 3. One synced repo across heterogeneous machines

### Zero-config default: presence gating

By default, `onefold` intersects the `runtimes` listed in `onefold.toml` with the runtimes actually present on the current machine:

- A runtime is **present** if its config directory exists (`~/.codex`, `~/.claude`, `~/.config/opencode`, `~/.gemini/config`, `~/.cursor`, or opt-in `~/.grok`, `~/.pi/agent`, `~/.kiro`) **or** T3 Code discovery finds an enabled provider instance / profile home for it. Additional account/profile homes can be opted in per host with `[[extra_homes]]` in `host.toml`.
- `onefold` **never creates unused runtime directories** (such as `~/.cursor/` on a headless server that only runs Codex and Claude).
- Absent runtimes appear explicitly as `skipped` in `onefold install`, `onefold render --explain`, and `onefold doctor`.
- To opt a brand-new runtime in before its first launch, either run the tool once, create its directory (`mkdir -p ~/.codex`), or declare `runtimes` explicitly in `host.toml`.

### Machine-local overrides: `<data_dir>/host.toml`

When a machine genuinely differs from the shared defaults—adding a work-only overlay, pinning an explicit runtime list, skipping a runtime, or disabling Antigravity symlinks—create an optional **`host.toml`** in `data_dir`:

- **Linux / macOS:** `~/.local/share/onefold/host.toml`
- **Windows:** `%LOCALAPPDATA%\onefold\host.toml`

Placing `host.toml` inside `data_dir` keeps `config_dir` 100% shared and prevents host settings from ever leaking across Git, Syncthing, iCloud, Dropbox, or Windows Roaming (`%APPDATA%`) profiles.

#### Supported `host.toml` fields

```toml
schema = 1 # optional; defaults to 1

# Choose at most one of `runtimes` (explicit allow-list; bypasses presence gating)
# or `skip_runtimes` (deny-list applied on top of presence gating):
# runtimes = ["codex", "claude"]
# skip_runtimes = ["antigravity"]

# Append machine-local content-only overlays (relative paths resolve against config_dir;
# evaluated after shared onefold.toml overlays and before CLI --overlay flags):
# [[overlays]]
# path = "~/work-onefold"
# allow_override = true

[t3]
# discover = true
# link_antigravity = false
# state_dir = "~/.t3/userdata"
```

### Concrete machine recipes

**1. Headless Linux server (Codex + Claude only)**
Needs **no `host.toml` at all**. Presence gating targets `~/.codex` and `~/.claude` and marks the remaining runtimes `skipped`.

**2. Work laptop (Codex + Claude + Antigravity + private work overlay)**
`~/.local/share/onefold/host.toml`:

```toml
[[overlays]]
path = "~/work-onefold"
allow_override = true

[t3]
link_antigravity = true
```

*(Note: `runtimes:` frontmatter filters the compiled index, not disk installation—all resolved modules are copied to `~/.local/share/onefold/modules/`. Keep confidential employer rules in a separate private overlay repo like `~/work-onefold` rather than your personal context repo.)*

**3. Windows workstation without Developer Mode**
`%LOCALAPPDATA%\onefold\host.toml`:

```toml
[t3]
link_antigravity = false
```

Setting `link_antigravity = false` explicitly in `host.toml` tells `onefold doctor` that unlinked T3 Antigravity homes are intentional on this host (surfaced as a note rather than a failure). Alternatively, enable Windows Developer Mode or add `skip_runtimes = ["antigravity"]`.

### Alternative layout: local `onefold.toml` + nested `context/` overlay

If you prefer keeping `onefold.toml` completely unshared on every machine, you can leave `onefold.toml` local inside `~/.config/onefold/` with no local `core.md`, clone your shared repo into `~/.config/onefold/context/`, and point `overlays = ["context"]` at it. Both layouts are first-class and use the same receipt and verification model.

### Runtime retirement

When you disable or skip a runtime that was previously installed on a machine:

- `onefold doctor` reports its old receipt as **`orphaned`** (`retired_targets`).
- `onefold install` previews `[retire]` for that target.
- `onefold install --apply` strips only the `<!-- onefold:begin --> ... <!-- onefold:end -->` block (preserving handwritten text outside markers and failing closed if tampered) **before** pruning retired module assets.

---

## 4. Bootstrap & daily manual workflow

### First machine (turn `~/.config/onefold/` into a Git repo)

`onefold init` scaffolds a portable `.gitattributes` (`* text=auto eol=lf` + binary image rules) so Windows checkouts don't dirty `git status` or corrupt binary visual references.

```sh
onefold init --examples
git -C ~/.config/onefold init -b main
printf '.DS_Store\nThumbs.db\n' > ~/.config/onefold/.gitignore
git -C ~/.config/onefold add .
git -C ~/.config/onefold commit -m "Initial onefold context"
git -C ~/.config/onefold remote add origin <your-private-repo-url>
git -C ~/.config/onefold push -u origin main
```

### Bootstrapping each additional machine

1. Install `onefold` (`onefold --version`).
2. Clone directly into the default config directory (prefer the default path over `ONEFOLD_CONFIG_DIR` so background schedulers and non-interactive SSH see the same root):
   - **Linux / macOS:** `git clone <your-private-repo-url> ~/.config/onefold`
   - **Windows (PowerShell):** `git clone <your-private-repo-url> "$env:APPDATA\onefold"`
3. Optional: create `<data_dir>/host.toml` if this machine needs local overlays or overrides.
4. Preview, apply, and verify:

```sh
onefold render --explain
onefold install
onefold install --apply
onefold doctor
```

### Daily sync loop

After editing and pushing from an authoring machine (`onefold install --apply && git -C ~/.config/onefold commit -am "..." && git -C ~/.config/onefold push`), pull on other machines with fast-forward-only Git:

**Linux / macOS:**

```sh
git -C ~/.config/onefold pull --ff-only && onefold install --apply && onefold doctor
```

**Windows (PowerShell):**

```powershell
git -C "$env:APPDATA\onefold" pull --ff-only
if ($LASTEXITCODE -eq 0) {
    onefold install --apply
    if ($LASTEXITCODE -eq 0) {
        onefold doctor
    }
}
```

---

## 5. Safe optional automation

Pick the lightest rung that fits the machine. **Never pass `--adopt` or `--force` in any automated job.**

| Rung | Mechanism | Best for | Writes files? |
|---|---|---|---|
| **0. Manual** *(default)* | `git pull --ff-only && onefold install --apply && onefold doctor` | All machines | Only when you run it |
| **1. Local `post-merge` hook** | Untracked `.git/hooks/post-merge` running `onefold install --apply` | Authoring laptops/desktops | Right after you run `git pull` |
| **2. Alert-only check** | Login-shell nudge or OS timer running `onefold doctor --json` | Authoring laptops/desktops | **No** (100% read-only, works offline) |
| **3. Unattended auto-converge** | OS timer: clean-tree check → `git pull --ff-only` → `onefold install --apply --unattended` | Pull-only headless servers / build boxes | Yes, fail-closed (`--unattended` refuses retirements & `--adopt`) |

### Rung 1: Untracked local `post-merge` hook

Install this locally on machines where you run `git pull` interactively (never track hooks inside your Git repo):

```sh
cat > ~/.config/onefold/.git/hooks/post-merge <<'EOF'
#!/bin/sh
command -v onefold >/dev/null 2>&1 || exit 0
onefold install --apply
EOF
chmod +x ~/.config/onefold/.git/hooks/post-merge
```

### Rung 2: Login-shell drift nudge (zero scheduler setup)

Add one line to `~/.zshrc` or `~/.bashrc` (offline, fast, never uses `--probe`):

```sh
onefold doctor >/dev/null 2>&1 || printf 'onefold: drift detected — run `onefold doctor`\n' >&2
```

### Rung 2 & 3: OS-native scheduler templates

> **Always use absolute paths** to `onefold` (e.g. `~/.cargo/bin/onefold`), **never pass `--probe`** (scheduler `PATH` is minimal), and for any scheduled `git pull` set `GIT_TERMINAL_PROMPT=0` and `GIT_SSH_COMMAND="ssh -o BatchMode=yes -o ConnectTimeout=5"` so locked keychains or offline travel skip cleanly instead of hanging.

#### Linux: `systemd --user`

Alert-only check (`~/.config/systemd/user/onefold-doctor.service`):

```ini
[Unit]
Description=onefold context drift check
ConditionPathIsDirectory=%h/.config/onefold

[Service]
Type=oneshot
ExecStart=%h/.cargo/bin/onefold doctor
```

Timer (`~/.config/systemd/user/onefold-doctor.timer`):

```ini
[Unit]
Description=Run onefold context drift check periodically

[Timer]
OnBootSec=5m
OnUnitActiveSec=6h
Persistent=true

[Install]
WantedBy=timers.target
```

Enable with `systemctl --user enable --now onefold-doctor.timer`. On headless servers without an active login session, enable lingering once: `loginctl enable-linger "$USER"`.

For a **pull-only headless server** running auto-converge (`onefold-sync.service`), gate on a clean working tree and use `--unattended`:

```ini
[Unit]
Description=onefold unattended context sync (pull-only host)
ConditionPathIsDirectory=%h/.config/onefold/.git

[Service]
Type=oneshot
Environment=GIT_TERMINAL_PROMPT=0
Environment="GIT_SSH_COMMAND=ssh -o BatchMode=yes -o ConnectTimeout=5"
ExecStart=/bin/sh -ec 'test -z "$(git -C "$HOME/.config/onefold" status --porcelain)" && git -C "$HOME/.config/onefold" pull --ff-only --quiet && "$HOME/.cargo/bin/onefold" install --apply --unattended'
```

#### macOS: `launchd` LaunchAgent (`local.onefold.doctor`)

Alert-only check (`~/Library/LaunchAgents/local.onefold.doctor.plist`):

```xml
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>local.onefold.doctor</string>
  <key>ProgramArguments</key>
  <array>
    <string>/Users/YOU/.cargo/bin/onefold</string>
    <string>doctor</string>
    <string>--json</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>StartInterval</key>
  <integer>21600</integer>
  <key>StandardOutPath</key>
  <string>/Users/YOU/Library/Logs/onefold-doctor.json</string>
  <key>StandardErrorPath</key>
  <string>/Users/YOU/Library/Logs/onefold-doctor.err.log</string>
</dict>
</plist>
```

Load with `launchctl bootstrap "gui/$(id -u)" ~/Library/LaunchAgents/local.onefold.doctor.plist`. (For a pull-only Mac using `local.onefold.sync`, follow the same clean-tree + `GIT_TERMINAL_PROMPT=0` + `onefold install --apply --unattended` wrapper and include an explicit `EnvironmentVariables.PATH`.)

#### Windows: Task Scheduler (`\onefold\Doctor`)

Register an alert-only check at logon and every 6 hours (PowerShell):

```powershell
$onefold = "$env:USERPROFILE\.cargo\bin\onefold.exe"
$action = New-ScheduledTaskAction -Execute $onefold -Argument "doctor"
$triggers = @(
    (New-ScheduledTaskTrigger -AtLogOn),
    (New-ScheduledTaskTrigger -Once -At (Get-Date).AddMinutes(5) -RepetitionInterval (New-TimeSpan -Hours 6))
)
$settings = New-ScheduledTaskSettingsSet -StartWhenAvailable -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
Register-ScheduledTask -TaskPath "\onefold\" -TaskName "Doctor" -Action $action -Trigger $triggers -Settings $settings
```

For a pull-only Windows host (`\onefold\Sync`), run a PowerShell script that checks `git -C "$env:APPDATA\onefold" status --porcelain` is empty, sets `$env:GIT_TERMINAL_PROMPT = "0"`, pulls `--ff-only`, and runs `& $onefold install --apply --unattended`.

### Subtle hazards & how `onefold` handles them

| Hazard | Behavior & mitigation |
|---|---|
| **Live T3 / agent sessions & prompt caches** | Compiled blocks embed only module IDs, `when:`, `inline:`, and stable paths (never hashes). **Editing a module body never modifies instruction files or invalidates prompt caches**—live sessions read the updated body on next access. Changes to `core.md`, `when:`, or `inline:` update the block atomically (`atomic_write` + `writer.lock`). Renaming or deleting a module can leave an already-open session holding an old index path, which is why `--unattended` refuses any target or module retirement. |
| **Dirty working tree on authoring machines** | Never run auto-converge on machines where you edit `core.md` directly—otherwise a timer can install half-finished edits. Always guard unattended pulls with `git status --porcelain` empty. |
| **Non-fast-forward Git conflicts** | Always use `git pull --ff-only` (never `--rebase` or `--hard`). `onefold` also refuses source files containing literal `<<<<<<< ` / `>>>>>>> ` conflict markers so broken merges never compile into runtime dotfiles. |
| **Offline travel / locked SSH agent** | Set `GIT_TERMINAL_PROMPT=0` and `ssh -o BatchMode=yes -o ConnectTimeout=5`. Treat fetch failures as "freshness unknown", not local drift. |
| **File syncers (iCloud, Syncthing, Dropbox)** | Prefer Git. Syncthing/Dropbox conflict copies fail module-ID validation loudly; worse, iCloud-evicted `.foo.md.icloud` placeholders are skipped by the `.md` filter and look like a deleted module. Use alert-only mode (and `--unattended`) if syncing via a cloud folder. |
| **Dotfile managers (chezmoi / stow / yadm)** | Do **not** sync `~/.claude/CLAUDE.md` or `~/.codex/AGENTS.md` containing a `<!-- onefold:begin -->` block across machines—another host will see a managed block with no local receipt (`conflict`). Track `~/.config/onefold/` instead. |
| **WSL** | Treat WSL as a separate Linux host with its own `~/.config/onefold/` clone and `~/.local/share/onefold/` state; do not point Linux `onefold` at Windows `%LOCALAPPDATA%\onefold`. |

---

## 6. Fleet-wide auditing with `onefold doctor --json`

Run `onefold doctor --json` read-only over SSH or across linked T3 Code environments—no central daemon or host registry needed.

### Exit codes & JSON contract

- **`0`** — Healthy (`ok: true`, `next_action: "none"`).
- **`1`** — Drift or findings detected (`ok: false`, valid `DoctorReport` JSON on stdout; check `next_action`: `"install"` = safe to apply, `"review"` = tampered, conflict, retirement, or T3 intervention required).
- **`2`** — Could not evaluate (missing manifest, newer schema, parse error, or lock held; valid JSON error envelope `{ "report_schema": 1, "onefold_version": "...", "ok": false, "next_action": "review", "error": { "kind": "...", "message": "..." } }` on stdout when `--json` is passed).

### Key cross-host fields

- `onefold_version` and `os` — spot binary skew across hosts.
- `base_input_sha256` and `layers` (`[{label, sha256}]`) — compare synced context revisions across Linux, macOS, and Windows even when hosts have different `host.toml` overrides or local overlays.
- `local_override_active` and `skipped_runtimes` — see why a host's active runtime set differs.
- `retired_targets` and `next_action` — see immediately whether a host needs a clean install or human review.

### Quick SSH fleet summary (POSIX + `jq`)

```sh
for host in laptop desktop vps; do
  out=$(ssh -o BatchMode=yes -o ConnectTimeout=5 "$host" '~/.cargo/bin/onefold doctor --json' 2>/dev/null)
  rc=$?
  if [ -z "$out" ]; then
    printf '%-12s unreachable (exit %d)\n' "$host" "$rc"
    continue
  fi
  printf '%s' "$out" | jq -r --arg h "$host" '
    if .error then
      "\($h)\tERROR\tv\(.onefold_version)\t\(.error.kind): \(.error.message)"
    else
      "\($h)\t\(if .ok then "OK" else "DRIFT" end)\tv\(.onefold_version)\t\(.os)\tbase=\(.base_input_sha256[0:10])\tnext=\(.next_action)\toverride=\(.local_override_active)"
    end
  '
done
```

For **linked T3 Code environments**, run the same `onefold doctor --json` command inside each linked environment and compare `base_input_sha256`, `onefold_version`, `ok`, and `next_action`. Treat unreachable hosts as **unknown**, never healthy.
