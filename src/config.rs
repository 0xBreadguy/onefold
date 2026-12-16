use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::env::{OnefoldEnv, absolutize_path, expand_tilde};
use crate::error::{OnefoldError, Result};
use crate::fs_safe::{
    MAX_CONFIG_FILE_BYTES, assert_safe_target, read_bounded_bytes, read_bounded_string,
};

pub const CURRENT_MANIFEST_SCHEMA: u32 = 1;
pub const ANTIGRAVITY_RULE_BYTE_LIMIT: usize = 24_000;
/// OpenCode (>= 2.5) silently drops global instruction files exceeding 512 KiB.
pub const OPENCODE_RULE_BYTE_LIMIT: usize = 524_288;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuntimeKind {
    Codex,
    Claude,
    Opencode,
    Antigravity,
    Cursor,
    Grok,
    Pi,
    Kiro,
}

impl RuntimeKind {
    /// Every runtime recognized by onefold (used for discovery scans and validation).
    pub const ALL: &'static [RuntimeKind] = &[
        RuntimeKind::Codex,
        RuntimeKind::Claude,
        RuntimeKind::Opencode,
        RuntimeKind::Antigravity,
        RuntimeKind::Cursor,
        RuntimeKind::Grok,
        RuntimeKind::Pi,
        RuntimeKind::Kiro,
    ];

    /// Default runtimes written by `onefold init` and used when `runtimes` is omitted.
    /// Opt-in runtimes (`grok`, `pi`, `kiro`) remain supported when explicitly enabled in
    /// `onefold.toml` or `host.toml`.
    pub const DEFAULT_RUNTIMES: &'static [RuntimeKind] = &[
        RuntimeKind::Codex,
        RuntimeKind::Claude,
        RuntimeKind::Opencode,
        RuntimeKind::Antigravity,
        RuntimeKind::Cursor,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            RuntimeKind::Codex => "codex",
            RuntimeKind::Claude => "claude",
            RuntimeKind::Opencode => "opencode",
            RuntimeKind::Antigravity => "antigravity",
            RuntimeKind::Cursor => "cursor",
            RuntimeKind::Grok => "grok",
            RuntimeKind::Pi => "pi",
            RuntimeKind::Kiro => "kiro",
        }
    }

    pub fn instruction_filename(self) -> &'static str {
        match self {
            RuntimeKind::Claude => "CLAUDE.md",
            RuntimeKind::Cursor => "onefold.mdc",
            RuntimeKind::Kiro => "onefold.md",
            RuntimeKind::Codex
            | RuntimeKind::Opencode
            | RuntimeKind::Antigravity
            | RuntimeKind::Grok
            | RuntimeKind::Pi => "AGENTS.md",
        }
    }

    pub fn default_config_home(self, home_dir: &Path) -> PathBuf {
        match self {
            RuntimeKind::Codex => home_dir.join(".codex"),
            RuntimeKind::Claude => home_dir.join(".claude"),
            RuntimeKind::Opencode => home_dir.join(".config").join("opencode"),
            RuntimeKind::Antigravity => home_dir.join(".gemini").join("config"),
            RuntimeKind::Cursor => home_dir.join(".cursor"),
            RuntimeKind::Grok => home_dir.join(".grok"),
            RuntimeKind::Pi => home_dir.join(".pi").join("agent"),
            RuntimeKind::Kiro => home_dir.join(".kiro"),
        }
    }

    pub fn instruction_path_for_home(self, config_home: &Path) -> PathBuf {
        match self {
            RuntimeKind::Cursor => config_home.join("rules").join(self.instruction_filename()),
            RuntimeKind::Kiro => config_home
                .join("steering")
                .join(self.instruction_filename()),
            _ => config_home.join(self.instruction_filename()),
        }
    }

    pub fn default_instruction_path(self, home_dir: &Path) -> PathBuf {
        self.instruction_path_for_home(&self.default_config_home(home_dir))
    }

    pub fn default_preamble(self) -> Option<&'static str> {
        match self {
            RuntimeKind::Cursor => Some(crate::markers::CURSOR_MDC_FRONTMATTER),
            _ => None,
        }
    }

    pub fn probe_binaries(self) -> &'static [&'static str] {
        match self {
            RuntimeKind::Codex => &["codex"],
            RuntimeKind::Claude => &["claude"],
            RuntimeKind::Opencode => &["opencode"],
            RuntimeKind::Antigravity => &["agy"],
            RuntimeKind::Cursor => &["cursor-agent", "cursor"],
            RuntimeKind::Grok => &["grok"],
            RuntimeKind::Pi => &["pi"],
            RuntimeKind::Kiro => &["kiro-cli", "kiro"],
        }
    }
}

