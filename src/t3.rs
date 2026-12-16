use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::config::RuntimeKind;
use crate::env::{OnefoldEnv, absolutize_path, expand_tilde};
use crate::error::{OnefoldError, Result};
use crate::fs_safe::{
    MAX_CONFIG_FILE_BYTES, assert_safe_target, read_bounded_string, read_regular_optional,
};

const T3_HOME_ENV_VARS: &[(&str, RuntimeKind)] = &[
    ("CODEX_HOME", RuntimeKind::Codex),
    ("CLAUDE_CONFIG_DIR", RuntimeKind::Claude),
    ("GROK_HOME", RuntimeKind::Grok),
    ("OPENCODE_CONFIG_DIR", RuntimeKind::Opencode),
    ("XDG_CONFIG_HOME", RuntimeKind::Opencode),
    ("GEMINI_HOME", RuntimeKind::Antigravity),
    ("PI_CODING_AGENT_DIR", RuntimeKind::Pi),
];

#[derive(Debug, Clone, Serialize)]
pub struct T3EnvHomeOverride {
    pub env_var: String,
    pub runtime: RuntimeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub redacted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct UnsupportedT3Instance {
    pub id: String,
    pub driver: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct T3ProviderInstance {
    pub id: String,
    pub runtime: RuntimeKind,
    pub enabled: bool,
    pub custom_home_path: Option<PathBuf>,
    pub shadow_home_path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_home_overrides: Vec<T3EnvHomeOverride>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AntigravityBridgeState {
    Linked,
    Missing,
    Dangling { target: PathBuf },
    WrongTarget { target: PathBuf },
    RegularFileConflict,
    Unreadable { error: String },
}

impl AntigravityBridgeState {
    pub fn label(&self) -> String {
        match self {
            Self::Linked => "linked".into(),
            Self::Missing => "missing".into(),
            Self::Dangling { target } => format!("dangling: {}", target.display()),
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
    Unreadable { error: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct CodexShadowHome {
    pub instance_id: String,
    pub shadow_dir: PathBuf,
    pub agents_path: PathBuf,
    pub expected_target: PathBuf,
    pub state: CodexShadowState,
}

#[derive(Debug, Clone, Serialize)]
pub struct T3Discovery {
    pub state_dir: PathBuf,
    pub settings_present: bool,
    pub instances: Vec<T3ProviderInstance>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsupported_instances: Vec<UnsupportedT3Instance>,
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
    let mut unsupported_instances = Vec::new();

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
                        match parse_provider_instance(id, entry, &env.home_dir) {
                            ParsedT3Instance::Supported(inst) => instances.push(inst),
                            ParsedT3Instance::Unsupported(unsup) => {
                                unsupported_instances.push(unsup);
                            }
                            ParsedT3Instance::Ignored => {}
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
    let codex_shadows =
        inspect_codex_shadows(state_dir, &expected_codex_target, &instances, &mut notes);

    T3Discovery {
        state_dir: state_dir.to_path_buf(),
        settings_present,
        instances,
        unsupported_instances,
        antigravity_homes,
        codex_shadows,
        notes,
    }
}

enum ParsedT3Instance {
    Supported(T3ProviderInstance),
    Unsupported(UnsupportedT3Instance),
    Ignored,
}

fn parse_provider_instance(id: &str, entry: &Value, home_dir: &Path) -> ParsedT3Instance {
    let Some(driver) = entry
        .get("driver")
        .or_else(|| entry.get("driverKind"))
        .and_then(Value::as_str)
    else {
        return ParsedT3Instance::Ignored;
    };

    let config = entry.get("config").and_then(Value::as_object);
    let explicit_enabled = entry.get("enabled").and_then(Value::as_bool).or_else(|| {
        config
            .and_then(|c| c.get("enabled"))
            .and_then(Value::as_bool)
    });

    let runtime = match driver {
        "codex" => RuntimeKind::Codex,
        "claude" | "claudeAgent" | "claude-code" => RuntimeKind::Claude,
        "opencode" => RuntimeKind::Opencode,
        "antigravity" => RuntimeKind::Antigravity,
        "cursor" => RuntimeKind::Cursor,
        "grok" => RuntimeKind::Grok,
        "pi" => RuntimeKind::Pi,
        "kiro" | "kiro-cli" => RuntimeKind::Kiro,
        other => {
            if explicit_enabled.unwrap_or(false) {
                return ParsedT3Instance::Unsupported(UnsupportedT3Instance {
                    id: id.to_string(),
                    driver: other.to_string(),
                });
            }
            return ParsedT3Instance::Ignored;
        }
    };

    // Match T3 Code's effective provider defaults: Codex and Claude default to enabled when
    // `enabled` is omitted; other providers default to disabled; legacy Grok ACP is retired.
    let enabled = match runtime {
        RuntimeKind::Grok => false,
        RuntimeKind::Codex | RuntimeKind::Claude => explicit_enabled.unwrap_or(true),
        RuntimeKind::Opencode
        | RuntimeKind::Antigravity
        | RuntimeKind::Cursor
        | RuntimeKind::Pi
        | RuntimeKind::Kiro => explicit_enabled.unwrap_or(false),
    };

    let custom_home_path = config
        .and_then(|c| c.get("homePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| resolve_t3_path(s, home_dir));

    let shadow_home_path = config
        .and_then(|c| c.get("shadowHomePath"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| resolve_t3_path(s, home_dir));

    let env_home_overrides = parse_t3_env_overrides(config, home_dir);

    ParsedT3Instance::Supported(T3ProviderInstance {
        id: id.to_string(),
        runtime,
        enabled,
        custom_home_path,
        shadow_home_path,
        env_home_overrides,
    })
}

fn resolve_t3_path(raw: &str, home_dir: &Path) -> PathBuf {
    let expanded = expand_tilde(Path::new(raw), home_dir);
    if expanded.is_absolute() {
        absolutize_path(&expanded).unwrap_or(expanded)
    } else {
        let joined = home_dir.join(expanded);
        absolutize_path(&joined).unwrap_or(joined)
    }
}

/// Inspect ONLY allowlisted runtime-home environment variable names in T3's per-instance
/// `config.environment` (array or object). Secret-backed or non-string entries are marked
/// `redacted: true` without reading or surfacing secret values.
fn parse_t3_env_overrides(
    config: Option<&serde_json::Map<String, Value>>,
    home_dir: &Path,
) -> Vec<T3EnvHomeOverride> {
    let Some(env_val) = config.and_then(|c| c.get("environment")) else {
        return Vec::new();
    };
    let mut out = Vec::new();

    let mut push_var = |name: &str, val: Option<&Value>, is_secret: bool| {
        let Some(&(_, runtime)) = T3_HOME_ENV_VARS.iter().find(|&&(k, _)| k == name) else {
            return;
        };
        if is_secret {
            out.push(T3EnvHomeOverride {
                env_var: name.to_string(),
                runtime,
                path: None,
                redacted: true,
            });
            return;
        }
        let Some(raw) = val.and_then(Value::as_str).map(str::trim) else {
            out.push(T3EnvHomeOverride {
                env_var: name.to_string(),
                runtime,
                path: None,
                redacted: true,
            });
            return;
        };
        if raw.is_empty() {
            return;
        }
        let resolved = resolve_t3_path(raw, home_dir);
        let effective = if name == "XDG_CONFIG_HOME" {
            resolved.join("opencode")
        } else {
            resolved
        };
        out.push(T3EnvHomeOverride {
            env_var: name.to_string(),
            runtime,
            path: Some(effective),
            redacted: false,
        });
    };

    if let Some(arr) = env_val.as_array() {
        for item in arr {
            let Some(obj) = item.as_object() else {
                continue;
            };
            let Some(name) = obj
                .get("name")
                .or_else(|| obj.get("key"))
                .and_then(Value::as_str)
            else {
                continue;
            };
            let is_secret = obj
                .get("secret")
                .or_else(|| obj.get("isSecret"))
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || obj.get("secretId").is_some();
            push_var(name.trim(), obj.get("value"), is_secret);
        }
    } else if let Some(obj) = env_val.as_object() {
        for (k, v) in obj {
            push_var(k.trim(), Some(v), false);
        }
    }

    out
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
                    match abs.canonicalize() {
                        Ok(resolved) if resolved == canonical_expected => {
                            AntigravityBridgeState::Linked
                        }
                        Ok(resolved) => AntigravityBridgeState::WrongTarget { target: resolved },
                        Err(_) => AntigravityBridgeState::Dangling { target: abs },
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
    default_expected_target: &Path,
    instances: &[T3ProviderInstance],
    notes: &mut Vec<String>,
) -> Vec<CodexShadowHome> {
    let mut entries: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    let mut seen_shadow_dirs = std::collections::BTreeSet::new();

    // 1. Inspect explicitly configured `shadowHomePath` entries first (matching each instance's
    //    actual shared home if customized).
    for inst in instances {
        if !inst.enabled || inst.runtime != RuntimeKind::Codex {
            continue;
        }
        if let Some(ref shadow_dir) = inst.shadow_home_path
            && shadow_dir.is_dir()
            && seen_shadow_dirs.insert(shadow_dir.clone())
        {
            let expected = inst
                .custom_home_path
                .as_ref()
                .map(|h| RuntimeKind::Codex.instruction_path_for_home(h))
                .unwrap_or_else(|| default_expected_target.to_path_buf());
            entries.push((inst.id.clone(), shadow_dir.clone(), expected));
        }
    }

    // 2. Inspect conventional `<state_dir>/providers/codex/*/shadow` directories.
    let codex_root = state_dir.join("providers").join("codex");
    if codex_root.exists() {
        match std::fs::read_dir(&codex_root) {
            Ok(rd) => {
                let mut found = Vec::new();
                for entry in rd.flatten() {
                    let shadow_dir = entry.path().join("shadow");
                    if shadow_dir.is_dir() && seen_shadow_dirs.insert(shadow_dir.clone()) {
                        let inst_id = entry.file_name().to_str().unwrap_or("unknown").to_string();
                        let expected = instances
                            .iter()
                            .find(|i| i.runtime == RuntimeKind::Codex && i.id == inst_id)
                            .and_then(|i| i.custom_home_path.as_ref())
                            .map(|h| RuntimeKind::Codex.instruction_path_for_home(h))
                            .unwrap_or_else(|| default_expected_target.to_path_buf());
                        found.push((inst_id, shadow_dir, expected));
                    }
                }
                found.sort_by(|a, b| a.0.cmp(&b.0));
                entries.extend(found);
            }
            Err(e) => {
                notes.push(format!(
                    "Cannot inspect T3 Codex provider homes at {}: {e}",
                    codex_root.display()
                ));
            }
        }
    }

    let mut out = Vec::new();
    for (instance_id, shadow_dir, expected_target) in entries {
        let canonical_expected = expected_target
            .canonicalize()
            .unwrap_or_else(|_| expected_target.clone());
        let agents_path = shadow_dir.join("AGENTS.md");
        let state = match std::fs::symlink_metadata(&agents_path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => CodexShadowState::Missing,
            Err(e) => CodexShadowState::Unreadable {
                error: e.to_string(),
            },
            Ok(meta) => {
                if !meta.file_type().is_symlink() {
                    CodexShadowState::RegularFileConflict
                } else {
                    match std::fs::read_link(&agents_path) {
                        Ok(raw) => {
                            let abs = if raw.is_absolute() {
                                raw
                            } else {
                                shadow_dir.join(raw)
                            };
                            match abs.canonicalize() {
                                Ok(resolved) if resolved == canonical_expected => {
                                    CodexShadowState::Linked
                                }
                                Ok(resolved) => CodexShadowState::WrongTarget { target: resolved },
                                Err(_) => CodexShadowState::WrongTarget { target: abs },
                            }
                        }
                        Err(e) => CodexShadowState::Unreadable {
                            error: e.to_string(),
                        },
                    }
                }
            }
        };
        out.push(CodexShadowHome {
            instance_id,
            shadow_dir,
            agents_path,
            expected_target,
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
    let target_exists = read_regular_optional(&target, &env.home_dir).is_ok_and(|o| o.is_some());
    let discovery = discover_t3(env, state_dir);
    let mut actions = Vec::new();

    for home in discovery.antigravity_homes {
        let outcome = match home.state {
            AntigravityBridgeState::Linked => BridgeActionOutcome::AlreadyLinked,
            AntigravityBridgeState::RegularFileConflict => BridgeActionOutcome::SkippedConflict(
                "destination is a regular file; refusing to overwrite inside T3 provider home"
                    .into(),
            ),
            AntigravityBridgeState::Dangling { target: existing } => {
                BridgeActionOutcome::SkippedConflict(format!(
                    "destination is a dangling symlink pointing to {}; inspect or remove before linking",
                    existing.display()
                ))
            }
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
