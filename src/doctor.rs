use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{
    ANTIGRAVITY_RULE_BYTE_LIMIT, LoadedConfig, OPENCODE_RULE_BYTE_LIMIT, RuntimeKind,
};
use crate::env::{OnefoldEnv, absolutize_path, expand_tilde};
use crate::error::{CommandErrorDetail, OnefoldError, Result};
use crate::fs_safe::{
    MAX_CONFIG_FILE_BYTES, read_bounded_bytes, read_regular_optional,
    read_regular_optional_bounded, with_reader_lock,
};
use crate::install::{hash_asset_bytes, path_within_root};
use crate::markers::{
    cursor_mdc_grok_exclusion_keys, extract_block, has_always_apply_frontmatter,
    splice_block_with_preamble,
};
use crate::receipts::ReceiptStore;
use crate::render::{LayerDigest, RenderedBundle, sha256_hex};
use crate::t3::{AntigravityBridgeState, CodexShadowState};
use crate::targets::{CustomHomeWarning, SkippedRuntime, TargetPlan};

pub const CURRENT_DOCTOR_REPORT_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetHealth {
    Ok,
    Outdated,
    Tampered,
    Missing,
    Conflict,
    Orphaned,
}

impl TargetHealth {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Outdated => "outdated",
            Self::Tampered => "tampered",
            Self::Missing => "missing",
            Self::Conflict => "conflict",
            Self::Orphaned => "orphaned",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NextAction {
    None,
    Install,
    Review,
}

#[derive(Debug, Clone, Serialize)]
pub struct RetiredTargetRow {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub health: TargetHealth,
    pub findings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DoctorErrorReport {
    pub report_schema: u32,
    pub command: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    pub next_action: NextAction,
    pub error: CommandErrorDetail,
}

impl DoctorErrorReport {
    pub fn from_error(err: &OnefoldError) -> Self {
        Self {
            report_schema: CURRENT_DOCTOR_REPORT_SCHEMA,
            command: "doctor".to_string(),
            onefold_version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            ok: false,
            next_action: NextAction::Review,
            error: CommandErrorDetail::from_error(err),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TargetDoctorRow {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub health: TargetHealth,
    pub total_bytes: Option<usize>,
    pub findings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe_binary_found: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub probe_binary_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AssetDoctorRow {
    pub key: String,
    pub path: PathBuf,
    pub health: TargetHealth,
    pub is_binary: bool,
    pub findings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub report_schema: u32,
    pub command: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    pub next_action: NextAction,
    pub config_dir: PathBuf,
    pub base_input_sha256: String,
    pub input_sha256: String,
    pub block_sha256: String,
    pub layers: Vec<LayerDigest>,
    pub local_override_active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_config_path: Option<PathBuf>,
    pub targets: Vec<TargetDoctorRow>,
    pub skipped_runtimes: Vec<SkippedRuntime>,
    pub retired_targets: Vec<RetiredTargetRow>,
    pub assets: Vec<AssetDoctorRow>,
    pub t3_antigravity_homes_total: usize,
    pub t3_antigravity_homes_linked: usize,
    pub t3_findings: Vec<String>,
    pub custom_home_warnings: Vec<CustomHomeWarning>,
    pub warnings: Vec<String>,
}

impl DoctorReport {
    pub fn format_human(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "onefold doctor: {} (v{}, {}, next_action: {})\n",
            if self.ok {
                "OK"
            } else {
                "DRIFT / FINDINGS DETECTED"
            },
            self.onefold_version,
            self.os,
            next_action_label(&self.next_action)
        ));
        out.push_str(&format!(
            "  base input_sha256: {}\n",
            self.base_input_sha256
        ));
        out.push_str(&format!("  source input_sha256: {}\n", self.input_sha256));
        out.push_str(&format!("  default block_sha256: {}\n", self.block_sha256));
        if let Some(ref host_path) = self.host_config_path {
            out.push_str(&format!("  host override: {}\n", host_path.display()));
        }
        for w in &self.warnings {
            out.push_str(&format!("  warning: {w}\n"));
        }

        out.push_str("\n  runtimes:\n");
        if self.targets.is_empty() {
            out.push_str("    (none active on this host)\n");
        }
        for row in &self.targets {
            let status = row.health.as_str();
            let bytes = row
                .total_bytes
                .map(|b| format!("{b} B"))
                .unwrap_or_else(|| "-".into());
            let probe = match (&row.probe_binary_found, &row.probe_binary_path) {
                (Some(true), Some(path)) => {
                    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("found");
                    let path_str = path.to_string_lossy();
                    let shim_tag = if path_str.contains("/mise/shims/")
                        || path_str.contains("\\mise\\shims\\")
                        || path_str.contains("/agent-accounts/bin/")
                    {
                        " (shim/wrapper)"
                    } else {
                        ""
                    };
                    format!(" [cli: {name}{shim_tag}]")
                }
                (Some(true), None) => " [cli: found]".into(),
                (Some(false), _) => " [cli: MISSING on PATH]".into(),
                (None, _) => String::new(),
            };
            out.push_str(&format!(
                "    - {:<12} {:<9} {} ({}){}\n",
                row.runtime.as_str(),
                status,
                row.path.display(),
                bytes,
                probe
            ));
            for finding in &row.findings {
                out.push_str(&format!("        ! {finding}\n"));
            }
        }

        if !self.skipped_runtimes.is_empty() {
            out.push_str("\n  skipped runtimes (not present or excluded on this host):\n");
            for s in &self.skipped_runtimes {
                out.push_str(&format!(
                    "    - {:<12} skipped   {} ({})\n",
                    s.runtime.as_str(),
                    s.config_home.display(),
                    s.reason
                ));
            }
        }

        if !self.retired_targets.is_empty() {
            out.push_str("\n  retired runtime targets (orphaned receipts):\n");
            for r in &self.retired_targets {
                out.push_str(&format!(
                    "    - {:<12} {:<9} {}\n",
                    r.runtime.as_str(),
                    r.health.as_str(),
                    r.path.display()
                ));
                for finding in &r.findings {
                    out.push_str(&format!("        ! {finding}\n"));
                }
            }
        }

        if !self.assets.is_empty() {
            out.push_str("\n  installed modules & references:\n");
            for a in &self.assets {
                let bin_tag = if a.is_binary { " [binary]" } else { "" };
                out.push_str(&format!(
                    "    - {:<28} {:<9} {}{}\n",
                    a.key,
                    a.health.as_str(),
                    a.path.display(),
                    bin_tag
                ));
                for finding in &a.findings {
                    out.push_str(&format!("        ! {finding}\n"));
                }
            }
        }

        if self.t3_antigravity_homes_total > 0 || !self.t3_findings.is_empty() {
            out.push_str(&format!(
                "\n  T3 integration (Antigravity homes linked: {}/{}):\n",
                self.t3_antigravity_homes_linked, self.t3_antigravity_homes_total
            ));
            for f in &self.t3_findings {
                out.push_str(&format!("    ! {f}\n"));
            }
            if self.t3_findings.is_empty() {
                out.push_str("    ok\n");
            }
        }

        if !self.custom_home_warnings.is_empty() {
            out.push_str("\n  T3 custom-home warnings (not managed automatically; add [[extra_homes]] in host.toml to manage):\n");
            for w in &self.custom_home_warnings {
                out.push_str(&format!(
                    "    - instance '{}' ({}) uses custom homePath: {}\n",
                    w.instance_id,
                    w.runtime,
                    w.custom_home_path.display()
                ));
            }
        }

        out
    }
}

fn next_action_label(a: &NextAction) -> &'static str {
    match a {
        NextAction::None => "none",
        NextAction::Install => "install",
        NextAction::Review => "review",
    }
}

pub fn run_doctor(
    env: &OnefoldEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
    probe: bool,
) -> Result<DoctorReport> {
    with_reader_lock(&env.lock_path(), &env.data_dir, || {
        run_doctor_unlocked(env, loaded, bundle, target_plan, probe)
    })
}

fn run_doctor_unlocked(
    env: &OnefoldEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
    probe: bool,
) -> Result<DoctorReport> {
    let receipts = ReceiptStore::load(&env.receipts_path())?;
    let mut target_rows = Vec::new();
    let mut active_target_keys = BTreeSet::new();
    let mut overall_ok = true;
    let mut needs_review = false;

    for target in &target_plan.targets {
        let mut findings = Vec::new();
        let mut total_bytes = None;
        let key = ReceiptStore::target_key(&target.instruction_path);
        active_target_keys.insert(key.clone());
        let receipt = receipts.targets.get(&key);

        let health = match read_regular_optional(&target.instruction_path, &env.home_dir) {
            Err(err) => {
                findings.push(err.to_string());
                needs_review = true;
                TargetHealth::Conflict
            }
            Ok(None) => {
                findings.push("instruction file is absent; run `onefold install --apply`".into());
                if target.runtime == RuntimeKind::Antigravity {
                    let projected = bundle.block_for(target.runtime).content.len() + 1;
                    if projected > ANTIGRAVITY_RULE_BYTE_LIMIT {
                        findings.push(format!(
                            "projected Antigravity file is {projected} bytes, exceeding the {ANTIGRAVITY_RULE_BYTE_LIMIT} byte limit; trim core.md or move detail into modules/ before installing"
                        ));
                        needs_review = true;
                    }
                }
                if target.runtime == RuntimeKind::Opencode {
                    let projected = bundle.block_for(target.runtime).content.len() + 1;
                    if projected > OPENCODE_RULE_BYTE_LIMIT {
                        findings.push(format!(
                            "projected OpenCode file is {projected} bytes, exceeding the {OPENCODE_RULE_BYTE_LIMIT} byte limit; trim core.md or move detail into modules/ before installing"
                        ));
                        needs_review = true;
                    }
                }
                TargetHealth::Missing
            }
            Ok(Some(bytes)) => {
                total_bytes = Some(bytes.len());
                let mut ag_over_limit = false;
                if target.runtime == RuntimeKind::Antigravity
                    && bytes.len() > ANTIGRAVITY_RULE_BYTE_LIMIT
                {
                    findings.push(format!(
                        "Antigravity truncates rule files above {ANTIGRAVITY_RULE_BYTE_LIMIT} bytes (currently {} bytes)",
                        bytes.len()
                    ));
                    needs_review = true;
                    ag_over_limit = true;
                }
                let mut oc_over_limit = false;
                if target.runtime == RuntimeKind::Opencode && bytes.len() > OPENCODE_RULE_BYTE_LIMIT
                {
                    findings.push(format!(
                        "OpenCode silently ignores instruction files above {OPENCODE_RULE_BYTE_LIMIT} bytes (currently {} bytes)",
                        bytes.len()
                    ));
                    needs_review = true;
                    oc_over_limit = true;
                }

                match String::from_utf8(bytes) {
                    Err(_) => {
                        findings.push("instruction file is not valid UTF-8".into());
                        needs_review = true;
                        TargetHealth::Conflict
                    }
                    Ok(text) => {
                        if target.runtime == RuntimeKind::Antigravity
                            && !ag_over_limit
                            && let Ok(outcome) = splice_block_with_preamble(
                                Some(&text),
                                &bundle.block_for(target.runtime).content,
                                target.runtime.default_preamble(),
                                &target.instruction_path,
                            )
                            && outcome.new_content.len() > ANTIGRAVITY_RULE_BYTE_LIMIT
                        {
                            findings.push(format!(
                                "projected Antigravity file after install is {} bytes, exceeding the {ANTIGRAVITY_RULE_BYTE_LIMIT} byte limit; trim core.md or move detail into modules/ before installing",
                                outcome.new_content.len()
                            ));
                            needs_review = true;
                        }
                        if target.runtime == RuntimeKind::Opencode
                            && !oc_over_limit
                            && let Ok(outcome) = splice_block_with_preamble(
                                Some(&text),
                                &bundle.block_for(target.runtime).content,
                                target.runtime.default_preamble(),
                                &target.instruction_path,
                            )
                            && outcome.new_content.len() > OPENCODE_RULE_BYTE_LIMIT
                        {
                            findings.push(format!(
                                "projected OpenCode file after install is {} bytes, exceeding the {OPENCODE_RULE_BYTE_LIMIT} byte limit; trim unmanaged text or core.md before installing",
                                outcome.new_content.len()
                            ));
                            needs_review = true;
                        }
                        let mut cursor_frontmatter_bad = false;
                        if target.runtime == RuntimeKind::Cursor
                            && !has_always_apply_frontmatter(&text)
                        {
                            findings.push(
                                "Cursor rule frontmatter is missing `alwaysApply: true`; Cursor / Grok Build (`cursor-agent`) will not load this file globally".into(),
                            );
                            needs_review = true;
                            cursor_frontmatter_bad = true;
                        }
                        match extract_block(&text, &target.instruction_path) {
                            Err(err) => {
                                findings.push(err.to_string());
                                needs_review = true;
                                TargetHealth::Conflict
                            }
                            Ok(None) => {
                                findings.push(
                                    "onefold managed block is absent; run `onefold install --apply`"
                                        .into(),
                                );
                                TargetHealth::Missing
                            }
                            Ok(Some((_, _, block))) => {
                                let on_disk_sha = sha256_hex(block.as_bytes());
                                match receipt {
                                    None => {
                                        findings.push(
                                            "managed block exists on disk with no onefold receipt; run `onefold install --adopt --apply` if intentional".into(),
                                        );
                                        needs_review = true;
                                        TargetHealth::Conflict
                                    }
                                    Some(rec) if on_disk_sha != rec.block_sha256 => {
                                        findings.push(
                                            "managed block was modified externally since last install (tampered)".into(),
                                        );
                                        needs_review = true;
                                        TargetHealth::Tampered
                                    }
                                    Some(rec)
                                        if rec.block_sha256
                                            != bundle.block_for(target.runtime).sha256
                                            || rec.input_sha256 != bundle.input_sha256 =>
                                    {
                                        findings.push(
                                            "config or overlay changed since last install; run `onefold install --apply`".into(),
                                        );
                                        if cursor_frontmatter_bad {
                                            TargetHealth::Conflict
                                        } else {
                                            TargetHealth::Outdated
                                        }
                                    }
                                    Some(_) if cursor_frontmatter_bad => TargetHealth::Conflict,
                                    Some(_) => TargetHealth::Ok,
                                }
                            }
                        }
                    }
                }
            }
        };

        if target.runtime == RuntimeKind::Codex {
            let override_path = target.config_home.join("AGENTS.override.md");
            if let Ok(sym_meta) = std::fs::symlink_metadata(&override_path) {
                match std::fs::metadata(&override_path) {
                    Err(e) => {
                        if sym_meta.file_type().is_symlink() {
                            findings.push(format!(
                                "global override {} is a dangling or unreadable symlink ({e})",
                                override_path.display()
                            ));
                            needs_review = true;
                        }
                    }
                    Ok(meta) if meta.is_file() && meta.len() > 0 => {
                        let non_whitespace =
                            match read_bounded_bytes(&override_path, MAX_CONFIG_FILE_BYTES) {
                                Ok(bytes) => !String::from_utf8_lossy(&bytes).trim().is_empty(),
                                Err(_) => true,
                            };
                        if non_whitespace {
                            findings.push(format!(
                                "global override {} shadows AGENTS.md",
                                override_path.display()
                            ));
                            needs_review = true;
                        }
                    }
                    Ok(_) => {}
                }
            }
        }

        let (probe_binary_found, probe_binary_path) = if probe {
            let candidates = target.runtime.probe_binaries();
            let found_path = candidates.iter().find_map(|bin| find_binary_on_path(bin));
            if found_path.is_none() {
                let label = if candidates.len() == 1 {
                    format!("'{}'", candidates[0])
                } else {
                    let quoted: Vec<String> = candidates.iter().map(|b| format!("'{b}'")).collect();
                    format!("({})", quoted.join(" or "))
                };
                findings.push(format!("runtime executable {label} not found on PATH"));
                needs_review = true;
            }
            (Some(found_path.is_some()), found_path)
        } else {
            (None, None)
        };

        if health != TargetHealth::Ok || !findings.is_empty() {
            overall_ok = false;
        }

        target_rows.push(TargetDoctorRow {
            runtime: target.runtime,
            path: target.instruction_path.clone(),
            health,
            total_bytes,
            findings,
            probe_binary_found,
            probe_binary_path,
        });
    }

    // Detect retired runtime targets still present in receipts.
    let mut retired_targets = Vec::new();
    for (key, rec) in &receipts.targets {
        if active_target_keys.contains(key) {
            continue;
        }
        let path = PathBuf::from(key);
        let mut findings = Vec::new();
        let health = if !path_within_root(&path, &env.home_dir) {
            findings.push(
                "stale target receipt points outside current home directory; run `onefold install --apply` to clean up"
                    .into(),
            );
            TargetHealth::Orphaned
        } else {
            match read_regular_optional(&path, &env.home_dir) {
                Err(err) => {
                    findings.push(err.to_string());
                    TargetHealth::Conflict
                }
                Ok(None) => {
                    findings.push(
                        "retired runtime receipt remains (file already absent); run `onefold install --apply` to drop receipt"
                            .into(),
                    );
                    TargetHealth::Orphaned
                }
                Ok(Some(bytes)) => match String::from_utf8(bytes) {
                    Err(_) => {
                        findings.push("retired instruction file is not valid UTF-8".into());
                        TargetHealth::Conflict
                    }
                    Ok(text) => match extract_block(&text, &path) {
                        Err(err) => {
                            findings.push(err.to_string());
                            TargetHealth::Conflict
                        }
                        Ok(None) => {
                            findings.push(
                                "retired runtime receipt remains (block already absent); run `onefold install --apply` to drop receipt"
                                    .into(),
                            );
                            TargetHealth::Orphaned
                        }
                        Ok(Some((_, _, block))) => {
                            let on_disk_sha = sha256_hex(block.as_bytes());
                            if on_disk_sha != rec.block_sha256 {
                                findings.push(
                                    "retired runtime's onefold block was edited externally; inspect or run `onefold install --adopt --apply`"
                                        .into(),
                                );
                                TargetHealth::Tampered
                            } else {
                                findings.push(
                                    "runtime is no longer active on this host; run `onefold install --apply` to retire its managed block"
                                        .into(),
                                );
                                TargetHealth::Orphaned
                            }
                        }
                    },
                },
            }
        };
        overall_ok = false;
        needs_review = true;
        retired_targets.push(RetiredTargetRow {
            runtime: rec.runtime,
            path,
            health,
            findings,
        });
    }

    // Verify all installed module bodies & reference assets (text and binary blobs).
    let mut asset_rows = Vec::new();
    let mut active_asset_keys = BTreeSet::new();
    for m in &bundle.modules {
        active_asset_keys.insert(m.id.clone());
        if let Some(rec) = receipts.assets.get(&m.id)
            && rec.install_path != m.install_path
        {
            needs_review = true;
        }
        let row = check_asset(
            env,
            &receipts,
            m.id.clone(),
            &m.install_path,
            &m.sha256,
            false,
        );
        if row.health != TargetHealth::Ok {
            overall_ok = false;
            if matches!(row.health, TargetHealth::Tampered | TargetHealth::Conflict) {
                needs_review = true;
            }
        }
        asset_rows.push(row);

        for r in &m.references {
            let key = format!("{}/references/{}", m.id, r.rel_path);
            active_asset_keys.insert(key.clone());
            let row = check_asset(env, &receipts, key, &r.install_path, &r.sha256, r.is_binary);
            if row.health != TargetHealth::Ok {
                overall_ok = false;
                if matches!(row.health, TargetHealth::Tampered | TargetHealth::Conflict) {
                    needs_review = true;
                }
            }
            asset_rows.push(row);
        }
    }

    // Detect orphaned assets still recorded in receipts.
    for (key, rec) in &receipts.assets {
        if active_asset_keys.contains(key) {
            continue;
        }
        overall_ok = false;
        needs_review = true;
        asset_rows.push(AssetDoctorRow {
            key: key.clone(),
            path: rec.install_path.clone(),
            health: TargetHealth::Orphaned,
            is_binary: rec.is_binary,
            findings: vec![
                "retired module asset still recorded in receipts; run `onefold install --apply` interactively to clean up"
                    .into(),
            ],
        });
    }

    let mut t3_findings = Vec::new();
    let mut ag_total = 0usize;
    let mut ag_linked = 0usize;
    let ag_enabled = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Antigravity);
    let codex_enabled = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Codex);

