use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{ANTIGRAVITY_RULE_BYTE_LIMIT, LoadedConfig, RuntimeKind};
use crate::env::KithEnv;
use crate::error::Result;
use crate::fs_safe::read_regular_optional;
use crate::install::hash_asset_bytes;
use crate::markers::extract_block;
use crate::receipts::ReceiptStore;
use crate::render::{RenderedBundle, sha256_hex};
use crate::t3::{AntigravityBridgeState, CodexShadowState};
use crate::targets::{CustomHomeWarning, TargetPlan};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetHealth {
    Ok,
    Outdated,
    Tampered,
    Missing,
    Conflict,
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
    pub ok: bool,
    pub input_sha256: String,
    pub block_sha256: String,
    pub targets: Vec<TargetDoctorRow>,
    pub assets: Vec<AssetDoctorRow>,
    pub t3_antigravity_homes_total: usize,
    pub t3_antigravity_homes_linked: usize,
    pub t3_findings: Vec<String>,
    pub custom_home_warnings: Vec<CustomHomeWarning>,
}

impl DoctorReport {
    pub fn format_human(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "kith doctor: {}\n",
            if self.ok {
                "OK"
            } else {
                "DRIFT / FINDINGS DETECTED"
            }
        ));
        out.push_str(&format!("  source input_sha256: {}\n", self.input_sha256));
        out.push_str(&format!("  default block_sha256: {}\n", self.block_sha256));

        out.push_str("\n  runtimes:\n");
        for row in &self.targets {
            let status = health_label(&row.health);
            let bytes = row
                .total_bytes
                .map(|b| format!("{b} B"))
                .unwrap_or_else(|| "-".into());
            let probe = match row.probe_binary_found {
                Some(true) => " [cli: found]",
                Some(false) => " [cli: MISSING on PATH]",
                None => "",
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

        if !self.assets.is_empty() {
            out.push_str("\n  installed modules & references:\n");
            for a in &self.assets {
                let bin_tag = if a.is_binary { " [binary]" } else { "" };
                out.push_str(&format!(
                    "    - {:<28} {:<9} {}{}\n",
                    a.key,
                    health_label(&a.health),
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
            out.push_str("\n  T3 custom-home warnings (not managed automatically):\n");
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

fn health_label(h: &TargetHealth) -> &'static str {
    match h {
        TargetHealth::Ok => "ok",
        TargetHealth::Outdated => "outdated",
        TargetHealth::Tampered => "tampered",
        TargetHealth::Missing => "missing",
        TargetHealth::Conflict => "conflict",
    }
}

pub fn run_doctor(
    env: &KithEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
    probe: bool,
) -> Result<DoctorReport> {
    let receipts = ReceiptStore::load(&env.receipts_path())?;
    let mut target_rows = Vec::new();
    let mut overall_ok = true;

    for target in &target_plan.targets {
        let mut findings = Vec::new();
        let mut total_bytes = None;
        let key = ReceiptStore::target_key(&target.instruction_path);
        let receipt = receipts.targets.get(&key);

        let health = match read_regular_optional(&target.instruction_path, &env.home_dir) {
            Err(err) => {
                findings.push(err.to_string());
                TargetHealth::Conflict
            }
            Ok(None) => {
                findings.push("instruction file is absent; run `kith install --apply`".into());
                TargetHealth::Missing
            }
            Ok(Some(bytes)) => {
                total_bytes = Some(bytes.len());
                if target.runtime == RuntimeKind::Antigravity
                    && bytes.len() > ANTIGRAVITY_RULE_BYTE_LIMIT
                {
                    findings.push(format!(
                        "Antigravity truncates rule files above {ANTIGRAVITY_RULE_BYTE_LIMIT} bytes (currently {} bytes)",
                        bytes.len()
                    ));
                }

                match String::from_utf8(bytes) {
                    Err(_) => {
                        findings.push("instruction file is not valid UTF-8".into());
                        TargetHealth::Conflict
                    }
                    Ok(text) => match extract_block(&text, &target.instruction_path) {
                        Err(err) => {
                            findings.push(err.to_string());
                            TargetHealth::Conflict
                        }
                        Ok(None) => {
                            findings.push(
                                "kith managed block is absent; run `kith install --apply`".into(),
                            );
                            TargetHealth::Missing
                        }
                        Ok(Some((_, _, block))) => {
                            let on_disk_sha = sha256_hex(block.as_bytes());
                            match receipt {
                                None => {
                                    findings.push(
                                        "managed block exists on disk with no kith receipt; run `kith install --adopt --apply` if intentional".into(),
                                    );
                                    TargetHealth::Conflict
                                }
                                Some(rec) if on_disk_sha != rec.block_sha256 => {
                                    findings.push(
                                        "managed block was modified externally since last install (tampered)".into(),
                                    );
                                    TargetHealth::Tampered
                                }
                                Some(rec)
                                    if rec.block_sha256
                                        != bundle.block_for(target.runtime).sha256
                                        || rec.input_sha256 != bundle.input_sha256 =>
                                {
                                    findings.push(
                                        "config or overlay changed since last install; run `kith install --apply`".into(),
                                    );
                                    TargetHealth::Outdated
                                }
                                Some(_) => TargetHealth::Ok,
                            }
                        }
                    },
                }
            }
        };

        if target.runtime == RuntimeKind::Codex {
            let override_path = target.config_home.join("AGENTS.override.md");
            if let Ok(meta) = std::fs::symlink_metadata(&override_path)
                && meta.is_file()
                && meta.len() > 0
            {
                findings.push(format!(
                    "global override {} shadows AGENTS.md",
                    override_path.display()
                ));
            }
        }

        let probe_binary_found = if probe {
            let found = binary_on_path(target.runtime.probe_binary());
            if !found {
                findings.push(format!(
                    "runtime executable '{}' not found on PATH",
                    target.runtime.probe_binary()
                ));
            }
            Some(found)
        } else {
            None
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
        });
    }

    // Verify all installed module bodies & reference assets (text and binary blobs).
    let mut asset_rows = Vec::new();
    for m in &bundle.modules {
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
        }
        asset_rows.push(row);

        for r in &m.references {
            let key = format!("{}/references/{}", m.id, r.rel_path);
            let row = check_asset(env, &receipts, key, &r.install_path, &r.sha256, r.is_binary);
            if row.health != TargetHealth::Ok {
                overall_ok = false;
            }
            asset_rows.push(row);
        }
    }

    let mut t3_findings = Vec::new();
    let mut ag_total = 0usize;
    let mut ag_linked = 0usize;
    let ag_enabled = loaded.manifest.runtimes.contains(&RuntimeKind::Antigravity);

    if let Some(ref t3) = target_plan.t3 {
        for note in &t3.notes {
            t3_findings.push(note.clone());
        }
        ag_total = t3.antigravity_homes.len();
        for home in &t3.antigravity_homes {
            match &home.state {
                AntigravityBridgeState::Linked => ag_linked += 1,
                AntigravityBridgeState::Missing => {
                    if ag_enabled {
                        t3_findings.push(format!(
                            "T3 Antigravity home {} does not link shared AGENTS.md (fix: `kith t3 link-antigravity --apply`)",
                            home.agents_link_path.display()
                        ));
                        overall_ok = false;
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
                    }
                }
                AntigravityBridgeState::Unreadable { error } => {
                    t3_findings.push(format!(
                        "Cannot inspect T3 Antigravity home {}: {error}",
                        home.agents_link_path.display()
                    ));
                    overall_ok = false;
                }
            }
        }

        for shadow in &t3.codex_shadows {
            if shadow.state == CodexShadowState::RegularFileConflict {
                t3_findings.push(format!(
                    "T3 Codex shadow {} has a regular AGENTS.md file (conflicts with T3 shadow symlink contract)",
                    shadow.agents_path.display()
                ));
                overall_ok = false;
            }
        }
    }

    Ok(DoctorReport {
        ok: overall_ok,
        input_sha256: bundle.input_sha256.clone(),
        block_sha256: bundle.block_sha256.clone(),
        targets: target_rows,
        assets: asset_rows,
        t3_antigravity_homes_total: ag_total,
        t3_antigravity_homes_linked: ag_linked,
        t3_findings,
        custom_home_warnings: target_plan.custom_home_warnings.clone(),
    })
}

fn check_asset(
    env: &KithEnv,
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
            findings.push("installed asset missing; run `kith install --apply`".into());
            TargetHealth::Missing
        }
        Ok(Some(bytes)) => {
            let on_disk_sha = hash_asset_bytes(&bytes, is_binary);
            match rec {
                None => {
                    findings.push("installed asset has no receipt".into());
                    TargetHealth::Conflict
                }
                Some(r) if on_disk_sha != r.sha256 => {
                    findings.push("installed asset was edited externally".into());
                    TargetHealth::Tampered
                }
                Some(r) if r.sha256 != expected_sha => {
                    findings.push(
                        "source asset changed since last install; run `kith install --apply`"
                            .into(),
                    );
                    TargetHealth::Outdated
                }
                Some(_) => TargetHealth::Ok,
            }
        }
    };
    AssetDoctorRow {
        key,
        path: install_path.to_path_buf(),
        health,
        is_binary,
        findings,
    }
}

fn binary_on_path(binary: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        if candidate_executable(&dir, binary) {
            return true;
        }
    }
    false
}

fn candidate_executable(dir: &Path, binary: &str) -> bool {
    #[cfg(windows)]
    {
        for ext in ["", ".exe", ".cmd", ".bat"] {
            let candidate = dir.join(format!("{binary}{ext}"));
            if candidate.is_file() {
                return true;
            }
        }
        false
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let candidate = dir.join(binary);
        if let Ok(meta) = std::fs::metadata(&candidate) {
            return meta.is_file() && (meta.permissions().mode() & 0o111 != 0);
        }
        false
    }
}
