use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{ANTIGRAVITY_RULE_BYTE_LIMIT, LoadedConfig, RuntimeKind};
use crate::env::KithEnv;
use crate::error::{KithError, Result};
use crate::fs_safe::{
    assert_safe_target, atomic_write, read_regular_optional, save_first_touch_backup,
    with_writer_lock,
};
use crate::markers::{RemoveOutcome, SpliceAction, extract_block, remove_block, splice_block};
use crate::receipts::{AssetReceipt, ReceiptStore, TargetReceipt};
use crate::render::{LayerDigest, RenderedBundle, normalize_newlines, sha256_hex};
use crate::t3::{BridgeAction, link_antigravity_bridges};
use crate::targets::{SkippedRuntime, TargetPlan};

#[derive(Debug, Clone)]
pub enum TargetRetirementAction {
    DeleteFile,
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
    pub action: TargetRetirementAction,
}

#[derive(Debug, Clone)]
pub struct PlannedTargetWrite {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub action: SpliceAction,
    pub original_bytes: Option<Vec<u8>>,
    pub new_content: String,
    pub block_sha256: String,
    pub managed_bytes: usize,
    pub preserved_user_lines: usize,
    pub total_bytes: usize,
    pub needs_first_touch_backup: bool,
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
}

#[derive(Debug, Clone)]
pub struct PlannedAssetRemoval {
    pub key: String,
    pub install_path: PathBuf,
    pub expected_bytes: Vec<u8>,
    pub remove_receipt: bool,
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

#[derive(Debug, Clone, Serialize)]
pub struct UninstallReport {
    pub report_schema: u32,
    pub command: String,
    pub kith_version: String,
    pub os: String,
    pub ok: bool,
    pub applied: bool,
    pub has_changes: bool,
    pub items: Vec<UninstallItem>,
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
    pub block_sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallRetirementView {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub action: String,
    pub preserved_user_lines: usize,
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
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallAssetRemovalView {
    pub key: String,
    pub path: PathBuf,
    pub remove_receipt: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct InstallReport {
    pub report_schema: u32,
    pub command: String,
    pub kith_version: String,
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
pub struct InstallDiffReport {
    pub report_schema: u32,
    pub command: String,
    pub mode: String,
    pub kith_version: String,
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
}

impl InstallDiffReport {
    pub fn format_human(&self) -> String {
        let mut out = String::new();
        out.push_str("kith install --diff (read-only block diff)\n");
        if self.targets.is_empty() {
            out.push_str("  (no active runtime targets on this host)\n");
            return out;
        }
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
            || self
                .bridge_actions
                .iter()
                .any(|b| b.outcome == crate::t3::BridgeActionOutcome::WouldLink)
    }

    pub fn has_bridge_failures(&self) -> bool {
        self.bridge_actions.iter().any(|b| {
            matches!(
                b.outcome,
                crate::t3::BridgeActionOutcome::SkippedConflict(_)
                    | crate::t3::BridgeActionOutcome::FailedPrivilege(_)
            )
        })
    }

    pub fn to_report(&self, applied: bool) -> InstallReport {
        InstallReport {
            report_schema: 1,
            command: "install".to_string(),
            kith_version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            ok: !applied || !self.has_bridge_failures(),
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
                        reason: None,
                    },
                    TargetRetirementAction::Rewrite {
                        preserved_user_lines,
                        ..
                    } => InstallRetirementView {
                        runtime: r.runtime,
                        path: r.path.clone(),
                        action: "strip_block".into(),
                        preserved_user_lines: *preserved_user_lines,
                        reason: None,
                    },
                    TargetRetirementAction::DropReceiptOnly { reason } => InstallRetirementView {
                        runtime: r.runtime,
                        path: r.path.clone(),
                        action: "drop_receipt_only".into(),
                        preserved_user_lines: 0,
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
                    }
                })
                .collect(),
            asset_removals: self
                .asset_removals
                .iter()
                .map(|r| InstallAssetRemovalView {
                    key: r.key.clone(),
                    path: r.install_path.clone(),
                    remove_receipt: r.remove_receipt,
                })
                .collect(),
            bridge_actions: self.bridge_actions.clone(),
        }
    }

    pub fn format_preview(&self, apply: bool) -> String {
        let mut out = String::new();
        out.push_str(if apply {
            "kith install (applied)\n"
        } else {
            "kith install (preview — pass --apply to write)\n"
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
            let backup_note = if t.needs_first_touch_backup {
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
                    "remove file (contained only kith block)".to_string()
                }
                TargetRetirementAction::Rewrite {
                    preserved_user_lines,
                    ..
                } => format!("strip kith block, preserving {preserved_user_lines} user lines"),
                TargetRetirementAction::DropReceiptOnly { reason } => {
                    format!("drop stale receipt ({reason})")
                }
            };
            out.push_str(&format!(
                "    - [retire] {}: {} ({desc})\n",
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
                out.push_str(&format!(
                    "    - [{}] {} -> {}{}\n",
                    verb,
                    a.key,
                    a.install_path.display(),
                    bin_tag
                ));
            }
            for rem in &self.asset_removals {
                out.push_str(&format!(
                    "    - [remove retired] {} ({})\n",
                    rem.key,
                    rem.install_path.display()
                ));
            }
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
        }

        out
    }
}

pub fn plan_install(
    env: &KithEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
    adopt: bool,
    unattended: bool,
) -> Result<InstallPlan> {
    if unattended && adopt {
        return Err(KithError::Config(
            "--unattended cannot be combined with --adopt".into(),
        ));
    }

    let receipts = ReceiptStore::load(&env.receipts_path())?;
    let mut planned_targets = Vec::new();
    let mut active_target_keys = BTreeSet::new();

    for target in &target_plan.targets {
        let rt_block = bundle.block_for(target.runtime);
        let original_bytes = read_regular_optional(&target.instruction_path, &env.home_dir)?;
        let existing_text = match &original_bytes {
            Some(bytes) => Some(String::from_utf8(bytes.clone()).map_err(|_| {
                KithError::Config(format!(
                    "instruction file is not valid UTF-8: {}",
                    target.instruction_path.display()
                ))
            })?),
            None => None,
        };

        let outcome = splice_block(
            existing_text.as_deref(),
            &rt_block.content,
            &target.instruction_path,
        )?;

        let key = ReceiptStore::target_key(&target.instruction_path);
        active_target_keys.insert(key.clone());
        let existing_receipt = receipts.targets.get(&key);

        if let Some(ref on_disk_block_sha) = outcome.existing_block_sha256 {
            match existing_receipt {
                Some(rec) if &rec.block_sha256 != on_disk_block_sha && !adopt => {
                    return Err(KithError::OwnershipConflict {
                        path: target.instruction_path.clone(),
                        reason: "managed kith block was edited externally (hash differs from receipt); inspect the diff or pass --adopt to overwrite".into(),
                    });
                }
                None if !adopt => {
                    return Err(KithError::OwnershipConflict {
                        path: target.instruction_path.clone(),
                        reason: "found an existing kith block with no ownership receipt; pass --adopt to take ownership".into(),
                    });
                }
                _ => {}
            }
        }

        let total_bytes = outcome.new_content.len();
        if target.runtime == RuntimeKind::Antigravity && total_bytes > ANTIGRAVITY_RULE_BYTE_LIMIT {
            return Err(KithError::AntigravityCapExceeded {
                path: target.instruction_path.clone(),
                bytes: total_bytes,
                limit: ANTIGRAVITY_RULE_BYTE_LIMIT,
            });
        }

        let needs_first_touch_backup = original_bytes.is_some()
            && outcome.action != SpliceAction::Unchanged
            && existing_receipt
                .and_then(|r| r.first_touch_backup.as_ref())
                .is_none();

        planned_targets.push(PlannedTargetWrite {
            runtime: target.runtime,
            path: target.instruction_path.clone(),
            action: outcome.action,
            original_bytes,
            new_content: outcome.new_content,
            block_sha256: rt_block.sha256.clone(),
            managed_bytes: rt_block.content.len() + 1,
            preserved_user_lines: outcome.preserved_user_lines,
            total_bytes,
            needs_first_touch_backup,
        });
    }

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
                action: TargetRetirementAction::DropReceiptOnly {
                    reason: "instruction file is already absent".into(),
                },
            });
            continue;
        };