    if let Some(ref t3) = target_plan.t3 {
        for note in &t3.notes {
            t3_findings.push(note.clone());
            overall_ok = false;
            needs_review = true;
        }
        ag_total = t3.antigravity_homes.len();
        for home in &t3.antigravity_homes {
            match &home.state {
                AntigravityBridgeState::Linked => ag_linked += 1,
                AntigravityBridgeState::Missing => {
                    if ag_enabled {
                        if loaded.host_disabled_antigravity_link {
                            t3_findings.push(format!(
                                "T3 Antigravity home {} is unlinked (acknowledged by host.toml `link_antigravity = false`)",
                                home.agents_link_path.display()
                            ));
                        } else {
                            t3_findings.push(format!(
                                "T3 Antigravity home {} does not link shared AGENTS.md (fix: `onefold t3 link-antigravity --apply`)",
                                home.agents_link_path.display()
                            ));
                            overall_ok = false;
                            if !loaded.manifest.t3.link_antigravity {
                                needs_review = true;
                            }
                        }
                    }
                }
                AntigravityBridgeState::Dangling { target } => {
                    if ag_enabled {
                        t3_findings.push(format!(
                            "T3 Antigravity home {} is a dangling symlink pointing to {} (target missing; run `onefold install --apply` or inspect the link)",
                            home.agents_link_path.display(),
                            target.display()
                        ));
                        overall_ok = false;
                        needs_review = true;
                    }
                }
                AntigravityBridgeState::WrongTarget { target } => {
                    if ag_enabled {
                        t3_findings.push(format!(
                            "T3 Antigravity home {} links to {} instead of {}",
                            home.agents_link_path.display(),
                            target.display(),
                            home.expected_target.display()
                        ));
                        overall_ok = false;
                        needs_review = true;
                    }
                }
                AntigravityBridgeState::RegularFileConflict => {
                    if ag_enabled {
                        t3_findings.push(format!(
                            "T3 Antigravity home {} is a regular file instead of a symlink to {}",
                            home.agents_link_path.display(),
                            home.expected_target.display()
                        ));
                        overall_ok = false;
                        needs_review = true;
                    }
                }
                AntigravityBridgeState::Unreadable { error } => {
                    t3_findings.push(format!(
                        "Cannot inspect T3 Antigravity home {}: {error}",
                        home.agents_link_path.display()
                    ));
                    overall_ok = false;
                    needs_review = true;
                }
            }
        }

        for shadow in &t3.codex_shadows {
            match &shadow.state {
                CodexShadowState::Linked => {}
                CodexShadowState::RegularFileConflict => {
                    t3_findings.push(format!(
                        "T3 Codex shadow {} has a regular AGENTS.md file (conflicts with T3 shadow symlink contract)",
                        shadow.agents_path.display()
                    ));
                    overall_ok = false;
                    needs_review = true;
                }
                CodexShadowState::Missing => {
                    if codex_enabled {
                        t3_findings.push(format!(
                            "T3 Codex shadow {} is missing AGENTS.md symlink (-> {}); T3 Codex will not inherit global instructions until T3 refreshes the shadow",
                            shadow.agents_path.display(),
                            shadow.expected_target.display()
                        ));
                        overall_ok = false;
                        needs_review = true;
                    }
                }
                CodexShadowState::WrongTarget { target } => {
                    if codex_enabled {
                        t3_findings.push(format!(
                            "T3 Codex shadow {} links to {} instead of {}",
                            shadow.agents_path.display(),
                            target.display(),
                            shadow.expected_target.display()
                        ));
                        overall_ok = false;
                        needs_review = true;
                    }
                }
                CodexShadowState::Unreadable { error } => {
                    if codex_enabled {
                        t3_findings.push(format!(
                            "Cannot inspect T3 Codex shadow {}: {error}",
                            shadow.agents_path.display()
                        ));
                        overall_ok = false;
                        needs_review = true;
                    }
                }
            }
        }
    }

