use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{
    ANTIGRAVITY_RULE_BYTE_LIMIT, LoadedConfig, OPENCODE_RULE_BYTE_LIMIT, RuntimeKind,
};
use crate::doctor::collect_runtime_warnings;
use crate::env::OnefoldEnv;
use crate::error::{OnefoldError, Result};
use crate::fs_safe::{
    assert_safe_target, atomic_write, read_regular_optional, read_unix_mode,
    save_first_touch_backup, save_override_backup, with_writer_lock,
};
use crate::markers::{
    RemoveOutcome, SpliceAction, extract_block, has_always_apply_frontmatter,
    remove_block_with_preamble, splice_block_with_preamble,
};
use crate::receipts::{AssetReceipt, BridgeLinkReceipt, ReceiptStore, TargetReceipt};
use crate::render::{LayerDigest, RenderedBundle, normalize_newlines, sha256_hex};
use crate::t3::{
    AntigravityBridgeState, BridgeAction, BridgeActionOutcome, discover_t3,
    link_antigravity_bridges, link_antigravity_bridges_incremental,
};
use crate::targets::{SkippedRuntime, TargetPlan};

const MAX_DIFF_LINES: usize = 400;

#[derive(Debug, Clone, Serialize)]
pub struct OverrideBackup {
    pub path: PathBuf,
    pub backup_path: PathBuf,
}

#[derive(Debug, Clone)]
pub enum TargetRetirementAction {
    DeleteFile,
    RetainEmptyFile {
        reason: String,
    },
    Rewrite {
        new_content: String,
        preserved_user_lines: usize,
    },
    DropReceiptOnly {
        reason: String,
    },
}

#[derive(Debug, Clone)]
pub struct PlannedTargetRetirement {
    pub key: String,
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub original_bytes: Option<Vec<u8>>,
    pub existing_mode: Option<u32>,
    pub needs_override_backup: bool,
    pub action: TargetRetirementAction,
}

#[derive(Debug, Clone)]
pub struct PlannedTargetWrite {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub action: SpliceAction,
    pub original_bytes: Option<Vec<u8>>,
    pub existing_mode: Option<u32>,
    pub new_content: String,
    pub block_sha256: String,
    pub managed_bytes: usize,
    pub preserved_user_lines: usize,
    pub total_bytes: usize,
    pub needs_first_touch_backup: bool,
    pub needs_override_backup: bool,
}

#[derive(Debug, Clone)]
pub struct PlannedAssetWrite {
    pub key: String,
    pub install_path: PathBuf,
    pub bytes: Vec<u8>,
    pub sha256: String,
    pub is_binary: bool,
    pub original_bytes: Option<Vec<u8>>,
    pub changed: bool,
    pub needs_override_backup: bool,
}

#[derive(Debug, Clone)]
pub struct PlannedAssetRemoval {
    pub key: String,
    pub install_path: PathBuf,
    /// `None` means the file is already absent on disk and only the orphaned receipt will be dropped.
    pub expected_bytes: Option<Vec<u8>>,
    pub remove_receipt: bool,
    pub needs_override_backup: bool,
}

#[derive(Debug, Clone)]
pub struct PlannedBridgeRemoval {
    pub key: String,
    pub link_path: PathBuf,
    pub expected_target: PathBuf,
    pub state_dir: PathBuf,
    pub remove_symlink: bool,
}

