use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::config::RuntimeKind;
use crate::env::{OnefoldEnv, expand_tilde};
use crate::error::{OnefoldError, Result};
use crate::fs_safe::{MAX_CONFIG_FILE_BYTES, assert_safe_target, read_bounded_string};

#[derive(Debug, Clone, Serialize)]
pub struct T3ProviderInstance {
    pub id: String,
    pub runtime: RuntimeKind,
    pub enabled: bool,
    pub custom_home_path: Option<PathBuf>,
    pub shadow_home_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AntigravityBridgeState {
    Linked,
    Missing,
    WrongTarget { target: PathBuf },
    RegularFileConflict,
    Unreadable { error: String },
}

impl AntigravityBridgeState {
    pub fn label(&self) -> String {
        match self {
            Self::Linked => "linked".into(),
            Self::Missing => "missing".into(),
            Self::WrongTarget { target } => format!("wrong_target: {}", target.display()),
            Self::RegularFileConflict => "regular_file_conflict".into(),
            Self::Unreadable { error } => format!("unreadable: {error}"),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct AntigravityProfileHome {
    pub profile_id: String,
    pub profile_dir: PathBuf,
    pub agents_link_path: PathBuf,
    pub expected_target: PathBuf,
    pub state: AntigravityBridgeState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CodexShadowState {
    Linked,
    Missing,
    WrongTarget { target: PathBuf },
    RegularFileConflict,
}

#[derive(Debug, Clone, Serialize)]
pub struct CodexShadowHome {
    pub instance_id: String,
    pub shadow_dir: PathBuf,
    pub agents_path: PathBuf,
    pub state: CodexShadowState,
}

#[derive(Debug, Clone, Serialize)]
pub struct T3Discovery {
    pub state_dir: PathBuf,
    pub settings_present: bool,
    pub instances: Vec<T3ProviderInstance>,
    pub antigravity_homes: Vec<AntigravityProfileHome>,
    pub codex_shadows: Vec<CodexShadowHome>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BridgeAction {
    pub profile_id: String,
    pub link_path: PathBuf,
    pub target_path: PathBuf,
    pub outcome: BridgeActionOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BridgeActionOutcome {
    AlreadyLinked,
    WouldLink,
    Linked,
    WouldRemove,
    Removed,
    SkippedConflict(String),
    FailedPrivilege(String),
}

impl BridgeActionOutcome {
    pub fn label(&self) -> String {
        match self {
            Self::AlreadyLinked => "already_linked".into(),
            Self::WouldLink => "would_link".into(),
            Self::Linked => "linked".into(),
            Self::WouldRemove => "would_remove".into(),
            Self::Removed => "removed".into(),
            Self::SkippedConflict(reason) => format!("skipped_conflict: {reason}"),
            Self::FailedPrivilege(reason) => format!("failed_privilege: {reason}"),
        }
    }
}

/// Strictly read-only inspection of T3 Code state under `state_dir` (default `~/.t3/userdata`).
pub fn discover_t3(env: &OnefoldEnv, state_dir: &Path) -> T3Discovery {
    let mut notes = Vec::new();
    let settings_path = state_dir.join("settings.json");
    let mut settings_present = false;
    let mut instances = Vec::new();

    if settings_path.is_file() {
        settings_present = true;
        match read_bounded_string(&settings_path, MAX_CONFIG_FILE_BYTES)
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        {
            Some(root) => {
                if let Some(map) = root.get("providerInstances").and_then(Value::as_object) {
                    let sorted: BTreeMap<&String, &Value> = map.iter().collect();
                    for (id, entry) in sorted {
                        if let Some(inst) = parse_provider_instance(id, entry, &env.home_dir) {
                            instances.push(inst);
                        }
                    }
                }
            }
            None => {
                notes.push(format!(
                    "Could not parse T3 settings.json at {} (read-only inspection skipped)",
                    settings_path.display()
                ));
            }
        }
    }

    let expected_ag_target = RuntimeKind::Antigravity.default_instruction_path(&env.home_dir);
    let antigravity_homes = inspect_antigravity_homes(state_dir, &expected_ag_target, &mut notes);

    let expected_codex_target = RuntimeKind::Codex.default_instruction_path(&env.home_dir);
    let codex_shadows = inspect_codex_shadows(state_dir, &expected_codex_target, &mut notes);

    T3Discovery {
        state_dir: state_dir.to_path_buf(),
        settings_present,
        instances,
        antigravity_homes,
        codex_shadows,
        notes,
    }
}

fn parse_provider_instance(id: &str, entry: &Value, home_dir: &Path) -> Option<T3ProviderInstance> {
    let driver = entry
        .get("driver")
        .or_else(|| entry.get("driverKind"))
        .and_then(Value::as_str)?;
    let runtime = match driver {
        "codex" => RuntimeKind::Codex,
        "claude" | "claudeAgent" | "claude-code" => RuntimeKind::Claude,
        "opencode" => RuntimeKind::Opencode,
        "antigravity" => RuntimeKind::Antigravity,
        "cursor" => RuntimeKind::Cursor,
        "grok" => RuntimeKind::Grok,
        _ => return None,
    };

    let enabled = entry
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let config = entry.get("config").and_then(Value::as_object);
    let custom_home_path = config
        .and_then(|c| c.get("homePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| expand_tilde(Path::new(s), home_dir));

    let shadow_home_path = config
        .and_then(|c| c.get("shadowHomePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| expand_tilde(Path::new(s), home_dir));

    Some(T3ProviderInstance {
        id: id.to_string(),
        runtime,
        enabled,
        custom_home_path,
        shadow_home_path,
    })
}

fn inspect_antigravity_homes(
    state_dir: &Path,
    expected_target: &Path,
    notes: &mut Vec<String>,
) -> Vec<AntigravityProfileHome> {
    let ag_root = state_dir.join("providers").join("antigravity");
    if !ag_root.exists() {
        return Vec::new();
    }
    let read_dir = match std::fs::read_dir(&ag_root) {
        Ok(rd) => rd,
        Err(e) => {
            notes.push(format!(
                "Cannot inspect T3 Antigravity provider homes at {}: {e}",
                ag_root.display()
            ));
            return Vec::new();
        }
    };

    let mut dirs = Vec::new();
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            dirs.push(path);
        }
    }
    dirs.sort();

    let canonical_expected = expected_target
        .canonicalize()
        .unwrap_or_else(|_| expected_target.to_path_buf());

    let mut homes = Vec::new();
    for profile_dir in dirs {
        let profile_id = profile_dir
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown")
            .to_string();
        let config_dir = profile_dir.join("config");
        let agents_link_path = config_dir.join("AGENTS.md");

        let state = inspect_symlink_state(&config_dir, &agents_link_path, &canonical_expected);
        homes.push(AntigravityProfileHome {
            profile_id,
            profile_dir,
            agents_link_path,
            expected_target: expected_target.to_path_buf(),
            state,
        });
    }
    homes
}

fn inspect_symlink_state(
    config_dir: &Path,
    link_path: &Path,
    canonical_expected: &Path,
) -> AntigravityBridgeState {
    // Also accept a `config` folder that is itself a symlink to `~/.gemini/config`.
    if let Ok(meta) = std::fs::symlink_metadata(config_dir)
        && meta.file_type().is_symlink()
        && let Ok(resolved) = link_path.canonicalize()
        && resolved == canonical_expected
    {
        return AntigravityBridgeState::Linked;
    }

    match std::fs::symlink_metadata(link_path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => AntigravityBridgeState::Missing,
        Err(e) => AntigravityBridgeState::Unreadable {
            error: e.to_string(),
        },
        Ok(meta) => {
            if !meta.file_type().is_symlink() {
                return AntigravityBridgeState::RegularFileConflict;
            }
            match std::fs::read_link(link_path) {
                Ok(raw_target) => {
                    let abs = if raw_target.is_absolute() {
                        raw_target
                    } else {
                        link_path
                            .parent()
                            .unwrap_or_else(|| Path::new("."))
                            .join(raw_target)
                    };
                    let resolved = abs.canonicalize().unwrap_or(abs);
                    if resolved == canonical_expected {
                        AntigravityBridgeState::Linked
                    } else {
                        AntigravityBridgeState::WrongTarget { target: resolved }
                    }
                }
                Err(e) => AntigravityBridgeState::Unreadable {
                    error: e.to_string(),
                },
            }
        }
    }
}

fn inspect_codex_shadows(
    state_dir: &Path,
    expected_target: &Path,
    notes: &mut Vec<String>,
) -> Vec<CodexShadowHome> {
    let codex_root = state_dir.join("providers").join("codex");
    if !codex_root.exists() {
        return Vec::new();
    }
    let read_dir = match std::fs::read_dir(&codex_root) {
        Ok(rd) => rd,
        Err(e) => {
            notes.push(format!(
                "Cannot inspect T3 Codex provider homes at {}: {e}",
                codex_root.display()
            ));
            return Vec::new();
        }
    };

    let canonical_expected = expected_target
        .canonicalize()
        .unwrap_or_else(|_| expected_target.to_path_buf());

    let mut entries = Vec::new();
    for entry in read_dir.flatten() {
        let shadow_dir = entry.path().join("shadow");
        if shadow_dir.is_dir() {
            entries.push((
                entry.file_name().to_str().unwrap_or("unknown").to_string(),
                shadow_dir,
            ));
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut out = Vec::new();
    for (instance_id, shadow_dir) in entries {
        let agents_path = shadow_dir.join("AGENTS.md");
        let state = match std::fs::symlink_metadata(&agents_path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => CodexShadowState::Missing,
            Err(_) => CodexShadowState::Missing,
            Ok(meta) => {
                if !meta.file_type().is_symlink() {
                    CodexShadowState::RegularFileConflict
                } else if let Ok(raw) = std::fs::read_link(&agents_path) {
                    let abs = if raw.is_absolute() {
                        raw
                    } else {
                        shadow_dir.join(raw)
                    };
                    let resolved = abs.canonicalize().unwrap_or(abs);
                    if resolved == canonical_expected {
                        CodexShadowState::Linked
                    } else {
                        CodexShadowState::WrongTarget { target: resolved }
                    }
                } else {
                    CodexShadowState::Missing
                }
            }
        };
        out.push(CodexShadowHome {
            instance_id,
            shadow_dir,
            agents_path,
            state,
        });
    }
    out
}

/// Fail-closed Antigravity symlink bridge: only creates `<profile>/config/AGENTS.md`
/// pointing to `~/.gemini/config/AGENTS.md` when absent; never overwrites a real file
/// or a symlink pointing elsewhere.
///
/// When `require_existing_target` is true (standalone `onefold t3 link-antigravity`), refuses
/// to create a dangling symlink before `~/.gemini/config/AGENTS.md` exists.
pub fn link_antigravity_bridges(
    env: &OnefoldEnv,
    state_dir: &Path,
    apply: bool,
    require_existing_target: bool,
) -> Result<Vec<BridgeAction>> {
    link_antigravity_bridges_incremental(env, state_dir, apply, require_existing_target, |_| Ok(()))
}

/// Same as [`link_antigravity_bridges`], calling `on_linked` immediately after each newly created
/// symlink so callers can persist ownership receipts incrementally.
pub fn link_antigravity_bridges_incremental(
    env: &OnefoldEnv,
    state_dir: &Path,
    apply: bool,
    require_existing_target: bool,
    mut on_linked: impl FnMut(&BridgeAction) -> Result<()>,
) -> Result<Vec<BridgeAction>> {
    let target = RuntimeKind::Antigravity.default_instruction_path(&env.home_dir);
    let target_exists = std::fs::symlink_metadata(&target).is_ok();
    let discovery = discover_t3(env, state_dir);
    let mut actions = Vec::new();

    for home in discovery.antigravity_homes {
        let outcome = match home.state {
            AntigravityBridgeState::Linked => BridgeActionOutcome::AlreadyLinked,
            AntigravityBridgeState::RegularFileConflict => BridgeActionOutcome::SkippedConflict(
                "destination is a regular file; refusing to overwrite inside T3 provider home"
                    .into(),
            ),
            AntigravityBridgeState::WrongTarget { target: existing } => {
                BridgeActionOutcome::SkippedConflict(format!(
                    "destination symlink points to {}; refusing to retarget automatically",
                    existing.display()
                ))
            }
            AntigravityBridgeState::Unreadable { error } => {
                BridgeActionOutcome::SkippedConflict(format!("cannot inspect destination: {error}"))
            }
            AntigravityBridgeState::Missing => {
                if require_existing_target && !target_exists {
                    BridgeActionOutcome::SkippedConflict(format!(
                        "shared target {} does not exist yet; run `onefold install --apply` first",
                        target.display()
                    ))
                } else if !apply {
                    if let Err(err) = assert_safe_target(&home.agents_link_path, state_dir) {
                        BridgeActionOutcome::SkippedConflict(err.to_string())
                    } else {
                        BridgeActionOutcome::WouldLink
                    }
                } else if let Err(err) = assert_safe_target(&home.agents_link_path, state_dir) {
                    BridgeActionOutcome::SkippedConflict(err.to_string())
                } else {
                    if let Some(parent) = home.agents_link_path.parent() {
                        std::fs::create_dir_all(parent).map_err(|e| OnefoldError::io(parent, e))?;
                    }
                    match create_file_symlink(&target, &home.agents_link_path) {
                        Ok(()) => BridgeActionOutcome::Linked,
                        Err(err) if is_windows_symlink_privilege_error(&err) => {
                            BridgeActionOutcome::FailedPrivilege(
                                "Windows requires Developer Mode (or elevated privileges) to create file symlinks".into(),
                            )
                        }
                        Err(err) => return Err(OnefoldError::io(&home.agents_link_path, err)),
                    }
                }
            }
        };
        let action = BridgeAction {
            profile_id: home.profile_id,
            link_path: home.agents_link_path,
            target_path: target.clone(),
            outcome,
        };
        if action.outcome == BridgeActionOutcome::Linked {
            on_linked(&action)?;
        }
        actions.push(action);
    }

    Ok(actions)
}

fn create_file_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(target, link)
    }
}

fn is_windows_symlink_privilege_error(err: &std::io::Error) -> bool {
    #[cfg(windows)]
    {
        err.raw_os_error() == Some(1314)
    }
    #[cfg(not(windows))]
    {
        let _ = err;
        false
    }
}