    // Surface receipt-owned Antigravity bridges recorded under a different T3 state_dir.
    for (link_key, rec) in &receipts.bridge_links {
        if rec.state_dir != loaded.effective_t3_state_dir {
            t3_findings.push(format!(
                "owned T3 Antigravity bridge receipt {link_key} belongs to a different T3 state_dir ({}); switch back or run `onefold uninstall --apply` to clean up",
                rec.state_dir.display()
            ));
            overall_ok = false;
            needs_review = true;
        }
    }

    let mut warnings = bundle.warnings.clone();
    warnings.extend(collect_runtime_warnings(env, loaded, bundle, target_plan));

    let next_action = if overall_ok {
        NextAction::None
    } else if needs_review {
        NextAction::Review
    } else {
        NextAction::Install
    };

    Ok(DoctorReport {
        report_schema: CURRENT_DOCTOR_REPORT_SCHEMA,
        command: "doctor".to_string(),
        onefold_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        ok: overall_ok,
        next_action,
        config_dir: env.config_dir.clone(),
        base_input_sha256: bundle.base_input_sha256.clone(),
        input_sha256: bundle.input_sha256.clone(),
        block_sha256: bundle.block_sha256.clone(),
        layers: bundle.layers.clone(),
        local_override_active: loaded.host_config_path.is_some(),
        host_config_path: loaded.host_config_path.clone(),
        targets: target_rows,
        skipped_runtimes: target_plan.skipped.clone(),
        retired_targets,
        assets: asset_rows,
        t3_antigravity_homes_total: ag_total,
        t3_antigravity_homes_linked: ag_linked,
        t3_findings,
        custom_home_warnings: target_plan.custom_home_warnings.clone(),
        warnings,
    })
}

/// Collect read-only runtime environment, compatibility, and shadowing warnings shared across
/// `doctor`, `install`, `install --diff`, and `why`.
pub fn collect_runtime_warnings(
    env: &OnefoldEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let host_cfg = env.host_config_path();

    check_runtime_env_override(
        env,
        target_plan,
        RuntimeKind::Codex,
        "CODEX_HOME",
        false,
        &host_cfg,
        &mut warnings,
    );
    check_runtime_env_override(
        env,
        target_plan,
        RuntimeKind::Claude,
        "CLAUDE_CONFIG_DIR",
        false,
        &host_cfg,
        &mut warnings,
    );
    check_runtime_env_override(
        env,
        target_plan,
        RuntimeKind::Grok,
        "GROK_HOME",
        false,
        &host_cfg,
        &mut warnings,
    );
    check_runtime_env_override(
        env,
        target_plan,
        RuntimeKind::Opencode,
        "OPENCODE_CONFIG_DIR",
        false,
        &host_cfg,
        &mut warnings,
    );
    check_runtime_env_override(
        env,
        target_plan,
        RuntimeKind::Opencode,
        "XDG_CONFIG_HOME",
        true,
        &host_cfg,
        &mut warnings,
    );
    check_runtime_env_override(
        env,
        target_plan,
        RuntimeKind::Antigravity,
        "GEMINI_HOME",
        false,
        &host_cfg,
        &mut warnings,
    );
    check_runtime_env_override(
        env,
        target_plan,
        RuntimeKind::Pi,
        "PI_CODING_AGENT_DIR",
        false,
        &host_cfg,
        &mut warnings,
    );

    if let Some(ref t3) = target_plan.t3 {
        for inst in &t3.instances {
            if !inst.enabled {
                continue;
            }
            for env_ov in &inst.env_home_overrides {
                if env_ov.redacted {
                    warnings.push(format!(
                        "T3 instance '{}' ({}) sets {} via a secret or non-literal value; verify whether onefold's canonical target reaches it",
                        inst.id, inst.runtime, env_ov.env_var
                    ));
                }
            }
        }
        for unsup in &t3.unsupported_instances {
            warnings.push(format!(
                "T3 enabled provider instance '{}' uses unsupported driver '{}' (not managed by onefold)",
                unsup.id, unsup.driver
            ));
        }
    }

    check_grok_compat_coverage(env, bundle, target_plan, &mut warnings);
    check_opencode_compat_and_instructions(env, target_plan, &mut warnings);
    check_antigravity_siblings_and_includes(env, bundle, target_plan, &mut warnings);
    check_claude_rules_duplicates(env, target_plan, &mut warnings);

    let _ = loaded;
    warnings
}

fn check_runtime_env_override(
    env: &OnefoldEnv,
    target_plan: &TargetPlan,
    runtime: RuntimeKind,
    env_var: &str,
    append_opencode_subdir: bool,
    host_cfg: &Path,
    warnings: &mut Vec<String>,
) {
    let Some(raw) = std::env::var_os(env_var) else {
        return;
    };
    if raw.is_empty() {
        return;
    }
    let raw_path = expand_tilde(Path::new(&raw), &env.home_dir);
    let raw_abs = absolutize_path(&raw_path).unwrap_or(raw_path);
    let effective_home = if append_opencode_subdir {
        raw_abs.join("opencode")
    } else {
        raw_abs
    };
    let effective_canon = effective_home
        .canonicalize()
        .unwrap_or_else(|_| effective_home.clone());

    // If any active target (canonical OR declared via `[[extra_homes]]`) already targets this
    // effective home, no override divergence exists.
    let active_for_rt: Vec<&crate::targets::RuntimeTarget> = target_plan
        .targets
        .iter()
        .filter(|t| t.runtime == runtime)
        .collect();
    for t in &active_for_rt {
        let t_canon = t
            .config_home
            .canonicalize()
            .unwrap_or_else(|_| t.config_home.clone());
        if effective_canon == t_canon {
            return;
        }
    }

    // Suppress T3-injected shadow/profile homes ONLY when verified Linked in T3 discovery.
    if let Some(ref t3) = target_plan.t3 {
        if runtime == RuntimeKind::Codex {
            let is_linked_shadow = t3.codex_shadows.iter().any(|s| {
                s.state == CodexShadowState::Linked
                    && s.shadow_dir
                        .canonicalize()
                        .unwrap_or_else(|_| s.shadow_dir.clone())
                        == effective_canon
            });
            if is_linked_shadow {
                return;
            }
        }
        if runtime == RuntimeKind::Antigravity {
            let is_linked_ag = t3.antigravity_homes.iter().any(|h| {
                if h.state != AntigravityBridgeState::Linked {
                    return false;
                }
                let prof_canon = h
                    .profile_dir
                    .canonicalize()
                    .unwrap_or_else(|_| h.profile_dir.clone());
                let cfg_dir = h.profile_dir.join("config");
                let cfg_canon = cfg_dir.canonicalize().unwrap_or(cfg_dir);
                effective_canon == prof_canon || effective_canon == cfg_canon
            });
            if is_linked_ag {
                return;
            }
        }
    }

    if let Some(primary) = active_for_rt.first() {
        warnings.push(format!(
            "{env_var} is set to {} in this shell, while onefold writes to {}; verify {} reads that path (or add `[[extra_homes]]` in {})",
            effective_home.display(),
            primary.instruction_path.display(),
            runtime.as_str(),
            host_cfg.display()
        ));
    } else if target_plan.skipped.iter().any(|s| s.runtime == runtime) {
        warnings.push(format!(
            "{env_var} is set to {} in this shell, but {} is currently skipped (canonical home {} absent); add `[[extra_homes]]` in {} if you want onefold to manage it",
            effective_home.display(),
            runtime.as_str(),
            runtime.default_config_home(&env.home_dir).display(),
            host_cfg.display()
        ));
    }
}

#[derive(Debug, Clone, Copy)]
struct GrokCompatCells {
    claude_agents: bool,
    cursor_rules: bool,
    config_parse_error: bool,
}

/// Detect when standalone `grok` CLI will load `onefold` 0x, 2x, or 3x, when a compat-only
/// source diverges from `grok`'s module scope, or when Cursor `.mdc` metadata excludes local
/// `grok` sessions.
fn check_grok_compat_coverage(
    env: &OnefoldEnv,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
    warnings: &mut Vec<String>,
) {
    let default_grok_home = RuntimeKind::Grok.default_config_home(&env.home_dir);
    let grok_home = std::env::var_os("GROK_HOME")
        .filter(|v| !v.is_empty())
        .map(|v| {
            let expanded = expand_tilde(Path::new(&v), &env.home_dir);
            absolutize_path(&expanded).unwrap_or(expanded)
        })
        .unwrap_or_else(|| default_grok_home.clone());

    let grok_active = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Grok);
    if !grok_active && !grok_home.is_dir() && !default_grok_home.is_dir() {
        return;
    }

