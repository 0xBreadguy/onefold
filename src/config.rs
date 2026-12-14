use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::env::{KithEnv, expand_tilde};
use crate::error::{KithError, Result};

pub const CURRENT_MANIFEST_SCHEMA: u32 = 1;
pub const ANTIGRAVITY_RULE_BYTE_LIMIT: usize = 24_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeKind {
    Codex,
    Claude,
    Opencode,
    Antigravity,
    Grok,
}

impl RuntimeKind {
    pub const ALL: &'static [RuntimeKind] = &[
        RuntimeKind::Codex,
        RuntimeKind::Claude,
        RuntimeKind::Opencode,
        RuntimeKind::Antigravity,
        RuntimeKind::Grok,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RuntimeKind::Codex => "codex",
            RuntimeKind::Claude => "claude",
            RuntimeKind::Opencode => "opencode",
            RuntimeKind::Antigravity => "antigravity",
            RuntimeKind::Grok => "grok",
        }
    }

    pub fn instruction_filename(self) -> &'static str {
        match self {
            RuntimeKind::Claude => "CLAUDE.md",
            RuntimeKind::Codex
            | RuntimeKind::Opencode
            | RuntimeKind::Antigravity
            | RuntimeKind::Grok => "AGENTS.md",
        }
    }

    pub fn default_config_home(self, home_dir: &Path) -> PathBuf {
        match self {
            RuntimeKind::Codex => home_dir.join(".codex"),
            RuntimeKind::Claude => home_dir.join(".claude"),
            RuntimeKind::Opencode => home_dir.join(".config").join("opencode"),
            RuntimeKind::Antigravity => home_dir.join(".gemini").join("config"),
            RuntimeKind::Grok => home_dir.join(".grok"),
        }
    }

    pub fn default_instruction_path(self, home_dir: &Path) -> PathBuf {
        self.default_config_home(home_dir)
            .join(self.instruction_filename())
    }

    pub fn probe_binary(self) -> &'static str {
        match self {
            RuntimeKind::Codex => "codex",
            RuntimeKind::Claude => "claude",
            RuntimeKind::Opencode => "opencode",
            RuntimeKind::Antigravity => "agy",
            RuntimeKind::Grok => "grok",
        }
    }
}