        let text = String::from_utf8(bytes.clone()).map_err(|_| {
            KithError::Config(format!(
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
                action: TargetRetirementAction::DropReceiptOnly {
                    reason: "kith managed block is already absent".into(),
                },
            });
            continue;
        };

        let on_disk_sha = sha256_hex(block.as_bytes());
        if on_disk_sha != rec.block_sha256 && !adopt {
            return Err(KithError::OwnershipConflict {
                path,
                reason: "retired runtime's kith block was edited externally; inspect it or pass --adopt to strip".into(),
            });
        }

        let action = match remove_block(&text, &path)? {
            RemoveOutcome::NotPresent => TargetRetirementAction::DropReceiptOnly {
                reason: "kith managed block is already absent".into(),
            },
            RemoveOutcome::DeleteFile => TargetRetirementAction::DeleteFile,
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
            if on_disk_sha != rec.sha256 && !adopt {
                return Err(KithError::OwnershipConflict {
                    path: rec.install_path.clone(),
                    reason: "previous module asset path was edited externally before shape swap; pass --adopt to replace".into(),
                });
            }
            asset_removals.push(PlannedAssetRemoval {
                key: key.clone(),
                install_path: rec.install_path.clone(),
                expected_bytes: old_bytes,
                remove_receipt: false,
            });
        }

        let original_bytes = read_regular_optional(&install_path, &env.data_dir)?;
        if let Some(ref existing) = original_bytes {
            let on_disk_sha = hash_asset_bytes(existing, is_binary);
            match receipts.assets.get(&key) {
                Some(rec) if rec.install_path == install_path => {
                    if rec.sha256 != on_disk_sha && !adopt {
                        return Err(KithError::OwnershipConflict {
                            path: install_path.clone(),
                            reason:
                                "installed module asset was modified externally; pass --adopt to overwrite"
                                    .into(),
                        });
                    }
                }
                _ if !adopt => {
                    return Err(KithError::OwnershipConflict {
                        path: install_path.clone(),
                        reason:
                            "found an existing installed module asset with no ownership receipt; inspect it or pass --adopt to take ownership"
                                .into(),
                    });
                }
                _ => {}
            }
        }
        let changed = original_bytes
            .as_deref()
            .map(|b| b != bytes.as_slice())
            .unwrap_or(true);
        planned_assets.push(PlannedAssetWrite {
            key,
            install_path,
            bytes,
            sha256,
            is_binary,
            original_bytes,
            changed,
        });
    }