    let grok_config_path = grok_home.join("config.toml");
    let compat = read_grok_compat_cells(&grok_config_path, &env.home_dir);
    if compat.config_parse_error {
        warnings.push(format!(
            "could not parse {} to verify grok compatibility flags (assuming default-enabled compat.claude.agents and compat.cursor.rules)",
            grok_config_path.display()
        ));
    }

    let grok_path = RuntimeKind::Grok.instruction_path_for_home(&grok_home);
    let claude_path = RuntimeKind::Claude.default_instruction_path(&env.home_dir);
    let cursor_path = RuntimeKind::Cursor.default_instruction_path(&env.home_dir);

    let claude_active = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Claude);
    let cursor_active = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Cursor);

    // Check on-disk Cursor `.mdc` for Grok exclusion keys (`scopedTo`, `environments`, `disabledEnvironments`).
    let mut cursor_excluded_by_metadata = false;
    let mut cursor_valid_on_disk = false;
    if let Ok(Some(bytes)) = read_regular_optional(&cursor_path, &env.home_dir)
        && let Ok(text) = String::from_utf8(bytes)
    {
        let excl = cursor_mdc_grok_exclusion_keys(&text);
        if !excl.is_empty() {
            cursor_excluded_by_metadata = true;
            warnings.push(format!(
                "{} contains Cursor metadata key(s) ({}) that cause standalone grok to skip the rule",
                cursor_path.display(),
                excl.join(", ")
            ));
        }
        if !cursor_excluded_by_metadata
            && has_always_apply_frontmatter(&text)
            && extract_block(&text, &cursor_path).ok().flatten().is_some()
        {
            cursor_valid_on_disk = true;
        }
    }

    let loads_grok =
        grok_active || file_has_onefold_block_unbounded_root(&grok_path, &env.home_dir, &grok_home);
    let loads_claude = compat.claude_agents
        && (claude_active || file_has_onefold_block(&claude_path, &env.home_dir));
    let loads_cursor = compat.cursor_rules
        && !cursor_excluded_by_metadata
        && (cursor_valid_on_disk || (cursor_active && !cursor_path.exists()));

    // Also scan `$GROK_HOME/rules/*.md` for any extra onefold blocks.
    let grok_rules_dir = grok_home.join("rules");
    if let Ok(rd) = std::fs::read_dir(&grok_rules_dir) {
        let mut rule_paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        rule_paths.sort();
        for rp in rule_paths.into_iter().take(64) {
            if rp.extension().and_then(|e| e.to_str()) == Some("md")
                && file_has_onefold_block_unbounded_root(&rp, &env.home_dir, &grok_home)
            {
                warnings.push(format!(
                    "grok rules file {} also contains a onefold block; standalone grok loads rules/*.md additively alongside global instructions",
                    rp.display()
                ));
            }
        }
    }

    let count = usize::from(loads_grok) + usize::from(loads_claude) + usize::from(loads_cursor);
    let host_cfg = env.host_config_path();

    if count == 0 {
        warnings.push(format!(
            "standalone grok ({}) will load 0x onefold instructions (no native AGENTS.md and no active Claude/Cursor compatibility source); add \"grok\" to onefold.toml or enable `[compat.cursor] rules = true` / `[compat.claude] agents = true` in {}",
            grok_home.display(),
            grok_config_path.display()
        ));
        return;
    }

    if count == 1 && !loads_grok {
        let (source_rt, source_path) = if loads_cursor {
            (RuntimeKind::Cursor, &cursor_path)
        } else {
            (RuntimeKind::Claude, &claude_path)
        };
        let mut missed_for_grok = Vec::new();
        let mut leaked_into_grok = Vec::new();
        for m in &bundle.modules {
            let wants_grok = m.applies_to(RuntimeKind::Grok);
            let source_has = m.applies_to(source_rt);
            if wants_grok && !source_has {
                missed_for_grok.push(m.id.as_str());
            } else if !wants_grok && source_has {
                leaked_into_grok.push(m.id.as_str());
            }
        }
        if !missed_for_grok.is_empty() || !leaked_into_grok.is_empty() {
            let mut details = Vec::new();
            if !missed_for_grok.is_empty() {
                details.push(format!(
                    "grok-scoped module(s) omitted: {}",
                    missed_for_grok.join(", ")
                ));
            }
            if !leaked_into_grok.is_empty() {
                details.push(format!(
                    "{}-scoped module(s) inherited by grok: {}",
                    source_rt.as_str(),
                    leaked_into_grok.join(", ")
                ));
            }
            warnings.push(format!(
                "standalone grok inherits onefold via {} ({}): {}; enable native \"grok\" in onefold.toml (and disable compat in {}) if you need distinct grok module scoping",
                source_path.display(),
                source_rt.as_str(),
                details.join("; "),
                grok_config_path.display()
            ));
        }
        return;
    }

    if count < 2 {
        return;
    }

    let msg = match (loads_grok, loads_claude, loads_cursor) {
        (true, true, true) => format!(
            "standalone grok will load onefold 3x ({} via grok, {} via compat.claude.agents, {} via compat.cursor.rules); set `[compat.claude] agents = false` and `[compat.cursor] rules = false` in {} (or set `skip_runtimes = [\"grok\"]` in {} and disable one compat source in {})",
            grok_path.display(),
            claude_path.display(),
            cursor_path.display(),
            grok_config_path.display(),
            host_cfg.display(),
            grok_config_path.display(),
        ),
        (true, true, false) => format!(
            "standalone grok will load onefold 2x ({} via grok, {} via compat.claude.agents); either add `skip_runtimes = [\"grok\"]` in {} (or remove \"grok\" from onefold.toml), or set `[compat.claude] agents = false` in {}",
            grok_path.display(),
            claude_path.display(),
            host_cfg.display(),
            grok_config_path.display(),
        ),
        (true, false, true) => format!(
            "standalone grok will load onefold 2x ({} via grok, {} via compat.cursor.rules); either add `skip_runtimes = [\"grok\"]` in {} (or remove \"grok\" from onefold.toml), or set `[compat.cursor] rules = false` in {}",
            grok_path.display(),
            cursor_path.display(),
            host_cfg.display(),
            grok_config_path.display(),
        ),
        (false, true, true) => format!(
            "standalone grok ({}) will load onefold 2x ({} via compat.claude.agents, {} via compat.cursor.rules); disable one in {} (e.g. `[compat.cursor] rules = false` or `[compat.claude] agents = false`)",
            grok_home.display(),
            claude_path.display(),
            cursor_path.display(),
            grok_config_path.display(),
        ),
        _ => return,
    };
    warnings.push(msg);
}

