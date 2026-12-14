use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::config::{ANTIGRAVITY_RULE_BYTE_LIMIT, LoadedConfig, RuntimeKind};
use crate::env::KithEnv;
use crate::error::{KithError, Result};
use crate::fs_safe::{
    assert_safe_target, atomic_write, read_regular_optional, save_first_touch_backup,
    with_writer_lock,
};
use crate::markers::{RemoveOutcome, SpliceAction, extract_block, remove_block, splice_block};
use crate::receipts::{ProfileReceipt, ReceiptStore, TargetReceipt};
use crate::render::{RenderedBundle, normalize_newlines, sha256_hex};
use crate::t3::{BridgeAction, link_antigravity_bridges};
use crate::targets::TargetPlan;

#[derive(Debug, Clone)]
pub struct PlannedTargetWrite {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub action: SpliceAction,
    pub original_bytes: Option<Vec<u8>>,
    pub new_content: String,
    pub preserved_user_lines: usize,
    pub total_bytes: usize,
    pub needs_first_touch_backup: bool,
}

#[derive(Debug, Clone)]
pub struct PlannedProfileWrite {
    pub id: String,
    pub install_path: PathBuf,
    pub content: String,
    pub sha256: String,
    pub original_bytes: Option<Vec<u8>>,
    pub changed: bool,
}