    for (key, rec) in &receipts.assets {
        if active_keys.contains(key) {
            continue;
        }
        if let Some(bytes) = read_regular_optional(&rec.install_path, &env.data_dir)? {
            let on_disk_sha = hash_asset_bytes(&bytes, rec.is_binary);
            if on_disk_sha != rec.sha256 && !adopt {
                return Err(KithError::OwnershipConflict {
                    path: rec.install_path.clone(),
                    reason: "retired module asset was edited externally; refusing to delete without --adopt".into(),
                });
            }
            asset_removals.push(PlannedAssetRemoval {
                key: key.clone(),
                install_path: rec.install_path.clone(),
                expected_bytes: bytes,
                remove_receipt: true,
            });
        }
    }

    if unattended && (!target_retirements.is_empty() || !asset_removals.is_empty()) {
        let mut items = Vec::new();
        for rem in &target_retirements {
            items.push(format!("target {} ({})", rem.runtime, rem.path.display()));
        }
        for rem in &asset_removals {
            items.push(format!("asset {}", rem.key));
        }
        return Err(KithError::Config(format!(
            "refusing retirements in --unattended mode ({}); review with `kith install` and run `kith install --apply` interactively",
            items.join(", ")
        )));
    }

    let ag_active = target_plan
        .targets
        .iter()
        .any(|t| t.runtime == RuntimeKind::Antigravity);
    let bridge_actions = if loaded.manifest.t3.link_antigravity && ag_active {
        link_antigravity_bridges(env, &loaded.effective_t3_state_dir, false)?
    } else {
        Vec::new()
    };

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
        base_input_sha256: bundle.base_input_sha256.clone(),
        block_sha256: bundle.block_sha256.clone(),
        input_sha256: bundle.input_sha256.clone(),
    })
}