fn check_opencode_compat_and_instructions(
    env: &OnefoldEnv,
    target_plan: &TargetPlan,
    warnings: &mut Vec<String>,
) {
    let opencode_home = std::env::var_os("OPENCODE_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(|v| {
            let expanded = expand_tilde(Path::new(&v), &env.home_dir);
            absolutize_path(&expanded).unwrap_or(expanded)
        })
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME")
                .filter(|v| !v.is_empty())
                .map(|v| {
                    let expanded = expand_tilde(Path::new(&v), &env.home_dir);
                    absolutize_path(&expanded)
                        .unwrap_or(expanded)
                        .join("opencode")
                })
        })
        .unwrap_or_else(|| RuntimeKind::Opencode.default_config_home(&env.home_dir));

    let opencode_active = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Opencode);

    // 1. Check `opencode.json` `instructions` array for local paths aliasing a onefold-managed file.
    let opencode_json = opencode_home.join("opencode.json");
    if opencode_json.is_file()
        && let Ok(bytes) = read_bounded_bytes(&opencode_json, MAX_CONFIG_FILE_BYTES)
        && let Ok(text) = String::from_utf8(bytes)
        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&text)
        && let Some(arr) = val
            .get("instructions")
            .and_then(serde_json::Value::as_array)
    {
        let managed_canon: Vec<(RuntimeKind, PathBuf)> = target_plan
            .targets
            .iter()
            .map(|t| {
                (
                    t.runtime,
                    t.instruction_path
                        .canonicalize()
                        .unwrap_or_else(|_| t.instruction_path.clone()),
                )
            })
            .collect();
        for item in arr {
            let Some(raw) = item.as_str().map(str::trim) else {
                continue;
            };
            if raw.is_empty()
                || raw.starts_with("http://")
                || raw.starts_with("https://")
                || raw.contains('*')
                || raw.contains('?')
                || raw.contains('[')
            {
                continue;
            }
            let expanded = expand_tilde(Path::new(raw), &env.home_dir);
            let abs = if expanded.is_absolute() {
                expanded
            } else {
                opencode_home.join(expanded)
            };
            let canon = abs.canonicalize().unwrap_or(abs);
            if let Some((rt, _)) = managed_canon.iter().find(|(_, p)| *p == canon) {
                warnings.push(format!(
                    "{} lists `{raw}` in `instructions`, which points to onefold's {} file and may load onefold 2x in OpenCode",
                    opencode_json.display(),
                    rt.as_str()
                ));
            }
        }
    }

    // 2. If OpenCode is installed on disk but skipped/unmanaged while Claude's block exists,
    //    note OpenCode's automatic fallback to `~/.claude/CLAUDE.md`.
    let opencode_agents = RuntimeKind::Opencode.instruction_path_for_home(&opencode_home);
    let claude_disabled = parse_env_bool("OPENCODE_DISABLE_CLAUDE_CODE").unwrap_or(false)
        || parse_env_bool("OPENCODE_DISABLE_CLAUDE_CODE_PROMPT").unwrap_or(false);
    if !opencode_active && opencode_home.is_dir() && !opencode_agents.exists() && !claude_disabled {
        let claude_path = RuntimeKind::Claude.default_instruction_path(&env.home_dir);
        let claude_active = target_plan
            .targets
            .iter()
            .any(|t| t.runtime == RuntimeKind::Claude);
        if claude_active || file_has_onefold_block(&claude_path, &env.home_dir) {
            warnings.push(format!(
                "opencode ({}) has no AGENTS.md and is skipped by onefold; OpenCode will fall back to {} (Claude's render)",
                opencode_home.display(),
                claude_path.display()
            ));
        }
    }
}