#[derive(Debug, Clone)]
pub struct PlannedProfileRemoval {
    pub id: String,
    pub install_path: PathBuf,
    pub expected_bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct InstallPlan {
    pub layer_labels: Vec<String>,
    pub targets: Vec<PlannedTargetWrite>,
    pub profiles: Vec<PlannedProfileWrite>,
    pub profile_removals: Vec<PlannedProfileRemoval>,
    pub bridge_actions: Vec<BridgeAction>,
    pub block_sha256: String,
    pub input_sha256: String,
}

#[derive(Debug, Clone)]
pub struct UninstallItem {
    pub path: PathBuf,
    pub description: String,
    pub preserved_user_lines: usize,
}

impl InstallPlan {
    pub fn has_changes(&self) -> bool {
        self.targets
            .iter()
            .any(|t| t.action != SpliceAction::Unchanged)
            || self.profiles.iter().any(|p| p.changed)
            || !self.profile_removals.is_empty()
            || self
                .bridge_actions
                .iter()
                .any(|b| b.outcome == crate::t3::BridgeActionOutcome::WouldLink)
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
        if self.layer_labels.len() > 1 {
            out.push_str(
                "  note: all contributing layers (including overlays) merge into every target instruction file below.\n",
            );
        }

        out.push_str("\n  runtime instruction files:\n");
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

        out.push_str("\n  on-demand profiles:\n");
        if self.profiles.is_empty() && self.profile_removals.is_empty() {
            out.push_str("    (none)\n");
        } else {
            for p in &self.profiles {
                let verb = if p.changed {
                    if p.original_bytes.is_some() {
                        "update"
                    } else {
                        "create"
                    }
                } else {
                    "unchanged"
                };
                out.push_str(&format!(
                    "    - [{}] {} -> {}\n",
                    verb,
                    p.id,
                    p.install_path.display()
                ));
            }
            for rem in &self.profile_removals {
                out.push_str(&format!(
                    "    - [remove retired] {} ({})\n",
                    rem.id,
                    rem.install_path.display()
                ));
            }
        }

        if !self.bridge_actions.is_empty() {
            out.push_str("\n  T3 Antigravity bridge links:\n");
            for b in &self.bridge_actions {
                out.push_str(&format!(
                    "    - [{:?}] {} -> {}\n",
                    b.outcome,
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
) -> Result<InstallPlan> {
    let receipts = ReceiptStore::load(&env.receipts_path())?;
    let mut planned_targets = Vec::new();

    for target in &target_plan.targets {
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
            &bundle.managed_block,
            &target.instruction_path,
        )?;

        let key = ReceiptStore::target_key(&target.instruction_path);
        let existing_receipt = receipts.targets.get(&key);

        // Fail closed on unmanaged or externally tampered `kith` blocks unless `--adopt`.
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
            preserved_user_lines: outcome.preserved_user_lines,
            total_bytes,
            needs_first_touch_backup,
        });
    }

    // Plan profile writes under `~/.local/share/kith/profiles/`.
    let mut planned_profiles = Vec::new();
    let mut active_profile_ids = BTreeSet::new();
    for profile in &bundle.profiles {
        active_profile_ids.insert(profile.id.clone());
        let original_bytes = read_regular_optional(&profile.install_path, &env.data_dir)?;
        if let Some(ref bytes) = original_bytes {
            let on_disk_sha =
                sha256_hex(normalize_newlines(&String::from_utf8_lossy(bytes)).as_bytes());
            if let Some(rec) = receipts.profiles.get(&profile.id)
                && rec.sha256 != on_disk_sha
                && !adopt
            {
                return Err(KithError::OwnershipConflict {
                    path: profile.install_path.clone(),
                    reason: "installed profile was modified externally; pass --adopt to overwrite"
                        .into(),
                });
            }
        }
        let changed = original_bytes
            .as_deref()
            .map(|b| b != profile.content.as_bytes())
            .unwrap_or(true);
        planned_profiles.push(PlannedProfileWrite {
            id: profile.id.clone(),
            install_path: profile.install_path.clone(),
            content: profile.content.clone(),
            sha256: profile.sha256.clone(),
            original_bytes,
            changed,
        });
    }

    // Plan cleanup of previously owned profiles that were removed from config.
    let mut profile_removals = Vec::new();
    for (id, rec) in &receipts.profiles {
        if active_profile_ids.contains(id) {
            continue;
        }
        if let Some(bytes) = read_regular_optional(&rec.install_path, &env.data_dir)? {
            let on_disk_sha =
                sha256_hex(normalize_newlines(&String::from_utf8_lossy(&bytes)).as_bytes());
            if on_disk_sha != rec.sha256 && !adopt {
                return Err(KithError::OwnershipConflict {
                    path: rec.install_path.clone(),
                    reason:
                        "retired profile was edited externally; refusing to delete without --adopt"
                            .into(),
                });
            }
            profile_removals.push(PlannedProfileRemoval {
                id: id.clone(),
                install_path: rec.install_path.clone(),
                expected_bytes: bytes,
            });
        }
    }

    let bridge_actions = if loaded.manifest.t3.link_antigravity {
        link_antigravity_bridges(env, &loaded.effective_t3_state_dir, false)?
    } else {
        Vec::new()
    };

    Ok(InstallPlan {
        layer_labels: bundle.layer_labels.clone(),
        targets: planned_targets,
        profiles: planned_profiles,
        profile_removals,
        bridge_actions,
        block_sha256: bundle.block_sha256.clone(),
        input_sha256: bundle.input_sha256.clone(),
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
        for p in &plan.profiles {
            let current = read_regular_optional(&p.install_path, &env.data_dir)?;
            if current != p.original_bytes {
                return Err(KithError::OwnershipConflict {
                    path: p.install_path.clone(),
                    reason: "profile destination changed during apply; rerun `kith install`".into(),
                });
            }
        }

        // Write profiles first so pointers inside runtime instruction files resolve immediately.
        for p in &plan.profiles {
            if p.changed {
                assert_safe_target(&p.install_path, &env.data_dir)?;
                atomic_write(&p.install_path, p.content.as_bytes(), 0o600)?;
            }
            receipts.profiles.insert(
                p.id.clone(),
                ProfileReceipt {
                    install_path: p.install_path.clone(),
                    sha256: p.sha256.clone(),
                },
            );
        }

        // Remove retired owned profiles.
        for rem in &plan.profile_removals {
            let current = read_regular_optional(&rem.install_path, &env.data_dir)?;
            if current.as_deref() == Some(rem.expected_bytes.as_slice()) {
                std::fs::remove_file(&rem.install_path)
                    .map_err(|e| KithError::io(&rem.install_path, e))?;
            }
            receipts.profiles.remove(&rem.id);
        }

        // Write runtime instruction files atomically with first-touch backups.
        for t in &plan.targets {
            let key = ReceiptStore::target_key(&t.path);
            let mut backup_path = receipts
                .targets
                .get(&key)
                .and_then(|r| r.first_touch_backup.clone());

            if t.action != SpliceAction::Unchanged {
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
                    block_sha256: plan.block_sha256.clone(),
                    input_sha256: plan.input_sha256.clone(),
                    first_touch_backup: backup_path,
                },
            );
        }

        receipts.input_sha256 = plan.input_sha256.clone();
        receipts.block_sha256 = plan.block_sha256.clone();
        receipts.save(&env.receipts_path())?;

        if loaded.manifest.t3.link_antigravity {
            plan.bridge_actions =
                link_antigravity_bridges(env, &loaded.effective_t3_state_dir, true)?;
        }

        Ok(plan)
    })
}

pub fn uninstall(env: &KithEnv, apply: bool, force: bool) -> Result<Vec<UninstallItem>> {
    let run = || -> Result<Vec<UninstallItem>> {
        let mut receipts = ReceiptStore::load(&env.receipts_path())?;
        let mut items = Vec::new();
        let mut keys_to_remove = Vec::new();
        let mut profiles_to_remove = Vec::new();

        for (key, rec) in &receipts.targets {
            let path = PathBuf::from(key);
            let Some(bytes) = read_regular_optional(&path, &env.home_dir)? else {
                keys_to_remove.push(key.clone());
                continue;
            };
            let text = String::from_utf8(bytes).map_err(|_| {
                KithError::Config(format!("file is not valid UTF-8: {}", path.display()))
            })?;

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
                        if apply {
                            std::fs::remove_file(&path).map_err(|e| KithError::io(&path, e))?;
                        }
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
                        if apply {
                            atomic_write(&path, new_content.as_bytes(), 0o600)?;
                        }
                    }
                }
            }
            keys_to_remove.push(key.clone());
        }

        for (id, rec) in &receipts.profiles {
            if let Some(bytes) = read_regular_optional(&rec.install_path, &env.data_dir)? {
                let on_disk_sha =
                    sha256_hex(normalize_newlines(&String::from_utf8_lossy(&bytes)).as_bytes());
                if on_disk_sha != rec.sha256 && !force {
                    return Err(KithError::OwnershipConflict {
                        path: rec.install_path.clone(),
                        reason: "installed profile was edited externally; refusing to remove without --force".into(),
                    });
                }
                items.push(UninstallItem {
                    path: rec.install_path.clone(),
                    description: format!("remove installed profile '{id}'"),
                    preserved_user_lines: 0,
                });
                if apply {
                    std::fs::remove_file(&rec.install_path)
                        .map_err(|e| KithError::io(&rec.install_path, e))?;
                }
            }
            profiles_to_remove.push(id.clone());
        }

        if apply {
            for k in keys_to_remove {
                receipts.targets.remove(&k);
            }
            for p in profiles_to_remove {
                receipts.profiles.remove(&p);
            }
            receipts.save(&env.receipts_path())?;
        }

        Ok(items)
    };

    if apply {
        with_writer_lock(&env.lock_path(), &env.data_dir, run)
    } else {
        run()
    }
}