/// Produce a read-only line diff comparing each active target's on-disk managed
/// block against the newly compiled block, including externally modified or
/// unreceipted blocks so users and agents can inspect before passing `--adopt`.
pub fn diff_install(
    env: &KithEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
) -> Result<InstallDiffReport> {
    let receipts = ReceiptStore::load(&env.receipts_path())?;
    let mut rows = Vec::new();
    let mut has_changes = false;
    let mut has_conflicts = false;

    for target in &target_plan.targets {
        let rt_block = bundle.block_for(target.runtime);
        let key = ReceiptStore::target_key(&target.instruction_path);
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
            has_changes = true;
            let diff = unified_line_diff("", &rt_block.content, "(absent)", "compiled");
            rows.push(InstallDiffTarget {
                runtime: target.runtime,
                path: target.instruction_path.clone(),
                status: "create".into(),
                has_diff: true,
                note: None,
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

        match extracted {
            None => {
                has_changes = true;
                let diff = unified_line_diff("", &rt_block.content, "(no kith block)", "compiled");
                rows.push(InstallDiffTarget {
                    runtime: target.runtime,
                    path: target.instruction_path.clone(),
                    status: "append".into(),
                    has_diff: true,
                    note: Some("existing user text outside kith markers will be preserved".into()),
                    diff: Some(diff),
                });
            }
            Some((_, _, on_disk_block)) => {
                let on_disk_sha = sha256_hex(on_disk_block.as_bytes());
                let (status, note, conflict) = match receipt {
                    None => (
                        "unreceipted_conflict",
                        Some("existing kith block has no ownership receipt; pass --adopt to take ownership".into()),
                        true,
                    ),
                    Some(rec) if rec.block_sha256 != on_disk_sha => (
                        "tampered_conflict",
                        Some("managed kith block was edited externally since last install; review diff before passing --adopt".into()),
                        true,
                    ),
                    Some(_) if on_disk_sha == rt_block.sha256 => ("unchanged", None, false),
                    Some(_) => ("update", None, false),
                };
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
                        "on-disk kith block",
                        "compiled kith block",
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

    Ok(InstallDiffReport {
        report_schema: 1,
        command: "install".to_string(),
        mode: "diff".to_string(),
        kith_version: env!("CARGO_PKG_VERSION").to_string(),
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
    })
}

pub fn apply_install(
    env: &KithEnv,
    loaded: &LoadedConfig,
    mut plan: InstallPlan,
) -> Result<InstallPlan> {
    with_writer_lock(&env.lock_path(), &env.data_dir, || {
        let mut receipts = ReceiptStore::load(&env.receipts_path())?;

        // Re-verify destinations right before writing (TOCTOU guard).
        for t in &plan.targets {
            let current = read_regular_optional(&t.path, &env.home_dir)?;
            if current != t.original_bytes {
                return Err(KithError::OwnershipConflict {
                    path: t.path.clone(),
                    reason: "destination file changed on disk between preview and apply; rerun `kith install`".into(),
                });
            }
        }
        for rem in &plan.target_retirements {
            if !matches!(rem.action, TargetRetirementAction::DropReceiptOnly { .. }) {
                let current = read_regular_optional(&rem.path, &env.home_dir)?;
                if current != rem.original_bytes {
                    return Err(KithError::OwnershipConflict {
                        path: rem.path.clone(),
                        reason: "retired destination file changed on disk between preview and apply; rerun `kith install`".into(),
                    });
                }
            }
        }
        for a in &plan.assets {
            let current = read_regular_optional(&a.install_path, &env.data_dir)?;
            if current != a.original_bytes {
                return Err(KithError::OwnershipConflict {
                    path: a.install_path.clone(),
                    reason: "installed module asset changed during apply; rerun `kith install`"
                        .into(),
                });
            }
        }
        for rem in &plan.asset_removals {
            let current = read_regular_optional(&rem.install_path, &env.data_dir)?;
            if current.as_deref() != Some(rem.expected_bytes.as_slice()) {
                return Err(KithError::OwnershipConflict {
                    path: rem.install_path.clone(),
                    reason:
                        "retired module asset changed on disk between preview and apply; rerun `kith install`"
                            .into(),
                });
            }
        }

        // 1. Retire disabled runtime blocks FIRST (before removing assets those blocks may reference).
        // Persist receipts incrementally after each mutation so a mid-run failure never causes false `tampered`.
        for rem in &plan.target_retirements {
            if !matches!(rem.action, TargetRetirementAction::DropReceiptOnly { .. }) {
                let current = read_regular_optional(&rem.path, &env.home_dir)?;
                if current != rem.original_bytes {
                    return Err(KithError::OwnershipConflict {
                        path: rem.path.clone(),
                        reason: "retired destination file changed on disk during apply; rerun `kith install`".into(),
                    });
                }
            }
            match &rem.action {
                TargetRetirementAction::DeleteFile => {
                    assert_safe_target(&rem.path, &env.home_dir)?;
                    std::fs::remove_file(&rem.path).map_err(|e| KithError::io(&rem.path, e))?;
                }
                TargetRetirementAction::Rewrite { new_content, .. } => {
                    assert_safe_target(&rem.path, &env.home_dir)?;
                    atomic_write(&rem.path, new_content.as_bytes(), 0o600)?;
                }
                TargetRetirementAction::DropReceiptOnly { .. } => {}
            }
            receipts.targets.remove(&rem.key);
            receipts.save(&env.receipts_path())?;
        }

        // 2. Remove retired assets & old shape-swap physical paths.
        let modules_root = env.modules_install_dir();
        for rem in &plan.asset_removals {
            let current = read_regular_optional(&rem.install_path, &env.data_dir)?;
            if current.as_deref() != Some(rem.expected_bytes.as_slice()) {
                return Err(KithError::OwnershipConflict {
                    path: rem.install_path.clone(),
                    reason: "retired module asset changed on disk during apply; refusing to drop receipt".into(),
                });
            }
            std::fs::remove_file(&rem.install_path)
                .map_err(|e| KithError::io(&rem.install_path, e))?;
            prune_empty_parents(&rem.install_path, &modules_root);
            if rem.remove_receipt {
                receipts.assets.remove(&rem.key);
                receipts.save(&env.receipts_path())?;
            }
        }

        // 3. Write active assets, persisting receipts after each mutated write.
        for a in &plan.assets {
            if a.changed {
                let current = read_regular_optional(&a.install_path, &env.data_dir)?;
                if current != a.original_bytes {
                    return Err(KithError::OwnershipConflict {
                        path: a.install_path.clone(),
                        reason: "installed module asset changed on disk during apply; rerun `kith install`".into(),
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
                    return Err(KithError::OwnershipConflict {
                        path: t.path.clone(),
                        reason:
                            "destination file changed on disk during apply; rerun `kith install`"
                                .into(),
                    });
                }
                if t.needs_first_touch_backup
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
                atomic_write(&t.path, t.new_content.as_bytes(), 0o600)?;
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

        receipts.input_sha256 = plan.input_sha256.clone();
        receipts.block_sha256 = plan.block_sha256.clone();
        receipts.save(&env.receipts_path())?;

        let ag_active = plan
            .targets
            .iter()
            .any(|t| t.runtime == RuntimeKind::Antigravity);
        if loaded.manifest.t3.link_antigravity && ag_active {
            plan.bridge_actions =
                link_antigravity_bridges(env, &loaded.effective_t3_state_dir, true)?;
        }

        Ok(plan)
    })
}

enum PlannedUninstallTargetOp {
    DeleteFile {
        path: PathBuf,
        expected_bytes: Vec<u8>,
    },
    Rewrite {
        path: PathBuf,
        expected_bytes: Vec<u8>,
        new_content: String,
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
}

pub fn uninstall(env: &KithEnv, apply: bool, force: bool) -> Result<Vec<UninstallItem>> {
    let run = || -> Result<Vec<UninstallItem>> {
        let mut receipts = ReceiptStore::load(&env.receipts_path())?;
        let mut items = Vec::new();
        let mut planned_targets: Vec<(String, PlannedUninstallTargetOp)> = Vec::new();
        let mut planned_assets: Vec<PlannedUninstallAsset> = Vec::new();

        // Phase 1: preflight every target and asset BEFORE mutating anything on disk.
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
            let text = String::from_utf8(bytes.clone()).map_err(|_| {
                KithError::Config(format!("file is not valid UTF-8: {}", path.display()))
            })?;

            let mut op = PlannedUninstallTargetOp::DropReceiptOnly;
            if let Some((_, _, block)) = extract_block(&text, &path)? {
                let on_disk_sha = sha256_hex(block.as_bytes());
                if on_disk_sha != rec.block_sha256 && !force {
                    return Err(KithError::OwnershipConflict {
                        path,
                        reason: "managed kith block was edited externally; refusing to remove without --force".into(),
                    });
                }
                match remove_block(&text, &path)? {
                    RemoveOutcome::NotPresent => {}
                    RemoveOutcome::DeleteFile => {
                        items.push(UninstallItem {
                            path: path.clone(),
                            description: "remove file (contained only kith block)".into(),
                            preserved_user_lines: 0,
                        });
                        op = PlannedUninstallTargetOp::DeleteFile {
                            path: path.clone(),
                            expected_bytes: bytes,
                        };
                    }
                    RemoveOutcome::Rewrite {
                        new_content,
                        preserved_user_lines,
                    } => {
                        items.push(UninstallItem {
                            path: path.clone(),
                            description: format!(
                                "strip kith block, preserving {preserved_user_lines} user lines"
                            ),
                            preserved_user_lines,
                        });
                        op = PlannedUninstallTargetOp::Rewrite {
                            path: path.clone(),
                            expected_bytes: bytes,
                            new_content,
                        };
                    }
                }
            }
            planned_targets.push((key.clone(), op));
        }

        for (key, rec) in &receipts.assets {
            if let Some(bytes) = read_regular_optional(&rec.install_path, &env.data_dir)? {
                let on_disk_sha = hash_asset_bytes(&bytes, rec.is_binary);
                if on_disk_sha != rec.sha256 && !force {
                    return Err(KithError::OwnershipConflict {
                        path: rec.install_path.clone(),
                        reason: "installed module asset was edited externally; refusing to remove without --force".into(),
                    });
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
                    }),
                });
            } else {
                planned_assets.push(PlannedUninstallAsset {
                    key: key.clone(),
                    file: None,
                });
            }
        }

        // Phase 2: apply validated mutations, re-verifying bytes immediately before each write/delete,
        // and persist receipts incrementally.
        if apply {
            let modules_root = env.modules_install_dir();
            for (key, op) in planned_targets {
                match op {
                    PlannedUninstallTargetOp::DeleteFile {
                        path,
                        expected_bytes,
                    } => {
                        let current = read_regular_optional(&path, &env.home_dir)?;
                        if current.as_deref() != Some(expected_bytes.as_slice()) {
                            return Err(KithError::OwnershipConflict {
                                path,
                                reason: "target file changed on disk during uninstall; rerun `kith uninstall`".into(),
                            });
                        }
                        assert_safe_target(&path, &env.home_dir)?;
                        std::fs::remove_file(&path).map_err(|e| KithError::io(&path, e))?;
                    }
                    PlannedUninstallTargetOp::Rewrite {
                        path,
                        expected_bytes,
                        new_content,
                    } => {
                        let current = read_regular_optional(&path, &env.home_dir)?;
                        if current.as_deref() != Some(expected_bytes.as_slice()) {
                            return Err(KithError::OwnershipConflict {
                                path,
                                reason: "target file changed on disk during uninstall; rerun `kith uninstall`".into(),
                            });
                        }
                        assert_safe_target(&path, &env.home_dir)?;
                        atomic_write(&path, new_content.as_bytes(), 0o600)?;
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
                }) = asset.file
                {
                    let current = read_regular_optional(&path, &env.data_dir)?;
                    if current.as_deref() != Some(expected_bytes.as_slice()) {
                        return Err(KithError::OwnershipConflict {
                            path,
                            reason: "installed module asset changed on disk during uninstall; rerun `kith uninstall`".into(),
                        });
                    }
                    assert_safe_target(&path, &env.data_dir)?;
                    std::fs::remove_file(&path).map_err(|e| KithError::io(&path, e))?;
                    prune_empty_parents(&path, &modules_root);
                }
                receipts.assets.remove(&asset.key);
                receipts.save(&env.receipts_path())?;
            }
        }

        Ok(items)
    };

    if apply {
        with_writer_lock(&env.lock_path(), &env.data_dir, run)
    } else {
        run()
    }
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

    let mut out = format!("--- {old_label}\n+++ {new_label}\n");
    if old_lines
        .len()
        .checked_mul(new_lines.len())
        .is_none_or(|p| p > 250_000)
    {
        // Fallback for unusually large blocks to keep diff computation fast and bounded.
        for l in &old_lines {
            out.push_str(&format!("-{l}\n"));
        }
        for l in &new_lines {
            out.push_str(&format!("+{l}\n"));
        }
        return out;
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
        out.push_str(&format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@\n"
        ));
        for e in &edits[start..end] {
            match e {
                Edit::Equal(l) => out.push_str(&format!(" {l}\n")),
                Edit::Delete(l) => out.push_str(&format!("-{l}\n")),
                Edit::Insert(l) => out.push_str(&format!("+{l}\n")),
            }
        }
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