impl fmt::Display for RuntimeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RuntimeKind {
    type Err = KithError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "codex" => Ok(RuntimeKind::Codex),
            "claude" | "claude-code" => Ok(RuntimeKind::Claude),
            "opencode" => Ok(RuntimeKind::Opencode),
            "antigravity" | "agy" => Ok(RuntimeKind::Antigravity),
            "grok" | "grok-build" => Ok(RuntimeKind::Grok),
            other => Err(KithError::Config(format!(
                "unknown runtime '{other}' (expected one of: codex, claude, opencode, antigravity, grok)"
            ))),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct T3Config {
    #[serde(default = "default_true")]
    pub discover: bool,
    #[serde(default)]
    pub link_antigravity: bool,
    #[serde(default)]
    pub state_dir: Option<String>,
}

impl Default for T3Config {
    fn default() -> Self {
        Self {
            discover: true,
            link_antigravity: false,
            state_dir: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OverlaySpec {
    Path(String),
    Detailed(OverlayTable),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OverlayTable {
    pub path: String,
    #[serde(default)]
    pub allow_profile_override: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedOverlay {
    pub label: String,
    pub path: PathBuf,
    pub allow_profile_override: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckDefaults {
    #[serde(default = "default_head_lines")]
    pub head_lines: usize,
    #[serde(default = "default_tail_lines")]
    pub tail_lines: usize,
    #[serde(default = "default_pass_tail_lines")]
    pub pass_tail_lines: usize,
    #[serde(default = "default_max_bytes")]
    pub max_bytes: usize,
}

impl Default for CheckDefaults {
    fn default() -> Self {
        Self {
            head_lines: default_head_lines(),
            tail_lines: default_tail_lines(),
            pass_tail_lines: default_pass_tail_lines(),
            max_bytes: default_max_bytes(),
        }
    }
}

fn default_true() -> bool {
    true
}
fn default_schema() -> u32 {
    CURRENT_MANIFEST_SCHEMA
}
fn default_runtimes() -> Vec<RuntimeKind> {
    RuntimeKind::ALL.to_vec()
}
fn default_head_lines() -> usize {
    15
}
fn default_tail_lines() -> usize {
    30
}
fn default_pass_tail_lines() -> usize {
    8
}
fn default_max_bytes() -> usize {
    6 * 1024
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileConfig {
    /// Optional runtime allowlist for this profile (defaults to all enabled runtimes).
    #[serde(default)]
    pub runtimes: Option<Vec<RuntimeKind>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KithManifest {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default = "default_runtimes")]
    pub runtimes: Vec<RuntimeKind>,
    #[serde(default)]
    pub t3: T3Config,
    #[serde(default)]
    pub overlays: Vec<OverlaySpec>,
    #[serde(default)]
    pub profiles: BTreeMap<String, ProfileConfig>,
    #[serde(default)]
    pub check: CheckDefaults,
}

impl Default for KithManifest {
    fn default() -> Self {
        Self {
            schema: CURRENT_MANIFEST_SCHEMA,
            runtimes: default_runtimes(),
            t3: T3Config::default(),
            overlays: Vec::new(),
            profiles: BTreeMap::new(),
            check: CheckDefaults::default(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub manifest: KithManifest,
    pub manifest_path: PathBuf,
    pub base_dir: PathBuf,
    pub overlays: Vec<ResolvedOverlay>,
    pub effective_t3_state_dir: PathBuf,
}

impl LoadedConfig {
    pub fn load(env: &KithEnv, cli_overlays: &[PathBuf]) -> Result<Self> {
        let manifest_path = env.config_dir.join("kith.toml");
        if !manifest_path.exists() {
            return Err(KithError::Config(format!(
                "manifest not found at {} — run `kith init` first",
                manifest_path.display()
            )));
        }
        let raw = std::fs::read_to_string(&manifest_path)
            .map_err(|e| KithError::io(&manifest_path, e))?;
        let manifest: KithManifest = toml::from_str(&raw).map_err(|e| KithError::Toml {
            path: manifest_path.clone(),
            source: e,
        })?;

        if manifest.schema != CURRENT_MANIFEST_SCHEMA {
            return Err(KithError::Config(format!(
                "unsupported manifest schema {} in {} (expected {})",
                manifest.schema,
                manifest_path.display(),
                CURRENT_MANIFEST_SCHEMA
            )));
        }

        // Deduplicate runtimes while preserving declaration order.
        let mut seen_runtimes = BTreeSet::new();
        let mut deduped = Vec::new();
        for rt in &manifest.runtimes {
            if seen_runtimes.insert(*rt) {
                deduped.push(*rt);
            }
        }
        if deduped.is_empty() {
            return Err(KithError::Config(
                "manifest must enable at least one runtime in `runtimes`".into(),
            ));
        }

        let mut manifest = manifest;
        manifest.runtimes = deduped;

        for (profile_id, cfg) in &manifest.profiles {
            validate_profile_id(profile_id)?;
            if let Some(ref rts) = cfg.runtimes
                && rts.is_empty()
            {
                return Err(KithError::Config(format!(
                    "profiles.{profile_id}.runtimes must not be empty (omit it to include in all runtimes)"
                )));
            }
        }

        let base_dir = env
            .config_dir
            .canonicalize()
            .map_err(|e| KithError::io(&env.config_dir, e))?;

        let mut overlays = Vec::new();
        let mut seen_overlay_paths = BTreeSet::new();
        seen_overlay_paths.insert(base_dir.clone());

        for spec in &manifest.overlays {
            let (raw_path, allow_override) = match spec {
                OverlaySpec::Path(p) => (p.as_str(), false),
                OverlaySpec::Detailed(t) => (t.path.as_str(), t.allow_profile_override),
            };
            let resolved = resolve_overlay_path(raw_path, &base_dir, &env.home_dir)?;
            validate_overlay_dir(&resolved)?;
            if !seen_overlay_paths.insert(resolved.clone()) {
                return Err(KithError::Overlay(format!(
                    "duplicate or self-referential overlay directory: {}",
                    resolved.display()
                )));
            }
            overlays.push(ResolvedOverlay {
                label: raw_path.to_string(),
                path: resolved,
                allow_profile_override: allow_override,
            });
        }

        for cli_path in cli_overlays {
            let raw = cli_path.to_string_lossy().to_string();
            let expanded = expand_tilde(cli_path, &env.home_dir);
            let resolved = expanded.canonicalize().map_err(|e| {
                KithError::Overlay(format!(
                    "CLI overlay '{}' could not be resolved: {e}",
                    cli_path.display()
                ))
            })?;
            validate_overlay_dir(&resolved)?;
            if !seen_overlay_paths.insert(resolved.clone()) {
                return Err(KithError::Overlay(format!(
                    "duplicate or self-referential CLI overlay directory: {}",
                    resolved.display()
                )));
            }
            overlays.push(ResolvedOverlay {
                label: raw,
                path: resolved,
                allow_profile_override: false,
            });
        }

        let effective_t3_state_dir = if let Some(ref custom) = manifest.t3.state_dir {
            let trimmed = custom.trim();
            if trimmed.is_empty() {
                env.t3_state_dir.clone()
            } else {
                expand_tilde(Path::new(trimmed), &env.home_dir)
            }
        } else {
            env.t3_state_dir.clone()
        };

        Ok(Self {
            manifest,
            manifest_path,
            base_dir,
            overlays,
            effective_t3_state_dir,
        })
    }
}

fn resolve_overlay_path(raw: &str, base_dir: &Path, home_dir: &Path) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(KithError::Overlay("overlay path must not be empty".into()));
    }
    let expanded = expand_tilde(Path::new(trimmed), home_dir);
    let candidate = if expanded.is_absolute() {
        expanded
    } else {
        base_dir.join(expanded)
    };
    candidate.canonicalize().map_err(|e| {
        KithError::Overlay(format!(
            "overlay path '{trimmed}' does not exist or cannot be accessed: {e}"
        ))
    })
}

/// Enforce the local-authority trust boundary: overlays supply content only
/// (`identity.md`, `agreements.md`, `profiles/*.md`) and may never carry a
/// nested `kith.toml` to chain further overlays or alter install destinations.
fn validate_overlay_dir(dir: &Path) -> Result<()> {
    if !dir.is_dir() {
        return Err(KithError::Overlay(format!(
            "overlay '{}' is not a directory",
            dir.display()
        )));
    }
    let nested_manifest = dir.join("kith.toml");
    if nested_manifest.exists() {
        return Err(KithError::Overlay(format!(
            "overlay '{}' contains kith.toml; overlays are content-only and cannot chain manifests or redirect destinations",
            dir.display()
        )));
    }
    Ok(())
}

pub fn validate_profile_id(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 64 {
        return Err(KithError::Config(format!(
            "invalid profile name '{name}': length must be 1..=64"
        )));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap();
    if !first.is_ascii_alphanumeric() {
        return Err(KithError::Config(format!(
            "invalid profile name '{name}': must start with ASCII alphanumeric"
        )));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(KithError::Config(format!(
            "invalid profile name '{name}': allowed characters are [A-Za-z0-9_-]"
        )));
    }
    Ok(())
}