#[derive(Debug, Clone)]
pub struct InstallPlan {
    pub config_dir: PathBuf,
    pub layer_labels: Vec<String>,
    pub layers: Vec<LayerDigest>,
    pub host_config_path: Option<PathBuf>,
    pub targets: Vec<PlannedTargetWrite>,
    pub skipped_runtimes: Vec<SkippedRuntime>,
    pub target_retirements: Vec<PlannedTargetRetirement>,
    pub assets: Vec<PlannedAssetWrite>,
    pub asset_removals: Vec<PlannedAssetRemoval>,
    pub bridge_actions: Vec<BridgeAction>,
    pub bridge_removals: Vec<PlannedBridgeRemoval>,
    pub receipts_refresh_needed: bool,
    pub unlinked_antigravity_homes: usize,
    pub warnings: Vec<String>,
    pub override_backups: Vec<OverrideBackup>,
    pub base_input_sha256: String,
    pub block_sha256: String,
    pub input_sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UninstallItem {
    pub path: PathBuf,
    pub description: String,
    pub preserved_user_lines: usize,
}

#[derive(Debug, Clone)]
pub struct UninstallOutcome {
    pub items: Vec<UninstallItem>,
    pub override_backups: Vec<OverrideBackup>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UninstallReport {
    pub report_schema: u32,
    pub command: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    pub applied: bool,
    pub has_changes: bool,
    pub items: Vec<UninstallItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub override_backups: Vec<OverrideBackup>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallTargetView {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub action: SpliceAction,
    pub total_bytes: usize,
    pub managed_bytes: usize,
    pub unmanaged_bytes: usize,
    pub preserved_user_lines: usize,
    pub needs_first_touch_backup: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_override_backup: bool,
    pub block_sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallRetirementView {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub action: String,
    pub preserved_user_lines: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_override_backup: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallAssetView {
    pub key: String,
    pub path: PathBuf,
    pub action: String,
    pub is_binary: bool,
    pub bytes: usize,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_override_backup: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallAssetRemovalView {
    pub key: String,
    pub path: PathBuf,
    pub action: String,
    pub remove_receipt: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub needs_override_backup: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallReport {
    pub report_schema: u32,
    pub command: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    pub applied: bool,
    pub has_changes: bool,
    pub config_dir: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_config_path: Option<PathBuf>,
    pub base_input_sha256: String,
    pub input_sha256: String,
    pub block_sha256: String,
    pub layers: Vec<LayerDigest>,
    pub targets: Vec<InstallTargetView>,
    pub skipped_runtimes: Vec<SkippedRuntime>,
    pub target_retirements: Vec<InstallRetirementView>,
    pub assets: Vec<InstallAssetView>,
    pub asset_removals: Vec<InstallAssetRemovalView>,
    pub bridge_actions: Vec<BridgeAction>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub receipts_refresh_needed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub override_backups: Vec<OverrideBackup>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallDiffTarget {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub status: String,
    pub has_diff: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallDiffAsset {
    pub key: String,
    pub path: PathBuf,
    pub status: String,
    pub has_diff: bool,
    pub is_binary: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallDiffRetiredTarget {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub status: String,
    pub has_diff: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallDiffReport {
    pub report_schema: u32,
    pub command: String,
    pub mode: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    pub has_changes: bool,
    pub has_conflicts: bool,
    pub config_dir: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_config_path: Option<PathBuf>,
    pub base_input_sha256: String,
    pub input_sha256: String,
    pub targets: Vec<InstallDiffTarget>,
    pub skipped_runtimes: Vec<SkippedRuntime>,
    #[serde(default)]
    pub assets: Vec<InstallDiffAsset>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub retired_targets: Vec<InstallDiffRetiredTarget>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bridge_actions: Vec<BridgeAction>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub receipts_refresh_needed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl InstallDiffReport {
    pub fn format_human(&self) -> String {
        let mut out = String::new();
        out.push_str("onefold install --diff (read-only diff)\n");
        if self.targets.is_empty() {
            out.push_str("  (no active runtime targets on this host)\n");
        } else {
            for t in &self.targets {
                out.push_str(&format!(
                    "\n[{}] {} ({})\n",
                    t.runtime.as_str(),
                    t.path.display(),
                    t.status
                ));
                if let Some(ref note) = t.note {
                    out.push_str(&format!("  ! {note}\n"));
                }
                if let Some(ref diff) = t.diff {
                    out.push_str(diff);
                    if !diff.ends_with('\n') {
                        out.push('\n');
                    }
                }
            }
        }
        if !self.retired_targets.is_empty() {
            out.push_str("\nretired runtime targets:\n");
            for r in &self.retired_targets {
                out.push_str(&format!(
                    "  [retire:{}] {} ({})\n",
                    r.runtime.as_str(),
                    r.path.display(),
                    r.status
                ));
                if let Some(ref note) = r.note {
                    out.push_str(&format!("    ! {note}\n"));
                }
            }
        }
        let interesting_assets: Vec<&InstallDiffAsset> = self
            .assets
            .iter()
            .filter(|a| a.status != "unchanged")
            .collect();
        if !interesting_assets.is_empty() {
            out.push_str("\non-demand modules & references:\n");
            for a in interesting_assets {
                let bin_tag = if a.is_binary { " [binary]" } else { "" };
                out.push_str(&format!(
                    "\n[asset:{}] {} ({}){}\n",
                    a.key,
                    a.path.display(),
                    a.status,
                    bin_tag
                ));
                if let Some(ref note) = a.note {
                    out.push_str(&format!("  ! {note}\n"));
                }
                if let Some(ref diff) = a.diff {
                    out.push_str(diff);
                    if !diff.ends_with('\n') {
                        out.push('\n');
                    }
                }
            }
        }
        if !self.bridge_actions.is_empty() {
            out.push_str("\nT3 Antigravity bridge links:\n");
            for b in &self.bridge_actions {
                out.push_str(&format!(
                    "  - [{}] {} -> {}\n",
                    b.outcome.label(),
                    b.link_path.display(),
                    b.target_path.display()
                ));
            }
        }
        if self.receipts_refresh_needed {
            out.push_str("\nreceipts: refresh installation metadata (input hash changed)\n");
        }
        if !self.warnings.is_empty() {
            out.push_str("\nwarnings:\n");
            for w in &self.warnings {
                out.push_str(&format!("  ! {w}\n"));
            }
        }
        out
    }
}

impl InstallPlan {
    pub fn has_changes(&self) -> bool {
        self.targets
            .iter()
            .any(|t| t.action != SpliceAction::Unchanged)
            || !self.target_retirements.is_empty()
            || self.assets.iter().any(|a| a.changed)
            || !self.asset_removals.is_empty()
            || !self.bridge_removals.is_empty()
            || self.receipts_refresh_needed
            || self.bridge_actions.iter().any(|b| {
                matches!(
                    b.outcome,
                    BridgeActionOutcome::WouldLink
                        | BridgeActionOutcome::Linked
                        | BridgeActionOutcome::WouldRemove
                        | BridgeActionOutcome::Removed
                )
            })
    }

    pub fn has_bridge_failures(&self) -> bool {
        self.bridge_actions.iter().any(|b| {
            matches!(
                b.outcome,
                BridgeActionOutcome::SkippedConflict(_) | BridgeActionOutcome::FailedPrivilege(_)
            )
        })
    }

    pub fn to_report(&self, applied: bool) -> InstallReport {
        InstallReport {
            report_schema: 1,
            command: "install".to_string(),
            onefold_version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            ok: !self.has_bridge_failures(),
            applied,
            has_changes: self.has_changes(),
            config_dir: self.config_dir.clone(),
            host_config_path: self.host_config_path.clone(),
            base_input_sha256: self.base_input_sha256.clone(),
            input_sha256: self.input_sha256.clone(),
            block_sha256: self.block_sha256.clone(),
            layers: self.layers.clone(),
            targets: self
                .targets
                .iter()
                .map(|t| InstallTargetView {
                    runtime: t.runtime,
                    path: t.path.clone(),
                    action: t.action,
                    total_bytes: t.total_bytes,
                    managed_bytes: t.managed_bytes,
                    unmanaged_bytes: t.total_bytes.saturating_sub(t.managed_bytes),
                    preserved_user_lines: t.preserved_user_lines,
                    needs_first_touch_backup: t.needs_first_touch_backup,
                    needs_override_backup: t.needs_override_backup,
                    block_sha256: t.block_sha256.clone(),
                })
                .collect(),
            skipped_runtimes: self.skipped_runtimes.clone(),
            target_retirements: self
                .target_retirements
                .iter()
                .map(|r| match &r.action {
                    TargetRetirementAction::DeleteFile => InstallRetirementView {
                        runtime: r.runtime,
                        path: r.path.clone(),
                        action: "delete_file".into(),
                        preserved_user_lines: 0,
                        needs_override_backup: r.needs_override_backup,
                        reason: None,
                    },
                    TargetRetirementAction::RetainEmptyFile { reason } => InstallRetirementView {
                        runtime: r.runtime,
                        path: r.path.clone(),
                        action: "retain_empty_file".into(),
                        preserved_user_lines: 0,
                        needs_override_backup: r.needs_override_backup,
                        reason: Some(reason.clone()),
                    },
                    TargetRetirementAction::Rewrite {
                        preserved_user_lines,
                        ..
                    } => InstallRetirementView {
                        runtime: r.runtime,
                        path: r.path.clone(),
                        action: "strip_block".into(),
                        preserved_user_lines: *preserved_user_lines,
                        needs_override_backup: r.needs_override_backup,
                        reason: None,
                    },
                    TargetRetirementAction::DropReceiptOnly { reason } => InstallRetirementView {
                        runtime: r.runtime,
                        path: r.path.clone(),
                        action: "drop_receipt_only".into(),
                        preserved_user_lines: 0,
                        needs_override_backup: false,
                        reason: Some(reason.clone()),
                    },
                })
                .collect(),
            assets: self
                .assets
                .iter()
                .map(|a| {
                    let action = if a.changed {
                        if a.original_bytes.is_some() {
                            "update"
                        } else {
                            "create"
                        }
                    } else {
                        "unchanged"
                    };
                    InstallAssetView {
                        key: a.key.clone(),
                        path: a.install_path.clone(),
                        action: action.into(),
                        is_binary: a.is_binary,
                        bytes: a.bytes.len(),
                        sha256: a.sha256.clone(),
                        needs_override_backup: a.needs_override_backup,
                    }
                })
                .collect(),
            asset_removals: self
                .asset_removals
                .iter()
                .map(|r| InstallAssetRemovalView {
                    key: r.key.clone(),
                    path: r.install_path.clone(),
                    action: if r.expected_bytes.is_some() {
                        "remove_file".into()
                    } else {
                        "drop_receipt_only".into()
                    },
                    remove_receipt: r.remove_receipt,
                    needs_override_backup: r.needs_override_backup,
                })
                .collect(),
            bridge_actions: self.bridge_actions.clone(),
            receipts_refresh_needed: self.receipts_refresh_needed,
            override_backups: self.override_backups.clone(),
            warnings: self.warnings.clone(),
        }
    }

    pub fn format_preview(&self, apply: bool) -> String {
        let mut out = String::new();
        out.push_str(if apply {
            "onefold install (applied)\n"
        } else {
            "onefold install (preview — pass --apply to write)\n"
        });
        out.push_str(&format!(
            "  contributing layers: {}\n",
            self.layer_labels.join(" -> ")
        ));
        if let Some(ref host_path) = self.host_config_path {
            out.push_str(&format!("  host override: {}\n", host_path.display()));
        }
        if self.layer_labels.len() > 1 {
            out.push_str(
                "  note: all contributing layers (including overlays) merge into every target instruction file below.\n",
            );
        }

        out.push_str("\n  runtime instruction files:\n");
        if self.targets.is_empty() && self.target_retirements.is_empty() {
            out.push_str("    (none active on this host)\n");
        }
        for t in &self.targets {
            let verb = match t.action {
                SpliceAction::Create => "create",
                SpliceAction::Append => "append",
                SpliceAction::Update => "update",
                SpliceAction::Unchanged => "unchanged",
            };
            let cap_note = if t.runtime == RuntimeKind::Antigravity {
                format!(
                    " ({} / {} B Antigravity limit)",
                    t.total_bytes, ANTIGRAVITY_RULE_BYTE_LIMIT
                )
            } else {
                format!(" ({} B)", t.total_bytes)
            };
            let preserve_note = if t.preserved_user_lines > 0 {
                format!(
                    ", preserved {} existing user lines (0 modified/deleted)",
                    t.preserved_user_lines
                )
            } else {
                String::new()
            };
            let backup_note = if t.needs_override_backup {
                " [override backup before replacing edits]"
            } else if t.needs_first_touch_backup {
                " [backup before first edit]"
            } else {
                ""
            };
            out.push_str(&format!(
                "    - [{}] {}: {}{}{}{}\n",
                verb,
                t.runtime,
                t.path.display(),
                cap_note,
                preserve_note,
                backup_note
            ));
        }
        for rem in &self.target_retirements {
            let desc = match &rem.action {
                TargetRetirementAction::DeleteFile => {
                    "remove file (contained only onefold block)".to_string()
                }
                TargetRetirementAction::RetainEmptyFile { reason } => {
                    format!("clear onefold block and keep empty file ({reason})")
                }
                TargetRetirementAction::Rewrite {
                    preserved_user_lines,
                    ..
                } => format!("strip onefold block, preserving {preserved_user_lines} user lines"),
                TargetRetirementAction::DropReceiptOnly { reason } => {
                    format!("drop stale receipt ({reason})")
                }
            };
            let backup_note = if rem.needs_override_backup {
                " [override backup]"
            } else {
                ""
            };
            out.push_str(&format!(
                "    - [retire] {}: {} ({desc}){backup_note}\n",
                rem.runtime,
                rem.path.display()
            ));
        }
        if !self.skipped_runtimes.is_empty() {
            out.push_str("\n  skipped runtimes (not present or excluded on this host):\n");
            for s in &self.skipped_runtimes {
                out.push_str(&format!("    - [skipped] {}: {}\n", s.runtime, s.reason));
            }
        }

        out.push_str("\n  on-demand modules & references:\n");
        if self.assets.is_empty() && self.asset_removals.is_empty() {
            out.push_str("    (none)\n");
        } else {
            for a in &self.assets {
                let verb = if a.changed {
                    if a.original_bytes.is_some() {
                        "update"
                    } else {
                        "create"
                    }
                } else {
                    "unchanged"
                };
                let bin_tag = if a.is_binary { " [binary]" } else { "" };
                let backup_note = if a.needs_override_backup {
                    " [override backup]"
                } else {
                    ""
                };
                out.push_str(&format!(
                    "    - [{}] {} -> {}{}{}\n",
                    verb,
                    a.key,
                    a.install_path.display(),
                    bin_tag,
                    backup_note
                ));
            }
            for rem in &self.asset_removals {
                let verb = if rem.expected_bytes.is_some() {
                    "remove retired"
                } else {
                    "drop retired receipt"
                };
                let backup_note = if rem.needs_override_backup {
                    " [override backup]"
                } else {
                    ""
                };
                out.push_str(&format!(
                    "    - [{verb}] {} ({}){backup_note}\n",
                    rem.key,
                    rem.install_path.display()
                ));
            }
        }

        if self.receipts_refresh_needed {
            out.push_str("\n  receipts:\n    - [refresh] update installation metadata (input hash changed)\n");
        }

        if !self.bridge_actions.is_empty() {
            out.push_str("\n  T3 Antigravity bridge links:\n");
            for b in &self.bridge_actions {
                out.push_str(&format!(
                    "    - [{}] {} -> {}\n",
                    b.outcome.label(),
                    b.link_path.display(),
                    b.target_path.display()
                ));
            }
        } else if self.unlinked_antigravity_homes > 0 {
            out.push_str(&format!(
                "\n  T3 Antigravity note:\n    - {} unlinked T3 Antigravity home(s) found — run `onefold t3 link-antigravity --apply` (or set `link_antigravity = true` in onefold.toml)\n",
                self.unlinked_antigravity_homes
            ));
        }

        if !self.override_backups.is_empty() {
            out.push_str("\n  override backups saved:\n");
            for b in &self.override_backups {
                out.push_str(&format!(
                    "    - {} -> {}\n",
                    b.path.display(),
                    b.backup_path.display()
                ));
            }
        }

        if !self.warnings.is_empty() {
            out.push_str("\n  warnings:\n");
            for w in &self.warnings {
                out.push_str(&format!("    ! {w}\n"));
            }
        }

        out
    }
}

pub fn plan_install(
    env: &OnefoldEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
    adopt: bool,
    unattended: bool,
) -> Result<InstallPlan> {
    if unattended && adopt {
        return Err(OnefoldError::Config(
            "--unattended cannot be combined with --adopt".into(),
        ));
    }

    let receipts = ReceiptStore::load(&env.receipts_path())?;
    let mut planned_targets = Vec::new();
    let mut active_target_keys = BTreeSet::new();
    let mut receipts_refresh_needed = false;

    for target in &target_plan.targets {
        let rt_block = bundle.block_for(target.runtime);
        let original_bytes = read_regular_optional(&target.instruction_path, &env.home_dir)?;
        let existing_mode = if original_bytes.is_some() {
            read_unix_mode(&target.instruction_path)?
        } else {
            None
        };
        let existing_text = match &original_bytes {
            Some(bytes) => Some(String::from_utf8(bytes.clone()).map_err(|_| {
                OnefoldError::Config(format!(
                    "instruction file is not valid UTF-8: {}",
                    target.instruction_path.display()
                ))
            })?),
            None => None,
        };

        let outcome = splice_block_with_preamble(
            existing_text.as_deref(),
            &rt_block.content,
            target.runtime.default_preamble(),
            &target.instruction_path,
        )?;

        if target.runtime == RuntimeKind::Cursor
            && !has_always_apply_frontmatter(&outcome.new_content)
        {
            return Err(OnefoldError::install_conflict(
                &target.instruction_path,
                "existing Cursor rule file is missing `alwaysApply: true` YAML frontmatter; add it at the top of the file or remove the file before installing",
            ));
        }

        let key = ReceiptStore::target_key(&target.instruction_path);
        active_target_keys.insert(key.clone());
        let existing_receipt = receipts.targets.get(&key);

        let mut adopted_conflict = false;
        if let Some(ref on_disk_block_sha) = outcome.existing_block_sha256 {
            match existing_receipt {
                Some(rec) if &rec.block_sha256 != on_disk_block_sha => {
                    if !adopt {
                        return Err(OnefoldError::install_conflict(
                            &target.instruction_path,
                            "managed onefold block was edited externally (hash differs from receipt); inspect the diff or pass --adopt to overwrite",
                        ));
                    }
                    adopted_conflict = true;
                }
                None => {
                    if !adopt {
                        return Err(OnefoldError::install_conflict(
                            &target.instruction_path,
                            "found an existing onefold block with no ownership receipt; pass --adopt to take ownership",
                        ));
                    }
                    adopted_conflict = true;
                }
                _ => {}
            }
        }

        if let Some(rec) = existing_receipt {
            if rec.input_sha256 != bundle.input_sha256 {
                receipts_refresh_needed = true;
            }
        } else if outcome.action == SpliceAction::Unchanged {
            receipts_refresh_needed = true;
        }

        let total_bytes = outcome.new_content.len();
        if target.runtime == RuntimeKind::Antigravity && total_bytes > ANTIGRAVITY_RULE_BYTE_LIMIT {
            return Err(OnefoldError::AntigravityCapExceeded {
                path: target.instruction_path.clone(),
                bytes: total_bytes,
                limit: ANTIGRAVITY_RULE_BYTE_LIMIT,
            });
        }
        if target.runtime == RuntimeKind::Opencode && total_bytes > OPENCODE_RULE_BYTE_LIMIT {
            return Err(OnefoldError::OpencodeCapExceeded {
                path: target.instruction_path.clone(),
                bytes: total_bytes,
                limit: OPENCODE_RULE_BYTE_LIMIT,
            });
        }

        let needs_first_touch_backup = original_bytes.is_some()
            && existing_receipt.is_none()
            && !adopted_conflict
            && outcome.action != SpliceAction::Unchanged;
        let needs_override_backup = adopted_conflict
            && original_bytes.is_some()
            && outcome.action != SpliceAction::Unchanged;

        let managed_bytes =
            if target.runtime.default_preamble().is_some() && outcome.preserved_user_lines == 0 {
                total_bytes
            } else {
                rt_block.content.len() + 1
            };

        planned_targets.push(PlannedTargetWrite {
            runtime: target.runtime,
            path: target.instruction_path.clone(),
            action: outcome.action,
            original_bytes,
            existing_mode,
            new_content: outcome.new_content,
            block_sha256: rt_block.sha256.clone(),
            managed_bytes,
            preserved_user_lines: outcome.preserved_user_lines,
            total_bytes,
            needs_first_touch_backup,
            needs_override_backup,
        });
    }

    if !receipts.input_sha256.is_empty() && receipts.input_sha256 != bundle.input_sha256 {
        receipts_refresh_needed = true;
    }

    let ag_active = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Antigravity);

    // If Antigravity is being retired, preflight owned bridge symlink cleanup BEFORE checking
    // whether any unowned bridge requires retaining an empty shared AGENTS.md file.
    let mut bridge_removals = Vec::new();
    let mut bridges_being_removed: BTreeSet<PathBuf> = BTreeSet::new();
    let mut retired_bridge_actions = Vec::new();
    if !ag_active && !receipts.bridge_links.is_empty() {
        for (key, rec) in &receipts.bridge_links {
            let link_path = PathBuf::from(key);
            let can_remove = validate_owned_bridge_symlink(&link_path, &rec.target, &rec.state_dir);
            if can_remove {
                bridges_being_removed.insert(link_path.clone());
                retired_bridge_actions.push(BridgeAction {
                    profile_id: bridge_profile_label(&link_path),
                    link_path: link_path.clone(),
                    target_path: rec.target.clone(),
                    outcome: BridgeActionOutcome::WouldRemove,
                });
            }
            bridge_removals.push(PlannedBridgeRemoval {
                key: key.clone(),
                link_path,
                expected_target: rec.target.clone(),
                state_dir: rec.state_dir.clone(),
                remove_symlink: can_remove,
            });
        }
    }

    let has_unowned_ag_bridge =
        has_unowned_antigravity_bridge(env, &loaded.effective_t3_state_dir, &bridges_being_removed);

    // Plan retirement for receipt-tracked targets no longer in the active target set.
    let mut target_retirements = Vec::new();
    for (key, rec) in &receipts.targets {
        if active_target_keys.contains(key) {
            continue;
        }
        let path = PathBuf::from(key);
        if !path_within_root(&path, &env.home_dir) {
            target_retirements.push(PlannedTargetRetirement {
                key: key.clone(),
                runtime: rec.runtime,
                path,
                original_bytes: None,
                existing_mode: None,
                needs_override_backup: false,
                action: TargetRetirementAction::DropReceiptOnly {
                    reason: "receipt path lies outside current home directory".into(),
                },
            });
            continue;
        }

        let original_bytes = read_regular_optional(&path, &env.home_dir)?;
        let Some(bytes) = original_bytes else {
            target_retirements.push(PlannedTargetRetirement {
                key: key.clone(),
                runtime: rec.runtime,
                path,
                original_bytes: None,
                existing_mode: None,
                needs_override_backup: false,
                action: TargetRetirementAction::DropReceiptOnly {
                    reason: "instruction file is already absent".into(),
                },
            });
            continue;
        };
        let existing_mode = read_unix_mode(&path)?;

        let text = String::from_utf8(bytes.clone()).map_err(|_| {
            OnefoldError::Config(format!(
                "retired instruction file is not valid UTF-8: {}",
                path.display()
            ))
        })?;

        let Some((_, _, block)) = extract_block(&text, &path)? else {
            target_retirements.push(PlannedTargetRetirement {
                key: key.clone(),
                runtime: rec.runtime,
                path,
                original_bytes: Some(bytes),
                existing_mode,
                needs_override_backup: false,
                action: TargetRetirementAction::DropReceiptOnly {
                    reason: "onefold managed block is already absent".into(),
                },
            });
            continue;
        };

        let on_disk_sha = sha256_hex(block.as_bytes());
        let mut needs_override_backup = false;
        if on_disk_sha != rec.block_sha256 {
            if !adopt {
                return Err(OnefoldError::install_conflict(
                    &path,
                    "retired runtime's onefold block was edited externally; inspect it or pass --adopt to strip",
                ));
            }
            needs_override_backup = true;
        }

        let action = match remove_block_with_preamble(&text, rec.runtime.default_preamble(), &path)?
        {
            RemoveOutcome::NotPresent => TargetRetirementAction::DropReceiptOnly {
                reason: "onefold managed block is already absent".into(),
            },
            RemoveOutcome::DeleteFile => {
                if rec.runtime == RuntimeKind::Antigravity && has_unowned_ag_bridge {
                    TargetRetirementAction::RetainEmptyFile {
                        reason:
                            "kept empty file to avoid breaking an unowned T3 Antigravity symlink"
                                .into(),
                    }
                } else {
                    TargetRetirementAction::DeleteFile
                }
            }
            RemoveOutcome::Rewrite {
                new_content,
                preserved_user_lines,
            } => TargetRetirementAction::Rewrite {
                new_content,
                preserved_user_lines,
            },
        };

        target_retirements.push(PlannedTargetRetirement {
            key: key.clone(),
            runtime: rec.runtime,
            path,
            original_bytes: Some(bytes),
            existing_mode,
            needs_override_backup,
            action,
        });
    }

    // Flatten module bodies + reference assets into one receipt-tracked install set.
    let mut desired_assets = Vec::new();
    for m in &bundle.modules {
        desired_assets.push((
            m.id.clone(),
            m.install_path.clone(),
            m.raw_content.as_bytes().to_vec(),
            m.sha256.clone(),
            false,
        ));
        for r in &m.references {
            desired_assets.push((
                format!("{}/references/{}", m.id, r.rel_path),
                r.install_path.clone(),
                r.raw_bytes.clone(),
                r.sha256.clone(),
                r.is_binary,
            ));
        }
    }

    let mut planned_assets = Vec::new();
    let mut asset_removals = Vec::new();
    let mut active_keys = BTreeSet::new();
    for (key, install_path, bytes, sha256, is_binary) in desired_assets {
        active_keys.insert(key.clone());

        // Handle module shape swaps (`foo.md` <-> `foo/module.md`) where logical key stays
        // the same but the physical `install_path` moved.
        if let Some(rec) = receipts.assets.get(&key)
            && rec.install_path != install_path
            && let Some(old_bytes) = read_regular_optional(&rec.install_path, &env.data_dir)?
        {
            let on_disk_sha = hash_asset_bytes(&old_bytes, rec.is_binary);
            let mut needs_override_backup = false;
            if on_disk_sha != rec.sha256 {
                if !adopt {
                    return Err(OnefoldError::install_conflict(
                        &rec.install_path,
                        "previous module asset path was edited externally before shape swap; pass --adopt to replace",
                    ));
                }
                needs_override_backup = true;
            }
            asset_removals.push(PlannedAssetRemoval {
                key: key.clone(),
                install_path: rec.install_path.clone(),
                expected_bytes: Some(old_bytes),
                remove_receipt: false,
                needs_override_backup,
            });
        }

        let original_bytes = read_regular_optional(&install_path, &env.data_dir)?;
        let mut adopted_asset_conflict = false;
        if let Some(ref existing) = original_bytes {
            match receipts.assets.get(&key) {
                Some(rec) if rec.install_path == install_path => {
                    let on_disk_sha = hash_asset_bytes(existing, rec.is_binary);
                    if rec.sha256 != on_disk_sha {
                        if !adopt {
                            return Err(OnefoldError::install_conflict(
                                &install_path,
                                "installed module asset was modified externally; pass --adopt to overwrite",
                            ));
                        }
                        adopted_asset_conflict = true;
                    }
                }
                _ => {
                    if !adopt {
                        return Err(OnefoldError::install_conflict(
                            &install_path,
                            "found an existing installed module asset with no ownership receipt; inspect it or pass --adopt to take ownership",
                        ));
                    }
                    adopted_asset_conflict = true;
                }
            }
        }
        let changed = original_bytes
            .as_deref()
            .map(|b| b != bytes.as_slice())
            .unwrap_or(true);
        if !changed
            && receipts
                .assets
                .get(&key)
                .is_none_or(|r| r.install_path != install_path || r.sha256 != sha256)
        {
            receipts_refresh_needed = true;
        }
        planned_assets.push(PlannedAssetWrite {
            key,
            install_path,
            bytes,
            sha256,
            is_binary,
            original_bytes,
            changed,
            needs_override_backup: adopted_asset_conflict && changed,
        });
    }

    for (key, rec) in &receipts.assets {
        if active_keys.contains(key) {
            continue;
        }
        if let Some(bytes) = read_regular_optional(&rec.install_path, &env.data_dir)? {
            let on_disk_sha = hash_asset_bytes(&bytes, rec.is_binary);
            let mut needs_override_backup = false;
            if on_disk_sha != rec.sha256 {
                if !adopt {
                    return Err(OnefoldError::install_conflict(
                        &rec.install_path,
                        "retired module asset was edited externally; refusing to delete without --adopt",
                    ));
                }
                needs_override_backup = true;
            }
            asset_removals.push(PlannedAssetRemoval {
                key: key.clone(),
                install_path: rec.install_path.clone(),
                expected_bytes: Some(bytes),
                remove_receipt: true,
                needs_override_backup,
            });
        } else {
            // File is already absent on disk — drop the orphaned receipt so doctor converges.
            asset_removals.push(PlannedAssetRemoval {
                key: key.clone(),
                install_path: rec.install_path.clone(),
                expected_bytes: None,
                remove_receipt: true,
                needs_override_backup: false,
            });
        }
    }

    if unattended
        && (!target_retirements.is_empty()
            || !asset_removals.is_empty()
            || !bridge_removals.is_empty())
    {
        let mut items = Vec::new();
        for rem in &target_retirements {
            items.push(format!("target {} ({})", rem.runtime, rem.path.display()));
        }
        for rem in &asset_removals {
            items.push(format!("asset {}", rem.key));
        }
        for rem in &bridge_removals {
            items.push(format!("bridge {}", rem.link_path.display()));
        }
        return Err(OnefoldError::Config(format!(
            "refusing retirements in --unattended mode ({}); review with `onefold install` and run `onefold install --apply` interactively",
            items.join(", ")
        )));
    }

    let bridge_actions =
        if loaded.manifest.t3.discover && loaded.manifest.t3.link_antigravity && ag_active {
            link_antigravity_bridges(env, &loaded.effective_t3_state_dir, false, false)?
        } else {
            retired_bridge_actions
        };
    let unlinked_antigravity_homes = if ag_active
        && loaded.manifest.t3.discover
        && !loaded.manifest.t3.link_antigravity
        && !loaded.host_disabled_antigravity_link
    {
        target_plan
            .t3
            .as_ref()
            .map(|t3| {
                t3.antigravity_homes
                    .iter()
                    .filter(|h| h.state == AntigravityBridgeState::Missing)
                    .count()
            })
            .unwrap_or(0)
    } else {
        0
    };

    let mut warnings = bundle.warnings.clone();
    warnings.extend(collect_runtime_warnings(env, loaded, bundle, target_plan));

    Ok(InstallPlan {
        config_dir: env.config_dir.clone(),
        layer_labels: bundle.layer_labels.clone(),
        layers: bundle.layers.clone(),
        host_config_path: loaded.host_config_path.clone(),
        targets: planned_targets,
        skipped_runtimes: target_plan.skipped.clone(),
        target_retirements,
        assets: planned_assets,
        asset_removals,
        bridge_actions,
        bridge_removals,
        receipts_refresh_needed,
        unlinked_antigravity_homes,
        warnings,
        override_backups: Vec::new(),
        base_input_sha256: bundle.base_input_sha256.clone(),
        block_sha256: bundle.block_sha256.clone(),
        input_sha256: bundle.input_sha256.clone(),
    })
}

/// Produce a complete read-only diff comparing on-disk targets, retired targets,
/// on-demand modules/references, and T3 bridge links against the compiled bundle,
/// including externally modified or unreceipted files so users and agents can
/// inspect before passing `--adopt`.
pub fn diff_install(
    env: &OnefoldEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
) -> Result<InstallDiffReport> {
    let receipts = ReceiptStore::load(&env.receipts_path())?;
    let mut rows = Vec::new();
    let mut active_target_keys = BTreeSet::new();
    let mut has_changes = false;
    let mut has_conflicts = false;
    let mut receipts_refresh_needed = false;

    for target in &target_plan.targets {
        let rt_block = bundle.block_for(target.runtime);
        let key = ReceiptStore::target_key(&target.instruction_path);
        active_target_keys.insert(key.clone());
        let receipt = receipts.targets.get(&key);

        let original_bytes = match read_regular_optional(&target.instruction_path, &env.home_dir) {
            Ok(b) => b,
            Err(err) => {
                has_conflicts = true;
                rows.push(InstallDiffTarget {
                    runtime: target.runtime,
                    path: target.instruction_path.clone(),
                    status: "conflict".into(),
                    has_diff: false,
                    note: Some(err.to_string()),
                    diff: None,
                });
                continue;
            }
        };

        let Some(bytes) = original_bytes else {
            let created_content = splice_block_with_preamble(
                None,
                &rt_block.content,
                target.runtime.default_preamble(),
                &target.instruction_path,
            )
            .map(|o| o.new_content)
            .unwrap_or_else(|_| format!("{}\n", rt_block.content));
            let projected_bytes = created_content.len();
            let cap_note = if target.runtime == RuntimeKind::Antigravity
                && projected_bytes > ANTIGRAVITY_RULE_BYTE_LIMIT
            {
                Some(format!(
                    "exceeds Antigravity {ANTIGRAVITY_RULE_BYTE_LIMIT} B limit ({projected_bytes} B)"
                ))
            } else if target.runtime == RuntimeKind::Opencode
                && projected_bytes > OPENCODE_RULE_BYTE_LIMIT
            {
                Some(format!(
                    "exceeds OpenCode {OPENCODE_RULE_BYTE_LIMIT} B limit ({projected_bytes} B)"
                ))
            } else {
                None
            };
            let cap_conflict = cap_note.is_some();
            if cap_conflict {
                has_conflicts = true;
            }
            has_changes = true;
            let diff = unified_line_diff(
                "",
                created_content.trim_end_matches('\n'),
                "(absent)",
                "compiled",
            );
            rows.push(InstallDiffTarget {
                runtime: target.runtime,
                path: target.instruction_path.clone(),
                status: if cap_conflict { "conflict" } else { "create" }.into(),
                has_diff: true,
                note: cap_note,
                diff: Some(diff),
            });
            continue;
        };

        let Ok(text) = String::from_utf8(bytes) else {
            has_conflicts = true;
            rows.push(InstallDiffTarget {
                runtime: target.runtime,
                path: target.instruction_path.clone(),
                status: "conflict".into(),
                has_diff: false,
                note: Some("instruction file is not valid UTF-8".into()),
                diff: None,
            });
            continue;
        };

        let extracted = match extract_block(&text, &target.instruction_path) {
            Ok(e) => e,
            Err(err) => {
                has_conflicts = true;
                rows.push(InstallDiffTarget {
                    runtime: target.runtime,
                    path: target.instruction_path.clone(),
                    status: "marker_conflict".into(),
                    has_diff: false,
                    note: Some(err.to_string()),
                    diff: None,
                });
                continue;
            }
        };

        let projected_conflict_note = splice_block_with_preamble(
            Some(&text),
            &rt_block.content,
            target.runtime.default_preamble(),
            &target.instruction_path,
        )
        .ok()
        .and_then(|s| {
            if target.runtime == RuntimeKind::Antigravity
                && s.new_content.len() > ANTIGRAVITY_RULE_BYTE_LIMIT
            {
                Some(format!(
                    "projected file exceeds Antigravity {ANTIGRAVITY_RULE_BYTE_LIMIT} B limit ({} B)",
                    s.new_content.len()
                ))
            } else if target.runtime == RuntimeKind::Opencode
                && s.new_content.len() > OPENCODE_RULE_BYTE_LIMIT
            {
                Some(format!(
                    "projected file exceeds OpenCode {OPENCODE_RULE_BYTE_LIMIT} B limit ({} B)",
                    s.new_content.len()
                ))
            } else if target.runtime == RuntimeKind::Cursor
                && !has_always_apply_frontmatter(&s.new_content)
            {
                Some(
                    "existing Cursor rule file is missing `alwaysApply: true` YAML frontmatter; add it at the top of the file or remove the file before installing"
                        .into(),
                )
            } else {
                None
            }
        });
        if projected_conflict_note.is_some() {
            has_conflicts = true;
        }

        match extracted {
            None => {
                has_changes = true;
                let diff =
                    unified_line_diff("", &rt_block.content, "(no onefold block)", "compiled");
                let has_projected_conflict = projected_conflict_note.is_some();
                let note = projected_conflict_note.or_else(|| {
                    Some("existing user text outside onefold markers will be preserved".into())
                });
                rows.push(InstallDiffTarget {
                    runtime: target.runtime,
                    path: target.instruction_path.clone(),
                    status: if has_projected_conflict {
                        "conflict"
                    } else {
                        "append"
                    }
                    .into(),
                    has_diff: true,
                    note,
                    diff: Some(diff),
                });
            }
            Some((_, _, on_disk_block)) => {
                let on_disk_sha = sha256_hex(on_disk_block.as_bytes());
                let (mut status, mut note, conflict) = match receipt {
                    None => (
                        "unreceipted_conflict",
                        Some("existing onefold block has no ownership receipt; pass --adopt to take ownership".into()),
                        true,
                    ),
                    Some(rec) if rec.block_sha256 != on_disk_sha => (
                        "tampered_conflict",
                        Some("managed onefold block was edited externally since last install; review diff before passing --adopt".into()),
                        true,
                    ),
                    Some(rec) => {
                        if rec.input_sha256 != bundle.input_sha256 {
                            receipts_refresh_needed = true;
                        }
                        if on_disk_sha == rt_block.sha256 {
                            ("unchanged", None, false)
                        } else {
                            ("update", None, false)
                        }
                    }
                };
                if let Some(conflict_note) = projected_conflict_note {
                    status = "conflict";
                    note = Some(match note {
                        Some(existing) => format!("{existing}; {conflict_note}"),
                        None => conflict_note,
                    });
                }
                if conflict {
                    has_conflicts = true;
                }
                let block_differs = on_disk_block != rt_block.content;
                if block_differs {
                    has_changes = true;
                }
                let diff = if block_differs {
                    Some(unified_line_diff(
                        &on_disk_block,
                        &rt_block.content,
                        "on-disk onefold block",
                        "compiled onefold block",
                    ))
                } else {
                    None
                };
                rows.push(InstallDiffTarget {
                    runtime: target.runtime,
                    path: target.instruction_path.clone(),
                    status: status.into(),
                    has_diff: block_differs,
                    note,
                    diff,
                });
            }
        }
    }

    if !receipts.input_sha256.is_empty() && receipts.input_sha256 != bundle.input_sha256 {
        receipts_refresh_needed = true;
    }

    let ag_active = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Antigravity);
    let mut diff_bridges_being_removed: BTreeSet<PathBuf> = BTreeSet::new();
    let mut diff_retired_bridge_actions = Vec::new();
    if !ag_active && !receipts.bridge_links.is_empty() {
        for (key, rec) in &receipts.bridge_links {
            let link_path = PathBuf::from(key);
            if validate_owned_bridge_symlink(&link_path, &rec.target, &rec.state_dir) {
                diff_bridges_being_removed.insert(link_path.clone());
                diff_retired_bridge_actions.push(BridgeAction {
                    profile_id: bridge_profile_label(&link_path),
                    link_path,
                    target_path: rec.target.clone(),
                    outcome: BridgeActionOutcome::WouldRemove,
                });
            }
        }
    }
    let diff_has_unowned_ag_bridge = has_unowned_antigravity_bridge(
        env,
        &loaded.effective_t3_state_dir,
        &diff_bridges_being_removed,
    );

    // Inspect retired targets.
    let mut retired_targets = Vec::new();
    for (key, rec) in &receipts.targets {
        if active_target_keys.contains(key) {
            continue;
        }
        has_changes = true;
        let path = PathBuf::from(key);
        if !path_within_root(&path, &env.home_dir) {
            retired_targets.push(InstallDiffRetiredTarget {
                runtime: rec.runtime,
                path,
                status: "drop_receipt_only".into(),
                has_diff: false,
                note: Some("receipt path lies outside current home directory".into()),
            });
            continue;
        }
        match read_regular_optional(&path, &env.home_dir) {
            Err(err) => {
                has_conflicts = true;
                retired_targets.push(InstallDiffRetiredTarget {
                    runtime: rec.runtime,
                    path,
                    status: "conflict".into(),
                    has_diff: false,
                    note: Some(err.to_string()),
                });
            }
            Ok(None) => {
                retired_targets.push(InstallDiffRetiredTarget {
                    runtime: rec.runtime,
                    path,
                    status: "drop_receipt_only".into(),
                    has_diff: false,
                    note: Some("instruction file is already absent".into()),
                });
            }
            Ok(Some(bytes)) => match String::from_utf8(bytes) {
                Err(_) => {
                    has_conflicts = true;
                    retired_targets.push(InstallDiffRetiredTarget {
                        runtime: rec.runtime,
                        path,
                        status: "conflict".into(),
                        has_diff: false,
                        note: Some("retired instruction file is not valid UTF-8".into()),
                    });
                }
                Ok(text) => match extract_block(&text, &path) {
                    Err(err) => {
                        has_conflicts = true;
                        retired_targets.push(InstallDiffRetiredTarget {
                            runtime: rec.runtime,
                            path,
                            status: "marker_conflict".into(),
                            has_diff: false,
                            note: Some(err.to_string()),
                        });
                    }
                    Ok(None) => {
                        retired_targets.push(InstallDiffRetiredTarget {
                            runtime: rec.runtime,
                            path,
                            status: "drop_receipt_only".into(),
                            has_diff: false,
                            note: Some("onefold managed block is already absent".into()),
                        });
                    }
                    Ok(Some((_, _, block))) => {
                        let on_disk_sha = sha256_hex(block.as_bytes());
                        if on_disk_sha != rec.block_sha256 {
                            has_conflicts = true;
                            retired_targets.push(InstallDiffRetiredTarget {
                                runtime: rec.runtime,
                                path,
                                status: "tampered_conflict".into(),
                                has_diff: true,
                                note: Some(
                                    "retired runtime's onefold block was edited externally; pass --adopt to strip"
                                        .into(),
                                ),
                            });
                        } else {
                            let (status, note) = match remove_block_with_preamble(
                                &text,
                                rec.runtime.default_preamble(),
                                &path,
                            ) {
                                Ok(RemoveOutcome::DeleteFile) => {
                                    if rec.runtime == RuntimeKind::Antigravity
                                        && diff_has_unowned_ag_bridge
                                    {
                                        (
                                            "retain_empty_file",
                                            Some(
                                                "kept empty file to avoid breaking an unowned T3 Antigravity symlink"
                                                    .into(),
                                            ),
                                        )
                                    } else {
                                        ("delete_file", None)
                                    }
                                }
                                Ok(RemoveOutcome::Rewrite { .. }) => ("strip_block", None),
                                _ => ("drop_receipt_only", None),
                            };
                            retired_targets.push(InstallDiffRetiredTarget {
                                runtime: rec.runtime,
                                path,
                                status: status.into(),
                                has_diff: true,
                                note,
                            });
                        }
                    }
                },
            },
        }
    }

    // Inspect desired and retired on-demand module bodies & reference assets.
    let mut asset_rows = Vec::new();
    let mut active_asset_keys = BTreeSet::new();
    let mut desired_assets = Vec::new();
    for m in &bundle.modules {
        desired_assets.push((
            m.id.clone(),
            m.install_path.clone(),
            m.raw_content.as_bytes().to_vec(),
            m.sha256.clone(),
            false,
        ));
        for r in &m.references {
            desired_assets.push((
                format!("{}/references/{}", m.id, r.rel_path),
                r.install_path.clone(),
                r.raw_bytes.clone(),
                r.sha256.clone(),
                r.is_binary,
            ));
        }
    }

    for (key, install_path, bytes, sha256, is_binary) in desired_assets {
        active_asset_keys.insert(key.clone());

        // Check shape-swap old path if the logical module moved.
        if let Some(rec) = receipts.assets.get(&key)
            && rec.install_path != install_path
        {
            match read_regular_optional(&rec.install_path, &env.data_dir) {
                Err(err) => {
                    has_conflicts = true;
                    asset_rows.push(InstallDiffAsset {
                        key: key.clone(),
                        path: rec.install_path.clone(),
                        status: "conflict".into(),
                        has_diff: false,
                        is_binary: rec.is_binary,
                        old_bytes: None,
                        new_bytes: None,
                        old_sha256: None,
                        new_sha256: None,
                        note: Some(err.to_string()),
                        diff: None,
                    });
                }
                Ok(Some(old_bytes)) => {
                    has_changes = true;
                    let on_disk_sha = hash_asset_bytes(&old_bytes, rec.is_binary);
                    let tampered = on_disk_sha != rec.sha256;
                    if tampered {
                        has_conflicts = true;
                    }
                    asset_rows.push(InstallDiffAsset {
                        key: key.clone(),
                        path: rec.install_path.clone(),
                        status: if tampered {
                            "tampered_conflict"
                        } else {
                            "remove"
                        }
                        .into(),
                        has_diff: true,
                        is_binary: rec.is_binary,
                        old_bytes: Some(old_bytes.len()),
                        new_bytes: None,
                        old_sha256: Some(on_disk_sha),
                        new_sha256: None,
                        note: Some(if tampered {
                            "previous module path edited externally before shape swap; pass --adopt to replace".into()
                        } else {
                            "previous module path will be removed after shape swap".into()
                        }),
                        diff: None,
                    });
                }
                Ok(None) => {}
            }
        }

        match read_regular_optional(&install_path, &env.data_dir) {
            Err(err) => {
                has_conflicts = true;
                asset_rows.push(InstallDiffAsset {
                    key,
                    path: install_path,
                    status: "conflict".into(),
                    has_diff: false,
                    is_binary,
                    old_bytes: None,
                    new_bytes: Some(bytes.len()),
                    old_sha256: None,
                    new_sha256: Some(sha256),
                    note: Some(err.to_string()),
                    diff: None,
                });
            }
            Ok(None) => {
                has_changes = true;
                let note = Some(format!(
                    "new {} asset ({} B, sha256:{})",
                    if is_binary { "binary" } else { "text" },
                    bytes.len(),
                    &sha256[..12.min(sha256.len())]
                ));
                asset_rows.push(InstallDiffAsset {
                    key,
                    path: install_path,
                    status: "create".into(),
                    has_diff: true,
                    is_binary,
                    old_bytes: None,
                    new_bytes: Some(bytes.len()),
                    old_sha256: None,
                    new_sha256: Some(sha256),
                    note,
                    diff: None,
                });
            }
            Ok(Some(existing)) => {
                let rec = receipts.assets.get(&key);
                let existing_sha_for_desired = hash_asset_bytes(&existing, is_binary);
                let bytes_differ = existing != bytes;
                if bytes_differ {
                    has_changes = true;
                }
                let (status, note, conflict) = match rec {
                    Some(r) if r.install_path == install_path => {
                        let on_disk_sha_for_rec = hash_asset_bytes(&existing, r.is_binary);
                        if on_disk_sha_for_rec != r.sha256 {
                            (
                                "tampered_conflict",
                                Some("installed module asset was modified externally; review diff before passing --adopt".into()),
                                true,
                            )
                        } else if bytes_differ {
                            ("update", None, false)
                        } else {
                            if r.sha256 != sha256 {
                                receipts_refresh_needed = true;
                            }
                            ("unchanged", None, false)
                        }
                    }
                    _ => (
                        "unreceipted_conflict",
                        Some("existing installed module asset has no ownership receipt; inspect before passing --adopt".into()),
                        true,
                    ),
                };
                if conflict {
                    has_conflicts = true;
                }
                let (diff, extra_note) = if bytes_differ {
                    if is_binary {
                        (
                            None,
                            Some(format!(
                                "binary content differs: on-disk {} B (sha256:{}) -> compiled {} B (sha256:{})",
                                existing.len(),
                                &existing_sha_for_desired[..12.min(existing_sha_for_desired.len())],
                                bytes.len(),
                                &sha256[..12.min(sha256.len())]
                            )),
                        )
                    } else {
                        let old_text = normalize_newlines(&String::from_utf8_lossy(&existing));
                        let new_text = normalize_newlines(&String::from_utf8_lossy(&bytes));
                        (
                            Some(unified_line_diff(
                                &old_text,
                                &new_text,
                                "on-disk asset",
                                "compiled asset",
                            )),
                            None,
                        )
                    }
                } else {
                    (None, None)
                };
                let final_note = match (note, extra_note) {
                    (Some(a), Some(b)) => Some(format!("{a}; {b}")),
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                };
                asset_rows.push(InstallDiffAsset {
                    key,
                    path: install_path,
                    status: status.into(),
                    has_diff: bytes_differ,
                    is_binary,
                    old_bytes: Some(existing.len()),
                    new_bytes: Some(bytes.len()),
                    old_sha256: Some(existing_sha_for_desired),
                    new_sha256: Some(sha256),
                    note: final_note,
                    diff,
                });
            }
        }
    }

    for (key, rec) in &receipts.assets {
        if active_asset_keys.contains(key) {
            continue;
        }
        has_changes = true;
        match read_regular_optional(&rec.install_path, &env.data_dir) {
            Err(err) => {
                has_conflicts = true;
                asset_rows.push(InstallDiffAsset {
                    key: key.clone(),
                    path: rec.install_path.clone(),
                    status: "conflict".into(),
                    has_diff: false,
                    is_binary: rec.is_binary,
                    old_bytes: None,
                    new_bytes: None,
                    old_sha256: None,
                    new_sha256: None,
                    note: Some(err.to_string()),
                    diff: None,
                });
            }
            Ok(None) => {
                asset_rows.push(InstallDiffAsset {
                    key: key.clone(),
                    path: rec.install_path.clone(),
                    status: "drop_receipt_only".into(),
                    has_diff: false,
                    is_binary: rec.is_binary,
                    old_bytes: None,
                    new_bytes: None,
                    old_sha256: None,
                    new_sha256: None,
                    note: Some("retired asset is already absent; receipt will be removed".into()),
                    diff: None,
                });
            }
            Ok(Some(existing)) => {
                let on_disk_sha = hash_asset_bytes(&existing, rec.is_binary);
                let tampered = on_disk_sha != rec.sha256;
                if tampered {
                    has_conflicts = true;
                }
                asset_rows.push(InstallDiffAsset {
                    key: key.clone(),
                    path: rec.install_path.clone(),
                    status: if tampered {
                        "tampered_conflict"
                    } else {
                        "remove"
                    }
                    .into(),
                    has_diff: true,
                    is_binary: rec.is_binary,
                    old_bytes: Some(existing.len()),
                    new_bytes: None,
                    old_sha256: Some(on_disk_sha),
                    new_sha256: None,
                    note: Some(if tampered {
                        "retired module asset was edited externally; refusing to delete without --adopt".into()
                    } else {
                        format!("retired asset ({} B) will be removed", existing.len())
                    }),
                    diff: None,
                });
            }
        }
    }

    let bridge_actions =
        if loaded.manifest.t3.discover && loaded.manifest.t3.link_antigravity && ag_active {
            link_antigravity_bridges(env, &loaded.effective_t3_state_dir, false, false)?
        } else {
            diff_retired_bridge_actions
        };
    for b in &bridge_actions {
        match b.outcome {
            BridgeActionOutcome::WouldLink
            | BridgeActionOutcome::Linked
            | BridgeActionOutcome::WouldRemove
            | BridgeActionOutcome::Removed => has_changes = true,
            BridgeActionOutcome::SkippedConflict(_) | BridgeActionOutcome::FailedPrivilege(_) => {
                has_conflicts = true;
            }
            BridgeActionOutcome::AlreadyLinked => {}
        }
    }
    if receipts_refresh_needed {
        has_changes = true;
    }

    let mut warnings = bundle.warnings.clone();
    warnings.extend(collect_runtime_warnings(env, loaded, bundle, target_plan));

    Ok(InstallDiffReport {
        report_schema: 1,
        command: "install".to_string(),
        mode: "diff".to_string(),
        onefold_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        ok: !has_conflicts,
        has_changes,
        has_conflicts,
        config_dir: env.config_dir.clone(),
        host_config_path: loaded.host_config_path.clone(),
        base_input_sha256: bundle.base_input_sha256.clone(),
        input_sha256: bundle.input_sha256.clone(),
        targets: rows,
        skipped_runtimes: target_plan.skipped.clone(),
        assets: asset_rows,
        retired_targets,
        bridge_actions,
        receipts_refresh_needed,
        warnings,
    })
}

pub fn apply_install(
    env: &OnefoldEnv,
    loaded: &LoadedConfig,
    mut plan: InstallPlan,
) -> Result<InstallPlan> {
    with_writer_lock(&env.lock_path(), &env.data_dir, || {
        let mut receipts = ReceiptStore::load(&env.receipts_path())?;
        let mut override_backups = Vec::new();

        // Re-verify destinations right before writing (TOCTOU guard).
        for t in &plan.targets {
            let current = read_regular_optional(&t.path, &env.home_dir)?;
            if current != t.original_bytes {
                return Err(OnefoldError::concurrent_conflict(
                    &t.path,
                    "destination file changed on disk between preview and apply; rerun `onefold install`",
                ));
            }
            if current.is_some() && read_unix_mode(&t.path)? != t.existing_mode {
                return Err(OnefoldError::concurrent_conflict(
                    &t.path,
                    "destination file permissions changed on disk between preview and apply; rerun `onefold install`",
                ));
            }
        }
        for rem in &plan.target_retirements {
            if !matches!(rem.action, TargetRetirementAction::DropReceiptOnly { .. }) {
                let current = read_regular_optional(&rem.path, &env.home_dir)?;
                if current != rem.original_bytes {
                    return Err(OnefoldError::concurrent_conflict(
                        &rem.path,
                        "retired destination file changed on disk between preview and apply; rerun `onefold install`",
                    ));
                }
                if current.is_some() && read_unix_mode(&rem.path)? != rem.existing_mode {
                    return Err(OnefoldError::concurrent_conflict(
                        &rem.path,
                        "retired destination file permissions changed on disk between preview and apply; rerun `onefold install`",
                    ));
                }
            }
        }
        for a in &plan.assets {
            let current = read_regular_optional(&a.install_path, &env.data_dir)?;
            if current != a.original_bytes {
                return Err(OnefoldError::concurrent_conflict(
                    &a.install_path,
                    "installed module asset changed during apply; rerun `onefold install`",
                ));
            }
        }
        for rem in &plan.asset_removals {
            let current = read_regular_optional(&rem.install_path, &env.data_dir)?;
            if current != rem.expected_bytes {
                return Err(OnefoldError::concurrent_conflict(
                    &rem.install_path,
                    "retired module asset changed on disk between preview and apply; rerun `onefold install`",
                ));
            }
        }

        // 0. If Antigravity is being retired, remove owned bridge symlinks BEFORE deleting
        // the shared Antigravity instruction file so no owned symlink is ever left dangling.
        for br in &plan.bridge_removals {
            if br.remove_symlink {
                if !validate_owned_bridge_symlink(&br.link_path, &br.expected_target, &br.state_dir)
                {
                    return Err(OnefoldError::concurrent_conflict(
                        &br.link_path,
                        "owned T3 Antigravity bridge symlink changed on disk during apply; rerun `onefold install`",
                    ));
                }
                std::fs::remove_file(&br.link_path)
                    .map_err(|e| OnefoldError::io(&br.link_path, e))?;
                for action in &mut plan.bridge_actions {
                    if action.link_path == br.link_path
                        && action.outcome == BridgeActionOutcome::WouldRemove
                    {
                        action.outcome = BridgeActionOutcome::Removed;
                    }
                }
            }
            receipts.bridge_links.remove(&br.key);
            receipts.save(&env.receipts_path())?;
        }

        // 1. Retire disabled runtime blocks FIRST (before removing assets those blocks may reference).
        // Persist receipts incrementally after each mutation so a mid-run failure never causes false `tampered`.
        for rem in &plan.target_retirements {
            if !matches!(rem.action, TargetRetirementAction::DropReceiptOnly { .. }) {
                let current = read_regular_optional(&rem.path, &env.home_dir)?;
                if current != rem.original_bytes {
                    return Err(OnefoldError::concurrent_conflict(
                        &rem.path,
                        "retired destination file changed on disk during apply; rerun `onefold install`",
                    ));
                }
                if rem.needs_override_backup
                    && let Some(ref orig) = rem.original_bytes
                {
                    let saved = save_override_backup(
                        &env.backups_dir(),
                        rem.runtime.as_str(),
                        rem.runtime.instruction_filename(),
                        orig,
                    )?;
                    override_backups.push(OverrideBackup {
                        path: rem.path.clone(),
                        backup_path: saved,
                    });
                }
            }
            let write_mode = rem.existing_mode.unwrap_or(0o600);
            match &rem.action {
                TargetRetirementAction::DeleteFile => {
                    assert_safe_target(&rem.path, &env.home_dir)?;
                    std::fs::remove_file(&rem.path).map_err(|e| OnefoldError::io(&rem.path, e))?;
                }
                TargetRetirementAction::RetainEmptyFile { .. } => {
                    assert_safe_target(&rem.path, &env.home_dir)?;
                    atomic_write(&rem.path, b"", write_mode)?;
                }
                TargetRetirementAction::Rewrite { new_content, .. } => {
                    assert_safe_target(&rem.path, &env.home_dir)?;
                    atomic_write(&rem.path, new_content.as_bytes(), write_mode)?;
                }
                TargetRetirementAction::DropReceiptOnly { .. } => {}
            }
            receipts.targets.remove(&rem.key);
            receipts.save(&env.receipts_path())?;
        }

        // 2. Write active assets BEFORE deleting old shape-swap physical paths so a mid-apply
        // failure never leaves existing indexes pointing at a removed module file.
        for a in &plan.assets {
            if a.changed {
                let current = read_regular_optional(&a.install_path, &env.data_dir)?;
                if current != a.original_bytes {
                    return Err(OnefoldError::concurrent_conflict(
                        &a.install_path,
                        "installed module asset changed on disk during apply; rerun `onefold install`",
                    ));
                }
                if a.needs_override_backup
                    && let Some(ref orig) = a.original_bytes
                {
                    let saved = save_override_backup(&env.backups_dir(), "module", &a.key, orig)?;
                    override_backups.push(OverrideBackup {
                        path: a.install_path.clone(),
                        backup_path: saved,
                    });
                }
                assert_safe_target(&a.install_path, &env.data_dir)?;
                atomic_write(&a.install_path, &a.bytes, 0o600)?;
            }
            receipts.assets.insert(
                a.key.clone(),
                AssetReceipt {
                    install_path: a.install_path.clone(),
                    sha256: a.sha256.clone(),
                    is_binary: a.is_binary,
                },
            );
            if a.changed {
                receipts.save(&env.receipts_path())?;
            }
        }

        // 3. Remove retired assets & old shape-swap physical paths.
        let modules_root = env.modules_install_dir();
        for rem in &plan.asset_removals {
            let current = read_regular_optional(&rem.install_path, &env.data_dir)?;
            if current != rem.expected_bytes {
                return Err(OnefoldError::concurrent_conflict(
                    &rem.install_path,
                    "retired module asset changed on disk during apply; refusing to drop receipt",
                ));
            }
            if let Some(ref expected) = rem.expected_bytes {
                if rem.needs_override_backup {
                    let saved =
                        save_override_backup(&env.backups_dir(), "module", &rem.key, expected)?;
                    override_backups.push(OverrideBackup {
                        path: rem.install_path.clone(),
                        backup_path: saved,
                    });
                }
                assert_safe_target(&rem.install_path, &env.data_dir)?;
                std::fs::remove_file(&rem.install_path)
                    .map_err(|e| OnefoldError::io(&rem.install_path, e))?;
                prune_empty_parents(&rem.install_path, &modules_root);
            }
            if rem.remove_receipt {
                receipts.assets.remove(&rem.key);
                receipts.save(&env.receipts_path())?;
            }
        }

        // 4. Write active targets, persisting receipts after each mutated write.
        for t in &plan.targets {
            let key = ReceiptStore::target_key(&t.path);
            let mut backup_path = receipts
                .targets
                .get(&key)
                .and_then(|r| r.first_touch_backup.clone());

            let mutated = t.action != SpliceAction::Unchanged;
            if mutated {
                let current = read_regular_optional(&t.path, &env.home_dir)?;
                if current != t.original_bytes {
                    return Err(OnefoldError::concurrent_conflict(
                        &t.path,
                        "destination file changed on disk during apply; rerun `onefold install`",
                    ));
                }
                if t.needs_override_backup
                    && let Some(ref orig) = t.original_bytes
                {
                    let saved = save_override_backup(
                        &env.backups_dir(),
                        t.runtime.as_str(),
                        t.runtime.instruction_filename(),
                        orig,
                    )?;
                    override_backups.push(OverrideBackup {
                        path: t.path.clone(),
                        backup_path: saved,
                    });
                } else if t.needs_first_touch_backup
                    && let Some(ref orig) = t.original_bytes
                {
                    let saved = save_first_touch_backup(
                        &env.backups_dir(),
                        t.runtime.as_str(),
                        t.runtime.instruction_filename(),
                        orig,
                    )?;
                    backup_path = Some(saved);
                }
                assert_safe_target(&t.path, &env.home_dir)?;
                let write_mode = t.existing_mode.unwrap_or(0o600);
                atomic_write(&t.path, t.new_content.as_bytes(), write_mode)?;
            }

            receipts.targets.insert(
                key,
                TargetReceipt {
                    runtime: t.runtime,
                    block_sha256: t.block_sha256.clone(),
                    input_sha256: plan.input_sha256.clone(),
                    first_touch_backup: backup_path,
                },
            );
            if mutated {
                receipts.save(&env.receipts_path())?;
            }
        }

        let receipts_changed = plan.has_changes() || !env.receipts_path().exists();
        receipts.input_sha256 = plan.input_sha256.clone();
        receipts.block_sha256 = plan.block_sha256.clone();
        if receipts_changed {
            receipts.save(&env.receipts_path())?;
        }

        let ag_active = plan
            .targets
            .iter()
            .any(|t| t.runtime == RuntimeKind::Antigravity);
        if loaded.manifest.t3.discover && loaded.manifest.t3.link_antigravity && ag_active {
            let receipts_path = env.receipts_path();
            let state_dir = loaded.effective_t3_state_dir.clone();
            plan.bridge_actions =
                link_antigravity_bridges_incremental(env, &state_dir, true, false, |b| {
                    receipts.bridge_links.insert(
                        ReceiptStore::target_key(&b.link_path),
                        BridgeLinkReceipt {
                            target: b.target_path.clone(),
                            state_dir: state_dir.clone(),
                        },
                    );
                    receipts.save(&receipts_path)
                })?;
        }

        plan.override_backups = override_backups;
        Ok(plan)
    })
}

enum PlannedUninstallTargetOp {
    DeleteFile {
        runtime: RuntimeKind,
        path: PathBuf,
        expected_bytes: Vec<u8>,
        needs_override_backup: bool,
    },
    RetainEmptyFile {
        runtime: RuntimeKind,
        path: PathBuf,
        expected_bytes: Vec<u8>,
        existing_mode: Option<u32>,
        needs_override_backup: bool,
    },
    Rewrite {
        runtime: RuntimeKind,
        path: PathBuf,
        expected_bytes: Vec<u8>,
        existing_mode: Option<u32>,
        new_content: String,
        needs_override_backup: bool,
    },
    DropReceiptOnly,
}

struct PlannedUninstallAsset {
    key: String,
    file: Option<PlannedUninstallAssetFile>,
}

struct PlannedUninstallAssetFile {
    path: PathBuf,
    expected_bytes: Vec<u8>,
    needs_override_backup: bool,
}

struct PlannedUninstallBridge {
    key: String,
    link_path: PathBuf,
    expected_target: PathBuf,
    state_dir: PathBuf,
    remove_symlink: bool,
}

pub fn uninstall(env: &OnefoldEnv, apply: bool, force: bool) -> Result<UninstallOutcome> {
    let run = || -> Result<UninstallOutcome> {
        let mut receipts = ReceiptStore::load(&env.receipts_path())?;
        let mut items = Vec::new();
        let mut override_backups = Vec::new();
        let mut planned_bridges: Vec<PlannedUninstallBridge> = Vec::new();
        let mut bridges_being_removed: BTreeSet<PathBuf> = BTreeSet::new();
        let mut planned_targets: Vec<(String, PlannedUninstallTargetOp)> = Vec::new();
        let mut planned_assets: Vec<PlannedUninstallAsset> = Vec::new();

        // Phase 1a: preflight onefold-owned Antigravity bridge symlinks FIRST so we know which
        // symlinks will be cleanly removed before checking for remaining unowned links.
        for (key, rec) in &receipts.bridge_links {
            let link_path = PathBuf::from(key);
            let can_remove = validate_owned_bridge_symlink(&link_path, &rec.target, &rec.state_dir);
            if can_remove {
                bridges_being_removed.insert(link_path.clone());
                items.push(UninstallItem {
                    path: link_path.clone(),
                    description: format!(
                        "remove onefold-created Antigravity bridge symlink (-> {})",
                        rec.target.display()
                    ),
                    preserved_user_lines: 0,
                });
            } else {
                items.push(UninstallItem {
                    path: link_path.clone(),
                    description: "drop bridge receipt (symlink absent or modified; left in place)"
                        .into(),
                    preserved_user_lines: 0,
                });
            }
            planned_bridges.push(PlannedUninstallBridge {
                key: key.clone(),
                link_path,
                expected_target: rec.target.clone(),
                state_dir: rec.state_dir.clone(),
                remove_symlink: can_remove,
            });
        }

        let effective_t3_state_dir = resolve_uninstall_t3_state_dir(env);
        let has_unowned_ag_bridge =
            has_unowned_antigravity_bridge(env, &effective_t3_state_dir, &bridges_being_removed);

        // Phase 1b: preflight every target and asset BEFORE mutating anything on disk.
        for (key, rec) in &receipts.targets {
            let path = PathBuf::from(key);
            if !path_within_root(&path, &env.home_dir) {
                items.push(UninstallItem {
                    path,
                    description: "drop stale receipt outside current home directory".into(),
                    preserved_user_lines: 0,
                });
                planned_targets.push((key.clone(), PlannedUninstallTargetOp::DropReceiptOnly));
                continue;
            }
            let Some(bytes) = read_regular_optional(&path, &env.home_dir)? else {
                planned_targets.push((key.clone(), PlannedUninstallTargetOp::DropReceiptOnly));
                continue;
            };
            let existing_mode = read_unix_mode(&path)?;
            let text = String::from_utf8(bytes.clone()).map_err(|_| {
                OnefoldError::Config(format!("file is not valid UTF-8: {}", path.display()))
            })?;

            let mut op = PlannedUninstallTargetOp::DropReceiptOnly;
            if let Some((_, _, block)) = extract_block(&text, &path)? {
                let on_disk_sha = sha256_hex(block.as_bytes());
                let mut needs_override_backup = false;
                if on_disk_sha != rec.block_sha256 {
                    if !force {
                        return Err(OnefoldError::uninstall_conflict(
                            &path,
                            "managed onefold block was edited externally; refusing to remove without --force",
                        ));
                    }
                    needs_override_backup = true;
                }
                match remove_block_with_preamble(&text, rec.runtime.default_preamble(), &path)? {
                    RemoveOutcome::NotPresent => {}
                    RemoveOutcome::DeleteFile => {
                        if rec.runtime == RuntimeKind::Antigravity && has_unowned_ag_bridge {
                            items.push(UninstallItem {
                                path: path.clone(),
                                description: "clear onefold block and keep empty file (unowned T3 Antigravity symlink still points here)".into(),
                                preserved_user_lines: 0,
                            });
                            op = PlannedUninstallTargetOp::RetainEmptyFile {
                                runtime: rec.runtime,
                                path: path.clone(),
                                expected_bytes: bytes,
                                existing_mode,
                                needs_override_backup,
                            };
                        } else {
                            items.push(UninstallItem {
                                path: path.clone(),
                                description: "remove file (contained only onefold block)".into(),
                                preserved_user_lines: 0,
                            });
                            op = PlannedUninstallTargetOp::DeleteFile {
                                runtime: rec.runtime,
                                path: path.clone(),
                                expected_bytes: bytes,
                                needs_override_backup,
                            };
                        }
                    }
                    RemoveOutcome::Rewrite {
                        new_content,
                        preserved_user_lines,
                    } => {
                        items.push(UninstallItem {
                            path: path.clone(),
                            description: format!(
                                "strip onefold block, preserving {preserved_user_lines} user lines"
                            ),
                            preserved_user_lines,
                        });
                        op = PlannedUninstallTargetOp::Rewrite {
                            runtime: rec.runtime,
                            path: path.clone(),
                            expected_bytes: bytes,
                            existing_mode,
                            new_content,
                            needs_override_backup,
                        };
                    }
                }
            }
            planned_targets.push((key.clone(), op));
        }

        for (key, rec) in &receipts.assets {
            if let Some(bytes) = read_regular_optional(&rec.install_path, &env.data_dir)? {
                let on_disk_sha = hash_asset_bytes(&bytes, rec.is_binary);
                let mut needs_override_backup = false;
                if on_disk_sha != rec.sha256 {
                    if !force {
                        return Err(OnefoldError::uninstall_conflict(
                            &rec.install_path,
                            "installed module asset was edited externally; refusing to remove without --force",
                        ));
                    }
                    needs_override_backup = true;
                }
                items.push(UninstallItem {
                    path: rec.install_path.clone(),
                    description: format!("remove installed asset '{key}'"),
                    preserved_user_lines: 0,
                });
                planned_assets.push(PlannedUninstallAsset {
                    key: key.clone(),
                    file: Some(PlannedUninstallAssetFile {
                        path: rec.install_path.clone(),
                        expected_bytes: bytes,
                        needs_override_backup,
                    }),
                });
            } else {
                planned_assets.push(PlannedUninstallAsset {
                    key: key.clone(),
                    file: None,
                });
            }
        }

        // Phase 2: apply validated mutations, re-verifying immediately before each write/delete,
        // and persist receipts incrementally.
        if apply {
            // 2a. Remove onefold-owned bridge symlinks BEFORE deleting target instruction files.
            for br in planned_bridges {
                if br.remove_symlink {
                    if !validate_owned_bridge_symlink(
                        &br.link_path,
                        &br.expected_target,
                        &br.state_dir,
                    ) {
                        return Err(OnefoldError::concurrent_conflict(
                            &br.link_path,
                            "owned T3 Antigravity bridge symlink changed on disk during uninstall; rerun `onefold uninstall`",
                        ));
                    }
                    std::fs::remove_file(&br.link_path)
                        .map_err(|e| OnefoldError::io(&br.link_path, e))?;
                }
                receipts.bridge_links.remove(&br.key);
                receipts.save(&env.receipts_path())?;
            }

            let modules_root = env.modules_install_dir();
            for (key, op) in planned_targets {
                match op {
                    PlannedUninstallTargetOp::DeleteFile {
                        runtime,
                        path,
                        expected_bytes,
                        needs_override_backup,
                    } => {
                        let current = read_regular_optional(&path, &env.home_dir)?;
                        if current.as_deref() != Some(expected_bytes.as_slice()) {
                            return Err(OnefoldError::concurrent_conflict(
                                &path,
                                "target file changed on disk during uninstall; rerun `onefold uninstall`",
                            ));
                        }
                        if needs_override_backup {
                            let saved = save_override_backup(
                                &env.backups_dir(),
                                runtime.as_str(),
                                runtime.instruction_filename(),
                                &expected_bytes,
                            )?;
                            override_backups.push(OverrideBackup {
                                path: path.clone(),
                                backup_path: saved,
                            });
                        }
                        assert_safe_target(&path, &env.home_dir)?;
                        std::fs::remove_file(&path).map_err(|e| OnefoldError::io(&path, e))?;
                    }
                    PlannedUninstallTargetOp::RetainEmptyFile {
                        runtime,
                        path,
                        expected_bytes,
                        existing_mode,
                        needs_override_backup,
                    } => {
                        let current = read_regular_optional(&path, &env.home_dir)?;
                        if current.as_deref() != Some(expected_bytes.as_slice()) {
                            return Err(OnefoldError::concurrent_conflict(
                                &path,
                                "target file changed on disk during uninstall; rerun `onefold uninstall`",
                            ));
                        }
                        if needs_override_backup {
                            let saved = save_override_backup(
                                &env.backups_dir(),
                                runtime.as_str(),
                                runtime.instruction_filename(),
                                &expected_bytes,
                            )?;
                            override_backups.push(OverrideBackup {
                                path: path.clone(),
                                backup_path: saved,
                            });
                        }
                        assert_safe_target(&path, &env.home_dir)?;
                        atomic_write(&path, b"", existing_mode.unwrap_or(0o600))?;
                    }
                    PlannedUninstallTargetOp::Rewrite {
                        runtime,
                        path,
                        expected_bytes,
                        existing_mode,
                        new_content,
                        needs_override_backup,
                    } => {
                        let current = read_regular_optional(&path, &env.home_dir)?;
                        if current.as_deref() != Some(expected_bytes.as_slice()) {
                            return Err(OnefoldError::concurrent_conflict(
                                &path,
                                "target file changed on disk during uninstall; rerun `onefold uninstall`",
                            ));
                        }
                        if needs_override_backup {
                            let saved = save_override_backup(
                                &env.backups_dir(),
                                runtime.as_str(),
                                runtime.instruction_filename(),
                                &expected_bytes,
                            )?;
                            override_backups.push(OverrideBackup {
                                path: path.clone(),
                                backup_path: saved,
                            });
                        }
                        assert_safe_target(&path, &env.home_dir)?;
                        atomic_write(
                            &path,
                            new_content.as_bytes(),
                            existing_mode.unwrap_or(0o600),
                        )?;
                    }
                    PlannedUninstallTargetOp::DropReceiptOnly => {}
                }
                receipts.targets.remove(&key);
                receipts.save(&env.receipts_path())?;
            }
            for asset in planned_assets {
                if let Some(PlannedUninstallAssetFile {
                    path,
                    expected_bytes,
                    needs_override_backup,
                }) = asset.file
                {
                    let current = read_regular_optional(&path, &env.data_dir)?;
                    if current.as_deref() != Some(expected_bytes.as_slice()) {
                        return Err(OnefoldError::concurrent_conflict(
                            &path,
                            "installed module asset changed on disk during uninstall; rerun `onefold uninstall`",
                        ));
                    }
                    if needs_override_backup {
                        let saved = save_override_backup(
                            &env.backups_dir(),
                            "module",
                            &asset.key,
                            &expected_bytes,
                        )?;
                        override_backups.push(OverrideBackup {
                            path: path.clone(),
                            backup_path: saved,
                        });
                    }
                    assert_safe_target(&path, &env.data_dir)?;
                    std::fs::remove_file(&path).map_err(|e| OnefoldError::io(&path, e))?;
                    prune_empty_parents(&path, &modules_root);
                }
                receipts.assets.remove(&asset.key);
                receipts.save(&env.receipts_path())?;
            }
        }

        Ok(UninstallOutcome {
            items,
            override_backups,
        })
    };

    if apply {
        with_writer_lock(&env.lock_path(), &env.data_dir, run)
    } else {
        run()
    }
}

fn validate_owned_bridge_symlink(
    link_path: &Path,
    expected_target: &Path,
    state_dir: &Path,
) -> bool {
    let Some(parent) = link_path.parent() else {
        return false;
    };
    if assert_safe_target(parent, state_dir).is_err() {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(link_path) else {
        return false;
    };
    if !meta.file_type().is_symlink() {
        return false;
    }
    std::fs::read_link(link_path).is_ok_and(|target| target == expected_target)
}

fn resolve_uninstall_t3_state_dir(env: &OnefoldEnv) -> PathBuf {
    let manifest_path = env.config_dir.join("onefold.toml");
    if manifest_path.exists()
        && let Ok(loaded) = LoadedConfig::load(env, &[])
    {
        return loaded.effective_t3_state_dir;
    }
    env.t3_state_dir.clone()
}

fn bridge_profile_label(link_path: &Path) -> String {
    link_path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| link_path.display().to_string())
}

fn has_unowned_antigravity_bridge(
    env: &OnefoldEnv,
    state_dir: &Path,
    removing_links: &BTreeSet<PathBuf>,
) -> bool {
    let discovery = discover_t3(env, state_dir);
    for home in discovery.antigravity_homes {
        if home.state == AntigravityBridgeState::Linked
            && !removing_links.contains(&home.agents_link_path)
        {
            return true;
        }
    }
    false
}

fn unified_line_diff(old: &str, new: &str, old_label: &str, new_label: &str) -> String {
    let old_lines: Vec<&str> = if old.is_empty() {
        Vec::new()
    } else {
        old.lines().collect()
    };
    let new_lines: Vec<&str> = if new.is_empty() {
        Vec::new()
    } else {
        new.lines().collect()
    };

    let out = format!("--- {old_label}\n+++ {new_label}\n");
    if old_lines
        .len()
        .checked_mul(new_lines.len())
        .is_none_or(|p| p > 250_000)
    {
        // Fallback for unusually large blocks to keep diff computation fast and bounded.
        let mut raw_lines = Vec::with_capacity(old_lines.len() + new_lines.len());
        for l in &old_lines {
            raw_lines.push(format!("-{l}"));
        }
        for l in &new_lines {
            raw_lines.push(format!("+{l}"));
        }
        return finish_bounded_diff(out, &raw_lines);
    }

    let n = old_lines.len();
    let m = new_lines.len();
    let mut dp = vec![vec![0usize; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            dp[i][j] = if old_lines[i] == new_lines[j] {
                dp[i + 1][j + 1] + 1
            } else {
                dp[i + 1][j].max(dp[i][j + 1])
            };
        }
    }

    #[derive(Clone, Copy)]
    enum Edit<'a> {
        Equal(&'a str),
        Delete(&'a str),
        Insert(&'a str),
    }

    let mut edits = Vec::with_capacity(n + m);
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if old_lines[i] == new_lines[j] {
            edits.push(Edit::Equal(old_lines[i]));
            i += 1;
            j += 1;
        } else if dp[i + 1][j] >= dp[i][j + 1] {
            edits.push(Edit::Delete(old_lines[i]));
            i += 1;
        } else {
            edits.push(Edit::Insert(new_lines[j]));
            j += 1;
        }
    }
    while i < n {
        edits.push(Edit::Delete(old_lines[i]));
        i += 1;
    }
    while j < m {
        edits.push(Edit::Insert(new_lines[j]));
        j += 1;
    }

    let context = 3usize;
    let changed_indices: Vec<usize> = edits
        .iter()
        .enumerate()
        .filter_map(|(idx, e)| (!matches!(e, Edit::Equal(_))).then_some(idx))
        .collect();
    if changed_indices.is_empty() {
        return String::new();
    }

    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for idx in changed_indices {
        let start = idx.saturating_sub(context);
        let end = (idx + context + 1).min(edits.len());
        if let Some(last) = hunks.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            hunks.push((start, end));
        }
    }

    let mut rendered_lines = Vec::new();
    for (start, end) in hunks {
        let old_start = edits[..start]
            .iter()
            .filter(|e| !matches!(e, Edit::Insert(_)))
            .count()
            + 1;
        let new_start = edits[..start]
            .iter()
            .filter(|e| !matches!(e, Edit::Delete(_)))
            .count()
            + 1;
        let old_count = edits[start..end]
            .iter()
            .filter(|e| !matches!(e, Edit::Insert(_)))
            .count();
        let new_count = edits[start..end]
            .iter()
            .filter(|e| !matches!(e, Edit::Delete(_)))
            .count();
        rendered_lines.push(format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@"
        ));
        for e in &edits[start..end] {
            match e {
                Edit::Equal(l) => rendered_lines.push(format!(" {l}")),
                Edit::Delete(l) => rendered_lines.push(format!("-{l}")),
                Edit::Insert(l) => rendered_lines.push(format!("+{l}")),
            }
        }
    }

    finish_bounded_diff(out, &rendered_lines)
}

fn finish_bounded_diff(mut out: String, lines: &[String]) -> String {
    if lines.len() <= MAX_DIFF_LINES {
        for l in lines {
            out.push_str(l);
            out.push('\n');
        }
    } else {
        for l in &lines[..MAX_DIFF_LINES] {
            out.push_str(l);
            out.push('\n');
        }
        out.push_str(&format!(
            "... (truncated {} more diff lines; inspect files directly for full content)\n",
            lines.len() - MAX_DIFF_LINES
        ));
    }
    out
}

pub fn hash_asset_bytes(bytes: &[u8], is_binary: bool) -> String {
    if is_binary {
        sha256_hex(bytes)
    } else {
        sha256_hex(normalize_newlines(&String::from_utf8_lossy(bytes)).as_bytes())
    }
}

pub(crate) fn path_within_root(target: &Path, root: &Path) -> bool {
    let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    target.starts_with(root) || target.starts_with(&root_canon)
}

fn prune_empty_parents(file_path: &Path, stop_at: &Path) {
    let mut cursor = file_path.parent();
    while let Some(dir) = cursor {
        if dir == stop_at || !dir.starts_with(stop_at) {
            break;
        }
        if std::fs::remove_dir(dir).is_err() {
            break;
        }
        cursor = dir.parent();
    }
}