fn check_antigravity_siblings_and_includes(
    env: &OnefoldEnv,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
    warnings: &mut Vec<String>,
) {
    let ag_active = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Antigravity);
    if !ag_active {
        return;
    }

    let primary = RuntimeKind::Antigravity.default_instruction_path(&env.home_dir);
    let primary_canon = primary.canonicalize().unwrap_or_else(|_| primary.clone());
    let siblings = [
        env.home_dir.join(".gemini").join("GEMINI.md"),
        env.home_dir.join(".gemini").join("AGENTS.md"),
        env.home_dir
            .join(".gemini")
            .join("config")
            .join("GEMINI.md"),
    ];
    for sib in &siblings {
        if !sib.exists() {
            continue;
        }
        let sib_canon = sib.canonicalize().unwrap_or_else(|_| sib.clone());
        if sib_canon == primary_canon {
            continue;
        }
        if file_has_onefold_block(sib, &env.home_dir) {
            warnings.push(format!(
                "Antigravity sibling file {} also contains a onefold block alongside {}; Antigravity loads both (2x)",
                sib.display(),
                primary.display()
            ));
        }
    }

    if let Some(blk) = bundle.blocks_by_runtime.get(&RuntimeKind::Antigravity)
        && has_antigravity_include_syntax(&blk.content)
    {
        warnings.push(
            "compiled Antigravity block contains `@[...](...)` include syntax; Antigravity enforces its 24,000-byte cap after expanding includes"
                .into(),
        );
    }
}