impl fmt::Display for RuntimeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

pub const KNOWN_RUNTIME_ALIASES: &[(&str, &str)] = &[
    ("codex", "codex"),
    ("claude", "claude"),
    ("claude-code", "claude"),
    ("opencode", "opencode"),
    ("antigravity", "antigravity"),
    ("agy", "antigravity"),
    ("cursor", "cursor"),
    ("cursor-agent", "cursor"),
    ("grok", "grok"),
    ("grok-build", "grok"),
    ("pi", "pi"),
    ("kiro", "kiro"),
    ("kiro-cli", "kiro"),
];

/// Suggest a known runtime name when `raw` looks like a close typo (Damerau-Levenshtein
/// distance 1, or <= 2 for targets of length >= 8). Non-typo future names return `None`.
pub fn suggest_runtime_typo(raw: &str) -> Option<&'static str> {
    let needle = raw.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return None;
    }
    let mut best: Option<(usize, &'static str)> = None;
    for &(alias, canonical) in KNOWN_RUNTIME_ALIASES {
        let max_dist = if alias.len() >= 8 { 2 } else { 1 };
        let dist = damerau_levenshtein(&needle, alias);
        if dist > 0 && dist <= max_dist && best.is_none_or(|(b, _)| dist < b) {
            best = Some((dist, canonical));
        }
    }
    best.map(|(_, canonical)| canonical)
}

fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let n = a.len();
    let m = b.len();
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in dp.iter_mut().enumerate().take(n + 1) {
        row[0] = i;
    }
    for (j, cell) in dp[0].iter_mut().enumerate().take(m + 1) {
        *cell = j;
    }
    for i in 1..=n {
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut val = (dp[i - 1][j] + 1)
                .min(dp[i][j - 1] + 1)
                .min(dp[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                val = val.min(dp[i - 2][j - 2] + 1);
            }
            dp[i][j] = val;
        }
    }
    dp[n][m]
}

impl FromStr for RuntimeKind {
    type Err = OnefoldError;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "codex" => Ok(RuntimeKind::Codex),
            "claude" | "claude-code" => Ok(RuntimeKind::Claude),
            "opencode" => Ok(RuntimeKind::Opencode),
            "antigravity" | "agy" => Ok(RuntimeKind::Antigravity),
            "cursor" | "cursor-agent" => Ok(RuntimeKind::Cursor),
            "grok" | "grok-build" => Ok(RuntimeKind::Grok),
            "pi" => Ok(RuntimeKind::Pi),
            "kiro" | "kiro-cli" => Ok(RuntimeKind::Kiro),
            other => Err(OnefoldError::Config(format!(
                "unknown runtime '{other}' (expected one of: codex, claude, opencode, antigravity, cursor, grok, pi, kiro)"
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
    pub allow_override: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedOverlay {
    pub label: String,
    pub path: PathBuf,
    pub allow_override: bool,
}

fn default_true() -> bool {
    true
}
fn default_schema() -> u32 {
    CURRENT_MANIFEST_SCHEMA
}
fn default_runtimes() -> Vec<RuntimeKind> {
    RuntimeKind::DEFAULT_RUNTIMES.to_vec()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostT3Overrides {
    #[serde(default)]
    pub discover: Option<bool>,
    #[serde(default)]
    pub link_antigravity: Option<bool>,
    #[serde(default)]
    pub state_dir: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExtraHomeSpec {
    runtime: String,
    path: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedExtraHome {
    pub runtime: RuntimeKind,
    pub config_home: PathBuf,
    pub instruction_path: PathBuf,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawHostConfig {
    #[serde(default = "default_schema")]
    schema: u32,
    #[serde(default)]
    runtimes: Option<Vec<String>>,
    #[serde(default)]
    skip_runtimes: Option<Vec<String>>,
    #[serde(default)]
    extra_homes: Vec<ExtraHomeSpec>,
    #[serde(default)]
    overlays: Vec<OverlaySpec>,
    #[serde(default)]
    t3: HostT3Overrides,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOnefoldManifest {
    #[serde(default = "default_schema")]
    schema: u32,
    #[serde(default = "default_runtime_strings")]
    runtimes: Vec<String>,
    #[serde(default)]
    t3: T3Config,
    #[serde(default)]
    overlays: Vec<OverlaySpec>,
}

fn default_runtime_strings() -> Vec<String> {
    RuntimeKind::DEFAULT_RUNTIMES
        .iter()
        .map(|r| r.as_str().to_string())
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OnefoldManifest {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default = "default_runtimes")]
    pub runtimes: Vec<RuntimeKind>,
    #[serde(default)]
    pub t3: T3Config,
    #[serde(default)]
    pub overlays: Vec<OverlaySpec>,
}

impl Default for OnefoldManifest {
    fn default() -> Self {
        Self {
            schema: CURRENT_MANIFEST_SCHEMA,
            runtimes: default_runtimes(),
            t3: T3Config::default(),
            overlays: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub manifest: OnefoldManifest,
    pub manifest_path: PathBuf,
    pub base_dir: PathBuf,
    pub overlays: Vec<ResolvedOverlay>,
    /// Number of leading entries in `overlays` declared by the shared `onefold.toml`.
    pub shared_overlay_count: usize,
    pub effective_t3_state_dir: PathBuf,
    /// Present when `<data_dir>/host.toml` exists on this machine.
    pub host_config_path: Option<PathBuf>,
    pub host_config_raw: Option<Vec<u8>>,
    /// Explicit host runtime list from `host.toml` (bypasses presence gating).
    pub host_runtimes_override: Option<Vec<RuntimeKind>>,
    /// Deny-list of runtimes from `host.toml` (applied alongside presence gating).
    pub host_skip_runtimes: Vec<RuntimeKind>,
    /// Additional host-local runtime config homes declared via `[[extra_homes]]` in `host.toml`
    /// (for multi-account launchers or T3 custom `homePath` profiles).
    pub host_extra_homes: Vec<ResolvedExtraHome>,
    /// True when `host.toml` explicitly set `[t3] link_antigravity = false`.
    pub host_disabled_antigravity_link: bool,
    /// Non-fatal forward-compat warnings (e.g., unknown runtime names skipped).
    pub warnings: Vec<String>,
}

impl LoadedConfig {
    pub fn load(env: &OnefoldEnv, cli_overlays: &[PathBuf]) -> Result<Self> {
        let manifest_path = env.config_dir.join("onefold.toml");
        if !manifest_path.exists() {
            return Err(OnefoldError::Config(format!(
                "manifest not found at {} — run `onefold init` first",
                manifest_path.display()
            )));
        }
        let raw = read_bounded_string(&manifest_path, MAX_CONFIG_FILE_BYTES)?;

        check_manifest_schema_first(&raw, &manifest_path, "manifest")?;

        let raw_manifest: RawOnefoldManifest = parse_strict_toml(&raw, &manifest_path)?;
        if raw_manifest.schema == 0 || raw_manifest.schema > CURRENT_MANIFEST_SCHEMA {
            return Err(OnefoldError::Config(format!(
                "manifest schema {} in {} is not supported by this onefold binary (v{}, max schema {}); upgrade onefold on this machine",
                raw_manifest.schema,
                manifest_path.display(),
                env!("CARGO_PKG_VERSION"),
                CURRENT_MANIFEST_SCHEMA
            )));
        }

        let mut warnings = Vec::new();
        let deduped =
            parse_lenient_runtimes(&raw_manifest.runtimes, &manifest_path, &mut warnings)?;
        if deduped.is_empty() {
            let hint = if raw_manifest.runtimes.is_empty() {
                "manifest must enable at least one runtime in `runtimes`".to_string()
            } else {
                format!(
                    "none of the runtimes in {} are recognized by onefold v{} — upgrade onefold on this machine",
                    manifest_path.display(),
                    env!("CARGO_PKG_VERSION")
                )
            };
            return Err(OnefoldError::Config(hint));
        }

        let mut manifest = OnefoldManifest {
            schema: raw_manifest.schema,
            runtimes: deduped,
            t3: raw_manifest.t3,
            overlays: raw_manifest.overlays,
        };

        let base_dir = env
            .config_dir
            .canonicalize()
            .map_err(|e| OnefoldError::io(&env.config_dir, e))?;

        let mut host_config_path = None;
        let mut host_config_raw = None;
        let mut host_runtimes_override = None;
        let mut host_skip_runtimes = Vec::new();
        let mut host_extra_homes = Vec::new();
        let mut host_disabled_antigravity_link = false;
        let mut host_overlay_specs = Vec::new();

        let candidate_host_path = env.host_config_path();
        if candidate_host_path.exists() {
            let host_bytes = read_bounded_bytes(&candidate_host_path, MAX_CONFIG_FILE_BYTES)?;
            let host_text = String::from_utf8(host_bytes.clone()).map_err(|_| {
                OnefoldError::Config(format!(
                    "host config is not valid UTF-8: {}",
                    candidate_host_path.display()
                ))
            })?;
            check_manifest_schema_first(&host_text, &candidate_host_path, "host config")?;
            let host: RawHostConfig = parse_strict_toml(&host_text, &candidate_host_path)?;
            if host.schema == 0 || host.schema > CURRENT_MANIFEST_SCHEMA {
                return Err(OnefoldError::Config(format!(
                    "host config schema {} in {} is not supported by this onefold binary (v{}, max schema {}); upgrade onefold on this machine",
                    host.schema,
                    candidate_host_path.display(),
                    env!("CARGO_PKG_VERSION"),
                    CURRENT_MANIFEST_SCHEMA
                )));
            }
            if host.runtimes.is_some() && host.skip_runtimes.is_some() {
                return Err(OnefoldError::Config(format!(
                    "host config {} cannot set both `runtimes` and `skip_runtimes`",
                    candidate_host_path.display()
                )));
            }
            if let Some(ref rt_list) = host.runtimes {
                let parsed = parse_strict_runtimes(rt_list, &candidate_host_path, "runtimes")?;
                if parsed.is_empty() {
                    return Err(OnefoldError::Config(format!(
                        "host config {} must enable at least one known runtime in `runtimes`",
                        candidate_host_path.display()
                    )));
                }
                host_runtimes_override = Some(parsed);
            }
            if let Some(ref skip_list) = host.skip_runtimes {
                host_skip_runtimes =
                    parse_strict_runtimes(skip_list, &candidate_host_path, "skip_runtimes")?;
            }
            let mut seen_extra_paths = BTreeSet::new();
            for spec in &host.extra_homes {
                let parsed_list = parse_strict_runtimes(
                    std::slice::from_ref(&spec.runtime),
                    &candidate_host_path,
                    "extra_homes.runtime",
                )?;
                let rt = parsed_list[0];
                let trimmed = spec.path.trim();
                if trimmed.is_empty() {
                    return Err(OnefoldError::Config(format!(
                        "host config {} `extra_homes` entry for '{rt}' has an empty `path`",
                        candidate_host_path.display()
                    )));
                }
                let expanded = expand_tilde(Path::new(trimmed), &env.home_dir);
                let config_home = if expanded.is_absolute() {
                    absolutize_path(&expanded)?
                } else {
                    absolutize_path(&env.home_dir.join(expanded))?
                };
                let instruction_path = rt.instruction_path_for_home(&config_home);
                assert_safe_target(&instruction_path, &env.home_dir)?;
                if seen_extra_paths.insert(instruction_path.clone()) {
                    host_extra_homes.push(ResolvedExtraHome {
                        runtime: rt,
                        config_home,
                        instruction_path,
                    });
                }
            }
            if let Some(discover) = host.t3.discover {
                manifest.t3.discover = discover;
            }
            if let Some(link_ag) = host.t3.link_antigravity {
                manifest.t3.link_antigravity = link_ag;
                if !link_ag {
                    host_disabled_antigravity_link = true;
                }
            }
            if let Some(ref state_dir) = host.t3.state_dir {
                manifest.t3.state_dir = Some(state_dir.clone());
            }
            host_overlay_specs = host.overlays;
            host_config_path = Some(candidate_host_path);
            host_config_raw = Some(host_bytes);
        }

        let mut overlays = Vec::new();
        let mut seen_overlay_paths = BTreeSet::new();
        seen_overlay_paths.insert(base_dir.clone());

        for spec in &manifest.overlays {
            append_overlay_spec(
                spec,
                &base_dir,
                &env.home_dir,
                &mut seen_overlay_paths,
                &mut overlays,
            )?;
        }
        let shared_overlay_count = overlays.len();

        for spec in &host_overlay_specs {
            append_overlay_spec(
                spec,
                &base_dir,
                &env.home_dir,
                &mut seen_overlay_paths,
                &mut overlays,
            )?;
        }

        for cli_path in cli_overlays {
            let raw = cli_path.to_string_lossy().to_string();
            let expanded = expand_tilde(cli_path, &env.home_dir);
            let resolved = expanded.canonicalize().map_err(|e| {
                OnefoldError::Overlay(format!(
                    "CLI overlay '{}' could not be resolved: {e}",
                    cli_path.display()
                ))
            })?;
            validate_overlay_dir(&resolved)?;
            if !seen_overlay_paths.insert(resolved.clone()) {
                return Err(OnefoldError::Overlay(format!(
                    "duplicate or self-referential CLI overlay directory: {}",
                    resolved.display()
                )));
            }
            overlays.push(ResolvedOverlay {
                label: raw,
                path: resolved,
                allow_override: false,
            });
        }

        if !manifest.t3.discover && manifest.t3.link_antigravity {
            return Err(OnefoldError::Config(
                "contradictory [t3] configuration: `link_antigravity = true` requires `discover = true` (set `discover = true` or run `onefold t3 link-antigravity --apply` explicitly)".into(),
            ));
        }

        let effective_t3_state_dir = if env.t3_state_dir_explicit {
            env.t3_state_dir.clone()
        } else if let Some(ref custom) = manifest.t3.state_dir {
            let trimmed = custom.trim();
            if trimmed.is_empty() {
                env.t3_state_dir.clone()
            } else {
                let expanded = expand_tilde(Path::new(trimmed), &env.home_dir);
                if expanded.is_absolute() {
                    absolutize_path(&expanded)?
                } else {
                    absolutize_path(&base_dir.join(expanded))?
                }
            }
        } else {
            env.t3_state_dir.clone()
        };

        Ok(Self {
            manifest,
            manifest_path,
            base_dir,
            overlays,
            shared_overlay_count,
            effective_t3_state_dir,
            host_config_path,
            host_config_raw,
            host_runtimes_override,
            host_skip_runtimes,
            host_extra_homes,
            host_disabled_antigravity_link,
            warnings,
        })
    }
}

fn check_manifest_schema_first(raw: &str, path: &Path, label: &str) -> Result<()> {
    let val: toml::Value = toml::from_str(raw).map_err(|e| OnefoldError::Toml {
        path: path.to_path_buf(),
        source: Box::new(e),
    })?;
    if let Some(schema_val) = val.get("schema") {
        let Some(schema_num) = schema_val.as_integer() else {
            return Err(OnefoldError::Config(format!(
                "invalid non-integer `schema` in {}",
                path.display()
            )));
        };
        if schema_num <= 0 {
            return Err(OnefoldError::Config(format!(
                "invalid {label} schema {schema_num} in {} (expected 1..={CURRENT_MANIFEST_SCHEMA})",
                path.display()
            )));
        }
        if schema_num > CURRENT_MANIFEST_SCHEMA as i64 {
            return Err(OnefoldError::Config(format!(
                "{label} schema {schema_num} in {} is newer than this onefold binary (v{}, max schema {CURRENT_MANIFEST_SCHEMA}); upgrade onefold on this machine",
                path.display(),
                env!("CARGO_PKG_VERSION")
            )));
        }
    }
    Ok(())
}

fn parse_strict_toml<T: for<'de> Deserialize<'de>>(raw: &str, path: &Path) -> Result<T> {
    toml::from_str(raw).map_err(|e| {
        let msg = e.to_string();
        if msg.contains("unknown field") {
            OnefoldError::Config(format!(
                "failed to parse {} ({msg}; this config may require a newer onefold — installed v{})",
                path.display(),
                env!("CARGO_PKG_VERSION")
            ))
        } else {
            OnefoldError::Toml {
                path: path.to_path_buf(),
                source: Box::new(e),
            }
        }
    })
}

fn parse_lenient_runtimes(
    raw_list: &[String],
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<Vec<RuntimeKind>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for raw in raw_list {
        match RuntimeKind::from_str(raw) {
            Ok(rt) => {
                if seen.insert(rt) {
                    out.push(rt);
                }
            }
            Err(_) => {
                let trimmed = raw.trim();
                if let Some(suggestion) = suggest_runtime_typo(trimmed) {
                    return Err(OnefoldError::Config(format!(
                        "unknown runtime '{}' in {} (did you mean '{}'?)",
                        trimmed,
                        path.display(),
                        suggestion
                    )));
                }
                warnings.push(format!(
                    "ignoring unknown runtime '{}' in {} (upgrade onefold if this is a newer runtime)",
                    trimmed,
                    path.display()
                ));
            }
        }
    }
    Ok(out)
}

fn parse_strict_runtimes(
    raw_list: &[String],
    path: &Path,
    field: &str,
) -> Result<Vec<RuntimeKind>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for raw in raw_list {
        match RuntimeKind::from_str(raw) {
            Ok(rt) => {
                if seen.insert(rt) {
                    out.push(rt);
                }
            }
            Err(_) => {
                let trimmed = raw.trim();
                let hint = if let Some(suggestion) = suggest_runtime_typo(trimmed) {
                    format!("did you mean '{suggestion}'?")
                } else {
                    "expected one of: codex, claude, opencode, antigravity, cursor, grok, pi, kiro"
                        .into()
                };
                return Err(OnefoldError::Config(format!(
                    "unknown runtime '{}' in {} `{field}` ({hint})",
                    trimmed,
                    path.display()
                )));
            }
        }
    }
    Ok(out)
}

fn append_overlay_spec(
    spec: &OverlaySpec,
    base_dir: &Path,
    home_dir: &Path,
    seen_overlay_paths: &mut BTreeSet<PathBuf>,
    overlays: &mut Vec<ResolvedOverlay>,
) -> Result<()> {
    let (raw_path, allow_override) = match spec {
        OverlaySpec::Path(p) => (p.as_str(), false),
        OverlaySpec::Detailed(t) => (t.path.as_str(), t.allow_override),
    };
    let resolved = resolve_overlay_path(raw_path, base_dir, home_dir)?;
    validate_overlay_dir(&resolved)?;
    if !seen_overlay_paths.insert(resolved.clone()) {
        return Err(OnefoldError::Overlay(format!(
            "duplicate or self-referential overlay directory: {}",
            resolved.display()
        )));
    }
    overlays.push(ResolvedOverlay {
        label: raw_path.to_string(),
        path: resolved,
        allow_override,
    });
    Ok(())
}

fn resolve_overlay_path(raw: &str, base_dir: &Path, home_dir: &Path) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(OnefoldError::Overlay(
            "overlay path must not be empty".into(),
        ));
    }
    let expanded = expand_tilde(Path::new(trimmed), home_dir);
    let candidate = if expanded.is_absolute() {
        expanded
    } else {
        base_dir.join(expanded)
    };
    candidate.canonicalize().map_err(|e| {
        OnefoldError::Overlay(format!(
            "overlay path '{trimmed}' does not exist or cannot be accessed: {e}"
        ))
    })
}

/// Overlays supply content only (`core.md`, `modules/`) and may never carry a
/// nested manifest (`onefold.toml`, `host.toml`, `onefold.local.toml`) to chain overlays
/// or redirect install destinations.
fn validate_overlay_dir(dir: &Path) -> Result<()> {
    if !dir.is_dir() {
        return Err(OnefoldError::Overlay(format!(
            "overlay '{}' is not a directory",
            dir.display()
        )));
    }
    for forbidden in ["onefold.toml", "host.toml", "onefold.local.toml"] {
        let nested_manifest = dir.join(forbidden);
        if nested_manifest.exists() {
            return Err(OnefoldError::Overlay(format!(
                "overlay '{}' contains {forbidden}; overlays are content-only and cannot chain manifests or redirect destinations",
                dir.display()
            )));
        }
    }
    Ok(())
}

pub fn validate_portable_path_component(name: &str, context: &str) -> Result<()> {
    if name.is_empty() {
        return Err(OnefoldError::Config(format!(
            "invalid {context}: empty path component"
        )));
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(OnefoldError::Config(format!(
            "invalid {context} '{name}': trailing dots or spaces are not portable across Windows"
        )));
    }
    if name.chars().any(|c| {
        c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    }) {
        return Err(OnefoldError::Config(format!(
            "invalid {context} '{name}': contains characters that are not portable across filesystems"
        )));
    }
    let stem = name.split('.').next().unwrap_or(name);
    let upper = stem.to_ascii_uppercase();
    let is_reserved = matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    );
    if is_reserved {
        return Err(OnefoldError::Config(format!(
            "invalid {context} '{name}': Windows reserved device name is not portable"
        )));
    }
    Ok(())
}

pub fn validate_module_id(name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 64 {
        return Err(OnefoldError::Config(format!(
            "invalid module id '{name}': length must be 1..=64"
        )));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap();
    if !first.is_ascii_alphanumeric() {
        return Err(OnefoldError::Config(format!(
            "invalid module id '{name}': must start with ASCII alphanumeric"
        )));
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(OnefoldError::Config(format!(
            "invalid module id '{name}': allowed characters are [A-Za-z0-9_-]"
        )));
    }
    validate_portable_path_component(name, "module id")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typo_suggestions_catch_near_misses_without_flagging_future_names() {
        assert_eq!(suggest_runtime_typo("claud"), Some("claude"));
        assert_eq!(suggest_runtime_typo("grock"), Some("grok"));
        assert_eq!(suggest_runtime_typo("cursr"), Some("cursor"));
        assert_eq!(suggest_runtime_typo("antigravtiy"), Some("antigravity"));
        assert_eq!(suggest_runtime_typo("cody"), None);
        assert_eq!(suggest_runtime_typo("future-runtime"), None);
        assert_eq!(
            RuntimeKind::from_str("cursor-agent").unwrap(),
            RuntimeKind::Cursor
        );
    }
}