fn has_antigravity_include_syntax(text: &str) -> bool {
    let mut rest = text;
    while let Some(idx) = rest.find("@[") {
        let after = &rest[idx + 2..];
        if let Some(close) = after.find("](")
            && !after[..close].contains('\n')
            && after[close + 2..].contains(')')
        {
            return true;
        }
        rest = after;
    }
    false
}

fn check_claude_rules_duplicates(
    env: &OnefoldEnv,
    target_plan: &TargetPlan,
    warnings: &mut Vec<String>,
) {
    let claude_active = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Claude);
    if !claude_active {
        return;
    }
    let rules_dir = RuntimeKind::Claude
        .default_config_home(&env.home_dir)
        .join("rules");
    let Ok(rd) = std::fs::read_dir(&rules_dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries.into_iter().take(64) {
        if path.extension().and_then(|e| e.to_str()) == Some("md")
            && file_has_onefold_block(&path, &env.home_dir)
        {
            warnings.push(format!(
                "Claude rules file {} also contains a onefold block; Claude Code loads ~/.claude/rules/*.md alongside ~/.claude/CLAUDE.md (2x)",
                path.display()
            ));
        }
    }
}

fn read_grok_compat_cells(config_path: &Path, home_dir: &Path) -> GrokCompatCells {
    let mut cells = GrokCompatCells {
        claude_agents: true,
        cursor_rules: true,
        config_parse_error: false,
    };

    let raw_bytes =
        match read_regular_optional_bounded(config_path, home_dir, MAX_CONFIG_FILE_BYTES) {
            Ok(opt) => opt,
            Err(_) => {
                // `GROK_HOME` may point outside `home_dir`; fall back to direct bounded read if regular file.
                if config_path.is_file() {
                    read_bounded_bytes(config_path, MAX_CONFIG_FILE_BYTES).ok()
                } else {
                    None
                }
            }
        };

    if let Some(bytes) = raw_bytes {
        match String::from_utf8(bytes)
            .ok()
            .and_then(|text| toml::from_str::<toml::Value>(&text).ok())
        {
            Some(val) => {
                if let Some(compat) = val.get("compat").and_then(toml::Value::as_table) {
                    if let Some(v) = compat
                        .get("claude")
                        .and_then(toml::Value::as_table)
                        .and_then(|t| t.get("agents"))
                        .and_then(toml::Value::as_bool)
                    {
                        cells.claude_agents = v;
                    }
                    if let Some(v) = compat
                        .get("cursor")
                        .and_then(toml::Value::as_table)
                        .and_then(|t| t.get("rules"))
                        .and_then(toml::Value::as_bool)
                    {
                        cells.cursor_rules = v;
                    }
                }
            }
            None => {
                cells.config_parse_error = true;
            }
        }
    }

    if let Some(v) = parse_env_bool("GROK_CLAUDE_AGENTS_ENABLED") {
        cells.claude_agents = v;
    }
    if let Some(v) = parse_env_bool("GROK_CURSOR_RULES_ENABLED") {
        cells.cursor_rules = v;
    }

    cells
}

fn parse_env_bool(var: &str) -> Option<bool> {
    let raw = std::env::var(var).ok()?;
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn file_has_onefold_block(path: &Path, home_dir: &Path) -> bool {
    let Ok(Some(bytes)) = read_regular_optional(path, home_dir) else {
        return false;
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return false;
    };
    extract_block(&text, path).ok().flatten().is_some()
}

fn file_has_onefold_block_unbounded_root(path: &Path, home_dir: &Path, alt_root: &Path) -> bool {
    if file_has_onefold_block(path, home_dir) {
        return true;
    }
    let Ok(Some(bytes)) = read_regular_optional(path, alt_root) else {
        return false;
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return false;
    };
    extract_block(&text, path).ok().flatten().is_some()
}

fn check_asset(
    env: &OnefoldEnv,
    receipts: &ReceiptStore,
    key: String,
    install_path: &Path,
    expected_sha: &str,
    is_binary: bool,
) -> AssetDoctorRow {
    let mut findings = Vec::new();
    let rec = receipts.assets.get(&key);
    let health = match read_regular_optional(install_path, &env.data_dir) {
        Err(err) => {
            findings.push(err.to_string());
            TargetHealth::Conflict
        }
        Ok(None) => {
            if let Some(r) = rec
                && r.install_path != install_path
            {
                findings.push(format!(
                    "module asset moved from {} to {}; run `onefold install --apply`",
                    r.install_path.display(),
                    install_path.display()
                ));
            } else {
                findings.push("installed asset missing; run `onefold install --apply`".into());
            }
            TargetHealth::Missing
        }
        Ok(Some(bytes)) => match rec {
            None => {
                findings.push("installed asset has no receipt".into());
                TargetHealth::Conflict
            }
            Some(r) if r.install_path != install_path => {
                findings.push(format!(
                    "existing file at moved module path {} has no receipt (previous receipt points to {})",
                    install_path.display(),
                    r.install_path.display()
                ));
                TargetHealth::Conflict
            }
            Some(r) => {
                let on_disk_for_receipt = hash_asset_bytes(&bytes, r.is_binary);
                let on_disk_for_desired = hash_asset_bytes(&bytes, is_binary);
                if on_disk_for_receipt != r.sha256 {
                    findings.push("installed asset was edited externally".into());
                    TargetHealth::Tampered
                } else if on_disk_for_desired != expected_sha || r.is_binary != is_binary {
                    findings.push(
                        "source asset changed since last install; run `onefold install --apply`"
                            .into(),
                    );
                    TargetHealth::Outdated
                } else {
                    TargetHealth::Ok
                }
            }
        },
    };
    AssetDoctorRow {
        key,
        path: install_path.to_path_buf(),
        health,
        is_binary,
        findings,
    }
}

fn find_binary_on_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        if let Some(found) = candidate_executable(&dir, binary) {
            return Some(found);
        }
    }
    None
}

fn candidate_executable(dir: &Path, binary: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        for ext in ["", ".exe", ".cmd", ".bat"] {
            let candidate = dir.join(format!("{binary}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let candidate = dir.join(binary);
        if let Ok(meta) = std::fs::metadata(&candidate)
            && meta.is_file()
            && (meta.permissions().mode() & 0o111 != 0)
        {
            return Some(candidate);
        }
        None
    }
}
