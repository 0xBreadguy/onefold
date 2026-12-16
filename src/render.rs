use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::config::{
    ANTIGRAVITY_RULE_BYTE_LIMIT, LoadedConfig, OPENCODE_RULE_BYTE_LIMIT, RuntimeKind,
    validate_module_id, validate_portable_path_component,
};
use crate::env::OnefoldEnv;
use crate::error::{OnefoldError, Result};
use crate::frontmatter::parse_module_markdown;
use crate::fs_safe::{
    MAX_CONFIG_FILE_BYTES, read_bounded_bytes, read_bounded_string, read_regular_optional,
};
use crate::markers::{extract_block, is_only_canonical_preamble, splice_block_with_preamble};
use crate::targets::{SkippedRuntime, TargetPlan};

pub const MARKER_BEGIN: &str = "<!-- onefold:begin -->";
pub const MARKER_END: &str = "<!-- onefold:end -->";
const MAX_REF_DEPTH: usize = 16;
const MAX_REF_FILES: usize = 256;
const MAX_REF_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_REF_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct CoreFragment {
    pub layer_label: String,
    pub source_path: PathBuf,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedReference {
    /// Relative path inside `references/` using forward slashes for deterministic receipts.
    pub rel_path: String,
    pub source_path: PathBuf,
    pub install_path: PathBuf,
    pub raw_bytes: Vec<u8>,
    pub sha256: String,
    pub is_binary: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedModule {
    pub id: String,
    pub layer_label: String,
    pub source_path: PathBuf,
    pub install_path: PathBuf,
    pub references_install_dir: Option<PathBuf>,
    pub when: String,
    pub inline: Option<String>,
    pub runtimes: Option<Vec<RuntimeKind>>,
    pub raw_content: String,
    pub body: String,
    pub sha256: String,
    pub references: Vec<ResolvedReference>,
}

impl ResolvedModule {
    pub fn applies_to(&self, runtime: RuntimeKind) -> bool {
        match &self.runtimes {
            None => true,
            Some(list) => list.contains(&runtime),
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderedBlock {
    pub content: String,
    pub sha256: String,
    pub core_bytes: usize,
    pub index_bytes: usize,
    pub included_modules: Vec<String>,
    pub excluded_modules: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuntimeBudgetRow {
    pub runtime: RuntimeKind,
    pub target_path: PathBuf,
    pub core_bytes: usize,
    pub index_bytes: usize,
    pub managed_block_bytes: usize,
    pub existing_user_bytes: usize,
    pub total_projected_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antigravity_headroom: Option<isize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opencode_headroom: Option<isize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measurement_error: Option<String>,
    pub included_modules: Vec<String>,
    pub excluded_modules: Vec<String>,
    pub block_sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CoreFragmentView {
    pub layer: String,
    pub source_path: PathBuf,
    pub bytes: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReferenceView {
    pub rel_path: String,
    pub source_path: PathBuf,
    pub install_path: PathBuf,
    pub bytes: usize,
    pub is_binary: bool,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModuleView {
    pub id: String,
    pub layer: String,
    pub source_path: PathBuf,
    pub install_path: PathBuf,
    pub when: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtimes: Option<Vec<RuntimeKind>>,
    pub body_bytes: usize,
    pub sha256: String,
    pub references: Vec<ReferenceView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExplainBudgetView {
    pub runtime: RuntimeKind,
    pub active_on_host: bool,
    pub target_path: PathBuf,
    pub core_bytes: usize,
    pub index_bytes: usize,
    pub managed_block_bytes: usize,
    pub existing_user_bytes: usize,
    pub total_projected_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antigravity_headroom: Option<isize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opencode_headroom: Option<isize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measurement_error: Option<String>,
    pub included_modules: Vec<String>,
    pub excluded_modules: Vec<String>,
    pub block_sha256: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExplainReport {
    pub report_schema: u32,
    pub command: String,
    pub mode: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    pub config_dir: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_config_path: Option<PathBuf>,
    pub base_input_sha256: String,
    pub input_sha256: String,
    pub layers: Vec<LayerDigest>,
    pub core_fragments: Vec<CoreFragmentView>,
    pub modules: Vec<ModuleView>,
    pub budgets: Vec<ExplainBudgetView>,
    pub skipped_runtimes: Vec<SkippedRuntime>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RenderBlockReport {
    pub report_schema: u32,
    pub command: String,
    pub mode: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeKind>,
    pub config_dir: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_config_path: Option<PathBuf>,
    pub base_input_sha256: String,
    pub input_sha256: String,
    pub block_sha256: String,
    pub bytes: usize,
    pub included_modules: Vec<String>,
    pub excluded_modules: Vec<String>,
    pub content: String,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LayerDigest {
    pub label: String,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct RenderedBundle {
    pub core_fragments: Vec<CoreFragment>,
    pub modules: Vec<ResolvedModule>,
    /// Default full block containing all modules (used when `--runtime` is omitted).
    pub managed_block: String,
    pub block_sha256: String,
    /// Per-runtime compiled blocks honoring each module's `runtimes:` allowlist.
    pub blocks_by_runtime: BTreeMap<RuntimeKind, RenderedBlock>,
    /// Full local input hash (manifest + optional host.toml + all layers + modules/refs).
    pub input_sha256: String,
    /// Cross-OS deterministic hash of the synced base layer only (onefold.toml + base core/modules).
    pub base_input_sha256: String,
    /// Per-layer deterministic content hashes (label -> sha256) for cross-host auditing.
    pub layers: Vec<LayerDigest>,
    pub layer_labels: Vec<String>,
    pub host_config_path: Option<PathBuf>,
    pub warnings: Vec<String>,
}

impl RenderedBundle {
    pub fn block_for(&self, runtime: RuntimeKind) -> &RenderedBlock {
        self.blocks_by_runtime
            .get(&runtime)
            .expect("enabled runtime always has a rendered block")
    }

    pub fn block_or_compile(&self, runtime: RuntimeKind) -> Result<RenderedBlock> {
        if let Some(blk) = self.blocks_by_runtime.get(&runtime) {
            return Ok(blk.clone());
        }
        let included: Vec<&ResolvedModule> = self
            .modules
            .iter()
            .filter(|m| m.applies_to(runtime))
            .collect();
        let excluded: Vec<String> = self
            .modules
            .iter()
            .filter(|m| !m.applies_to(runtime))
            .map(|m| m.id.clone())
            .collect();
        compile_block(&self.core_fragments, &included, &excluded)
    }

    pub fn budget_rows(
        &self,
        env: &OnefoldEnv,
        filter: Option<RuntimeKind>,
    ) -> Vec<RuntimeBudgetRow> {
        let mut rows = Vec::new();
        for (&rt, blk) in &self.blocks_by_runtime {
            if filter.is_some() && filter != Some(rt) {
                continue;
            }
            rows.push(self.build_budget_row(env, rt, blk));
        }
        if let Some(rt) = filter
            && rows.is_empty()
            && let Ok(blk) = self.block_or_compile(rt)
        {
            rows.push(self.build_budget_row(env, rt, &blk));
        }
        rows
    }

    fn build_budget_row(
        &self,
        env: &OnefoldEnv,
        rt: RuntimeKind,
        blk: &RenderedBlock,
    ) -> RuntimeBudgetRow {
        let target_path = rt.default_instruction_path(&env.home_dir);
        let managed_block_bytes = blk.content.len() + 1; // + trailing newline
        let measurement = measure_projected_target(rt, &target_path, &env.home_dir, &blk.content);
        let antigravity_headroom = if rt == RuntimeKind::Antigravity
            && measurement.measurement_error.is_none()
        {
            Some(ANTIGRAVITY_RULE_BYTE_LIMIT as isize - measurement.total_projected_bytes as isize)
        } else {
            None
        };
        let opencode_headroom =
            if rt == RuntimeKind::Opencode && measurement.measurement_error.is_none() {
                Some(OPENCODE_RULE_BYTE_LIMIT as isize - measurement.total_projected_bytes as isize)
            } else {
                None
            };
        RuntimeBudgetRow {
            runtime: rt,
            target_path,
            core_bytes: blk.core_bytes,
            index_bytes: blk.index_bytes,
            managed_block_bytes,
            existing_user_bytes: measurement.existing_user_bytes,
            total_projected_bytes: measurement.total_projected_bytes,
            antigravity_headroom,
            opencode_headroom,
            measurement_error: measurement.measurement_error,
            included_modules: blk.included_modules.clone(),
            excluded_modules: blk.excluded_modules.clone(),
            block_sha256: blk.sha256.clone(),
        }
    }

    pub fn explain_report(
        &self,
        env: &OnefoldEnv,
        target_plan: &TargetPlan,
        runtime_filter: Option<RuntimeKind>,
    ) -> ExplainReport {
        let active_runtimes: BTreeSet<RuntimeKind> =
            target_plan.targets.iter().map(|t| t.runtime).collect();
        let budgets = self
            .budget_rows(env, runtime_filter)
            .into_iter()
            .map(|row| ExplainBudgetView {
                active_on_host: active_runtimes.contains(&row.runtime),
                runtime: row.runtime,
                target_path: row.target_path,
                core_bytes: row.core_bytes,
                index_bytes: row.index_bytes,
                managed_block_bytes: row.managed_block_bytes,
                existing_user_bytes: row.existing_user_bytes,
                total_projected_bytes: row.total_projected_bytes,
                antigravity_headroom: row.antigravity_headroom,
                opencode_headroom: row.opencode_headroom,
                measurement_error: row.measurement_error,
                included_modules: row.included_modules,
                excluded_modules: row.excluded_modules,
                block_sha256: row.block_sha256,
            })
            .collect();

        ExplainReport {
            report_schema: 1,
            command: "render".to_string(),
            mode: "explain".to_string(),
            onefold_version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            ok: true,
            config_dir: env.config_dir.clone(),
            host_config_path: self.host_config_path.clone(),
            base_input_sha256: self.base_input_sha256.clone(),
            input_sha256: self.input_sha256.clone(),
            layers: self.layers.clone(),
            core_fragments: self
                .core_fragments
                .iter()
                .map(|f| CoreFragmentView {
                    layer: f.layer_label.clone(),
                    source_path: f.source_path.clone(),
                    bytes: f.content.len(),
                })
                .collect(),
            modules: self
                .modules
                .iter()
                .map(|m| ModuleView {
                    id: m.id.clone(),
                    layer: m.layer_label.clone(),
                    source_path: m.source_path.clone(),
                    install_path: m.install_path.clone(),
                    when: m.when.clone(),
                    inline: m.inline.clone(),
                    runtimes: m.runtimes.clone(),
                    body_bytes: m.raw_content.len(),
                    sha256: m.sha256.clone(),
                    references: m
                        .references
                        .iter()
                        .map(|r| ReferenceView {
                            rel_path: r.rel_path.clone(),
                            source_path: r.source_path.clone(),
                            install_path: r.install_path.clone(),
                            bytes: r.raw_bytes.len(),
                            is_binary: r.is_binary,
                            sha256: r.sha256.clone(),
                        })
                        .collect(),
                })
                .collect(),
            budgets,
            skipped_runtimes: target_plan.skipped.clone(),
            warnings: self.warnings.clone(),
        }
    }

    pub fn block_report(
        &self,
        env: &OnefoldEnv,
        runtime: Option<RuntimeKind>,
    ) -> RenderBlockReport {
        if let Some(rt) = runtime {
            let blk = self.block_for(rt);
            RenderBlockReport {
                report_schema: 1,
                command: "render".to_string(),
                mode: "block".to_string(),
                onefold_version: env!("CARGO_PKG_VERSION").to_string(),
                os: std::env::consts::OS.to_string(),
                ok: true,
                runtime: Some(rt),
                config_dir: env.config_dir.clone(),
                host_config_path: self.host_config_path.clone(),
                base_input_sha256: self.base_input_sha256.clone(),
                input_sha256: self.input_sha256.clone(),
                block_sha256: blk.sha256.clone(),
                bytes: blk.content.len(),
                included_modules: blk.included_modules.clone(),
                excluded_modules: blk.excluded_modules.clone(),
                content: blk.content.clone(),
                warnings: self.warnings.clone(),
            }
        } else {
            RenderBlockReport {
                report_schema: 1,
                command: "render".to_string(),
                mode: "block".to_string(),
                onefold_version: env!("CARGO_PKG_VERSION").to_string(),
                os: std::env::consts::OS.to_string(),
                ok: true,
                runtime: None,
                config_dir: env.config_dir.clone(),
                host_config_path: self.host_config_path.clone(),
                base_input_sha256: self.base_input_sha256.clone(),
                input_sha256: self.input_sha256.clone(),
                block_sha256: self.block_sha256.clone(),
                bytes: self.managed_block.len(),
                included_modules: self.modules.iter().map(|m| m.id.clone()).collect(),
                excluded_modules: Vec::new(),
                content: self.managed_block.clone(),
                warnings: self.warnings.clone(),
            }
        }
    }

    pub fn format_explain(
        &self,
        env: &OnefoldEnv,
        target_plan: &TargetPlan,
        runtime_filter: Option<RuntimeKind>,
    ) -> String {
        let mut out = String::new();
        out.push_str("onefold context budget & provenance\n");
        out.push_str(&format!("  layers: {}\n", self.layer_labels.join(" -> ")));
        if let Some(ref host_path) = self.host_config_path {
            out.push_str(&format!("  host override: {}\n", host_path.display()));
        }
        out.push_str(&format!(
            "  base_input_sha256: {}\n",
            self.base_input_sha256
        ));
        out.push_str(&format!("  input_sha256: {}\n", self.input_sha256));
        for w in &self.warnings {
            out.push_str(&format!("  warning: {w}\n"));
        }

        out.push_str("\n  always-loaded core fragments:\n");
        if self.core_fragments.is_empty() {
            out.push_str("    (none)\n");
        } else {
            for f in &self.core_fragments {
                out.push_str(&format!(
                    "    - [{}] {} ({} B)\n",
                    f.layer_label,
                    f.source_path.display(),
                    f.content.len()
                ));
            }
        }

        out.push_str("\n  on-demand modules:\n");
        if self.modules.is_empty() {
            out.push_str("    (none)\n");
        } else {
            for m in &self.modules {
                let scope = match &m.runtimes {
                    None => "all".to_string(),
                    Some(list) => list
                        .iter()
                        .map(|r| r.as_str())
                        .collect::<Vec<_>>()
                        .join(","),
                };
                let inline_tag = if m.inline.is_some() { " +inline" } else { "" };
                let refs_tag = if m.references.is_empty() {
                    String::new()
                } else {
                    format!(" +{} ref(s)", m.references.len())
                };
                out.push_str(&format!(
                    "    - {} [runtimes: {}{}{}] ({})\n",
                    m.id, scope, inline_tag, refs_tag, m.layer_label
                ));
                out.push_str(&format!("        when: {}\n", m.when));
                if let Some(ref axiom) = m.inline {
                    out.push_str(&format!("        inline: {axiom}\n"));
                }
                out.push_str(&format!(
                    "        installed: {} ({} B)\n",
                    m.install_path.display(),
                    m.raw_content.len()
                ));
            }
        }

        out.push_str("\n  per-runtime context budget:\n");
        let active_runtimes: BTreeSet<RuntimeKind> =
            target_plan.targets.iter().map(|t| t.runtime).collect();
        for row in self.budget_rows(env, runtime_filter) {
            let skipped_tag = if active_runtimes.contains(&row.runtime) {
                ""
            } else {
                " [skipped on this host]"
            };
            let cap_str = match row.antigravity_headroom {
                Some(rem) if rem >= 0 => format!(
                    " | Antigravity cap: {} / {} B ({rem} B remaining)",
                    row.total_projected_bytes, ANTIGRAVITY_RULE_BYTE_LIMIT
                ),
                Some(rem) => format!(
                    " | EXCEEDS Antigravity 24 KB cap by {} B!",
                    rem.unsigned_abs()
                ),
                None => match row.opencode_headroom {
                    Some(rem) if rem < 0 => format!(
                        " | EXCEEDS OpenCode 512 KiB cap by {} B!",
                        rem.unsigned_abs()
                    ),
                    _ => String::new(),
                },
            };
            out.push_str(&format!(
                "    - {:<12} core={} B + index={} B + unmanaged={} B => total={} B{}{}\n",
                row.runtime.as_str(),
                row.core_bytes,
                row.index_bytes,
                row.existing_user_bytes,
                row.total_projected_bytes,
                cap_str,
                skipped_tag
            ));
            if let Some(ref err) = row.measurement_error {
                out.push_str(&format!(
                    "        ! existing target could not be measured accurately: {err}\n"
                ));
            }
            if !row.excluded_modules.is_empty() {
                out.push_str(&format!(
                    "        excluded by runtime scope: {}\n",
                    row.excluded_modules.join(", ")
                ));
            }
        }

        out
    }
}

pub fn render_bundle(env: &OnefoldEnv, loaded: &LoadedConfig) -> Result<RenderedBundle> {
    let mut layers: Vec<(String, PathBuf, bool)> =
        vec![("base".to_string(), loaded.base_dir.clone(), false)];
    for ov in &loaded.overlays {
        layers.push((
            format!("overlay:{}", ov.label),
            ov.path.clone(),
            ov.allow_override,
        ));
    }

    let mut core_fragments = Vec::new();
    let mut module_map: BTreeMap<String, ResolvedModule> = BTreeMap::new();
    let mut folded_module_ids: BTreeMap<String, String> = BTreeMap::new();
    let mut input_hasher = Sha256::new();
    let mut warnings = loaded.warnings.clone();

    let manifest_bytes = read_bounded_bytes(&loaded.manifest_path, MAX_CONFIG_FILE_BYTES)?;
    let normalized_manifest = normalize_newlines_bytes(&manifest_bytes);
    input_hasher.update(b"manifest\0");
    input_hasher.update(normalized_manifest.as_bytes());
    input_hasher.update(b"\0");

    if let Some(ref host_raw) = loaded.host_config_raw {
        input_hasher.update(b"host_config\0");
        input_hasher.update(normalize_newlines_bytes(host_raw).as_bytes());
        input_hasher.update(b"\0");
    }

    let modules_install_root = env.modules_install_dir();
    let mut layer_labels = Vec::with_capacity(layers.len());
    let mut layer_digests = Vec::with_capacity(layers.len());

    for (idx, (label, root, allow_override)) in layers.iter().enumerate() {
        layer_labels.push(label.clone());
        input_hasher.update(b"layer\0");
        input_hasher.update(label.as_bytes());
        input_hasher.update(b"\0");

        let mut layer_hasher = Sha256::new();
        if idx == 0 {
            layer_hasher.update(b"manifest\0");
            layer_hasher.update(normalized_manifest.as_bytes());
            layer_hasher.update(b"\0");
        }

        if let Some(frag) = read_optional_core(root, label)? {
            input_hasher.update(b"core\0");
            input_hasher.update(frag.content.as_bytes());
            input_hasher.update(b"\0");

            layer_hasher.update(b"core\0");
            layer_hasher.update(frag.content.as_bytes());
            layer_hasher.update(b"\0");

            core_fragments.push(frag);
        }

        let layer_modules =
            collect_layer_modules(root, label, &modules_install_root, &mut warnings)?;
        for module in layer_modules {
            layer_hasher.update(b"module\0");
            layer_hasher.update(module.id.as_bytes());
            layer_hasher.update(b"\0");
            layer_hasher.update(module.sha256.as_bytes());
            layer_hasher.update(b"\0");
            for r in &module.references {
                layer_hasher.update(b"ref\0");
                layer_hasher.update(r.rel_path.as_bytes());
                layer_hasher.update(b"\0");
                layer_hasher.update(r.sha256.as_bytes());
                layer_hasher.update(b"\0");
            }

            let folded = module.id.to_ascii_lowercase();
            if let Some(prev_id) = folded_module_ids.get(&folded)
                && prev_id != &module.id
            {
                let prev = &module_map[prev_id];
                return Err(OnefoldError::Overlay(format!(
                    "case-colliding module '{}' in layer '{}' ({}) conflicts with '{}' in layer '{}' ({}); use matching casing so installs stay portable across macOS and Windows",
                    module.id,
                    label,
                    module.source_path.display(),
                    prev.id,
                    prev.layer_label,
                    prev.source_path.display()
                )));
            }

            if let Some(existing) = module_map.get(&module.id)
                && !*allow_override
            {
                return Err(OnefoldError::Overlay(format!(
                    "duplicate module '{}' in layer '{}' ({}) conflicts with layer '{}' ({}); set `allow_override = true` on this overlay to replace the whole module intentionally",
                    module.id,
                    label,
                    module.source_path.display(),
                    existing.layer_label,
                    existing.source_path.display()
                )));
            }
            // Whole-module replacement: replacing by id swaps both `module.md` and `references/`.
            folded_module_ids.insert(folded, module.id.clone());
            module_map.insert(module.id.clone(), module);
        }

        layer_digests.push(LayerDigest {
            label: label.clone(),
            sha256: format!("{:x}", layer_hasher.finalize()),
        });
    }

    if core_fragments.is_empty() && module_map.is_empty() {
        return Err(OnefoldError::Config(format!(
            "no content found in {} (expected core.md or modules/)",
            loaded.base_dir.display()
        )));
    }

    let modules: Vec<ResolvedModule> = module_map.into_values().collect();
    for m in &modules {
        input_hasher.update(b"module\0");
        input_hasher.update(m.id.as_bytes());
        input_hasher.update(b"\0");
        input_hasher.update(m.sha256.as_bytes());
        input_hasher.update(b"\0");
        for r in &m.references {
            input_hasher.update(b"ref\0");
            input_hasher.update(r.rel_path.as_bytes());
            input_hasher.update(b"\0");
            input_hasher.update(r.sha256.as_bytes());
            input_hasher.update(b"\0");
        }
    }

    let all_refs: Vec<&ResolvedModule> = modules.iter().collect();
    let default_compiled = compile_block(&core_fragments, &all_refs, &[])?;

    let mut render_runtimes: BTreeSet<RuntimeKind> =
        loaded.manifest.runtimes.iter().copied().collect();
    if let Some(ref host_rts) = loaded.host_runtimes_override {
        render_runtimes.extend(host_rts.iter().copied());
    }
    for extra in &loaded.host_extra_homes {
        render_runtimes.insert(extra.runtime);
    }

    let mut blocks_by_runtime = BTreeMap::new();
    for rt in render_runtimes {
        let included: Vec<&ResolvedModule> = modules.iter().filter(|m| m.applies_to(rt)).collect();
        let excluded: Vec<String> = modules
            .iter()
            .filter(|m| !m.applies_to(rt))
            .map(|m| m.id.clone())
            .collect();
        blocks_by_runtime.insert(rt, compile_block(&core_fragments, &included, &excluded)?);
    }

    let input_sha256 = format!("{:x}", input_hasher.finalize());
    let base_input_sha256 = layer_digests
        .first()
        .map(|l| l.sha256.clone())
        .unwrap_or_default();

    Ok(RenderedBundle {
        core_fragments,
        modules,
        managed_block: default_compiled.content,
        block_sha256: default_compiled.sha256,
        blocks_by_runtime,
        input_sha256,
        base_input_sha256,
        layers: layer_digests,
        layer_labels,
        host_config_path: loaded.host_config_path.clone(),
        warnings,
    })
}

fn compile_block(
    core_fragments: &[CoreFragment],
    modules: &[&ResolvedModule],
    excluded_modules: &[String],
) -> Result<RenderedBlock> {
    let mut core_parts: Vec<&str> = Vec::new();
    for frag in core_fragments {
        let trimmed = frag.content.trim();
        if !trimmed.is_empty() {
            core_parts.push(trimmed);
        }
    }
    let core_section = core_parts.join("\n\n");
    let core_bytes = core_section.len();

    let index_section = if modules.is_empty() {
        String::new()
    } else {
        let mut idx = String::from(
            "# On-demand context modules\n\nMultiple modules may apply to a single task. Load every relevant module with your file-read tool before starting:\n",
        );
        for m in modules {
            idx.push_str(&format!("\n- **{}** — *when:* {}", m.id, m.when));
            if let Some(ref axiom) = m.inline {
                idx.push_str(&format!("\n  {axiom}"));
            }
            if let Some(ref refs_dir) = m.references_install_dir
                && !m.references.is_empty()
            {
                idx.push_str(&format!(
                    "\n  *read:* `{}` (+ {} reference file(s) in `{}`)",
                    m.install_path.display(),
                    m.references.len(),
                    refs_dir.display()
                ));
            } else {
                idx.push_str(&format!("\n  *read:* `{}`", m.install_path.display()));
            }
        }
        idx
    };
    let index_bytes = index_section.len();

    let body = match (core_section.is_empty(), index_section.is_empty()) {
        (true, true) => String::new(),
        (false, true) => core_section,
        (true, false) => index_section,
        (false, false) => format!("{core_section}\n\n{index_section}"),
    };

    let content = format!("{MARKER_BEGIN}\n{body}\n{MARKER_END}");
    // Structural fail-closed guard: guarantee the compiled block itself always contains
    // exactly one valid marker pair before it can ever be rendered or installed.
    extract_block(&content, Path::new("<compiled-block>"))?;
    let sha256 = sha256_hex(content.as_bytes());

    Ok(RenderedBlock {
        content,
        sha256,
        core_bytes,
        index_bytes,
        included_modules: modules.iter().map(|m| m.id.clone()).collect(),
        excluded_modules: excluded_modules.to_vec(),
    })
}

fn read_optional_core(root: &Path, layer_label: &str) -> Result<Option<CoreFragment>> {
    let path = root.join("core.md");
    if !path.exists() {
        return Ok(None);
    }
    ensure_inside_root(&path, root)?;
    if !path.is_file() {
        return Err(OnefoldError::Config(format!(
            "expected regular file at {}",
            path.display()
        )));
    }
    let raw = read_bounded_string(&path, MAX_CONFIG_FILE_BYTES)?;
    let content = normalize_markdown(&raw);
    assert_no_conflict_markers(&content, &path)?;
    if content.contains(MARKER_BEGIN) || content.contains(MARKER_END) {
        return Err(OnefoldError::Config(format!(
            "source file {} must not contain onefold markers ({MARKER_BEGIN} / {MARKER_END})",
            path.display()
        )));
    }
    Ok(Some(CoreFragment {
        layer_label: layer_label.to_string(),
        source_path: path,
        content,
    }))
}

fn collect_layer_modules(
    root: &Path,
    layer_label: &str,
    modules_install_root: &Path,
    warnings: &mut Vec<String>,
) -> Result<Vec<ResolvedModule>> {
    let dir = root.join("modules");
    if !dir.exists() {
        return Ok(Vec::new());
    }
    ensure_inside_root(&dir, root)?;
    if !dir.is_dir() {
        return Err(OnefoldError::Config(format!(
            "expected directory at {}",
            dir.display()
        )));
    }

    let mut entries = Vec::new();
    for entry in std::fs::read_dir(&dir).map_err(|e| OnefoldError::io(&dir, e))? {
        let entry = entry.map_err(|e| OnefoldError::io(&dir, e))?;
        entries.push(entry.path());
    }
    entries.sort();

    let mut seen_ids: BTreeMap<String, (String, PathBuf)> = BTreeMap::new();
    let mut out = Vec::new();

    for path in entries {
        ensure_inside_root(&path, root)?;
        if path.is_file() {
            if path.extension().and_then(|e| e.to_str()) != Some("md") {
                continue;
            }
            let stem = path.file_stem().and_then(|s| s.to_str()).ok_or_else(|| {
                OnefoldError::Config(format!("invalid UTF-8 filename: {}", path.display()))
            })?;
            validate_module_id(stem)?;
            let folded = stem.to_ascii_lowercase();
            if let Some((prev_id, prev_path)) =
                seen_ids.insert(folded, (stem.to_string(), path.clone()))
            {
                let kind = if prev_id == stem {
                    format!("ambiguous module '{stem}'")
                } else {
                    format!(
                        "case-colliding module '{stem}' (conflicts with '{prev_id}' on case-insensitive filesystems)"
                    )
                };
                return Err(OnefoldError::Config(format!(
                    "{kind} in {}: both {} and {} exist",
                    layer_label,
                    prev_path.display(),
                    path.display()
                )));
            }

            let raw = read_bounded_string(&path, MAX_CONFIG_FILE_BYTES)?;
            let normalized = normalize_markdown(&raw);
            assert_no_conflict_markers(&normalized, &path)?;
            let parsed = parse_module_markdown(&normalized, &path)?;
            assert_no_onefold_markers(&parsed.frontmatter.when, &path, "frontmatter `when`")?;
            if let Some(ref axiom) = parsed.frontmatter.inline {
                assert_no_onefold_markers(axiom, &path, "frontmatter `inline`")?;
            }
            warnings.extend(parsed.warnings);
            let install_path = modules_install_root.join(format!("{stem}.md"));
            let sha256 = sha256_hex(normalized.as_bytes());

            out.push(ResolvedModule {
                id: stem.to_string(),
                layer_label: layer_label.to_string(),
                source_path: path,
                install_path,
                references_install_dir: None,
                when: parsed.frontmatter.when,
                inline: parsed.frontmatter.inline,
                runtimes: parsed.frontmatter.runtimes,
                raw_content: normalized,
                body: parsed.body,
                sha256,
                references: Vec::new(),
            });
        } else if path.is_dir() {
            let id = path.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
                OnefoldError::Config(format!("invalid UTF-8 folder name: {}", path.display()))
            })?;
            validate_module_id(id)?;
            let folded = id.to_ascii_lowercase();
            if let Some((prev_id, prev_path)) =
                seen_ids.insert(folded, (id.to_string(), path.clone()))
            {
                let kind = if prev_id == id {
                    format!("ambiguous module '{id}'")
                } else {
                    format!(
                        "case-colliding module '{id}' (conflicts with '{prev_id}' on case-insensitive filesystems)"
                    )
                };
                return Err(OnefoldError::Config(format!(
                    "{kind} in {}: both {} and {} exist",
                    layer_label,
                    prev_path.display(),
                    path.display()
                )));
            }

            let module_file = path.join("module.md");
            if !module_file.is_file() {
                return Err(OnefoldError::Config(format!(
                    "folder module '{}' is missing {}",
                    id,
                    module_file.display()
                )));
            }
            ensure_inside_root(&module_file, root)?;

            let raw = read_bounded_string(&module_file, MAX_CONFIG_FILE_BYTES)?;
            let normalized = normalize_markdown(&raw);
            assert_no_conflict_markers(&normalized, &module_file)?;
            let parsed = parse_module_markdown(&normalized, &module_file)?;
            assert_no_onefold_markers(
                &parsed.frontmatter.when,
                &module_file,
                "frontmatter `when`",
            )?;
            if let Some(ref axiom) = parsed.frontmatter.inline {
                assert_no_onefold_markers(axiom, &module_file, "frontmatter `inline`")?;
            }
            warnings.extend(parsed.warnings);
            let module_install_dir = modules_install_root.join(id);
            let install_path = module_install_dir.join("module.md");
            let sha256 = sha256_hex(normalized.as_bytes());

            let refs_src_dir = path.join("references");
            let refs_install_dir = module_install_dir.join("references");
            let references = if refs_src_dir.exists() {
                ensure_inside_root(&refs_src_dir, root)?;
                if !refs_src_dir.is_dir() {
                    return Err(OnefoldError::Config(format!(
                        "expected directory at {}",
                        refs_src_dir.display()
                    )));
                }
                let mut ref_limits = ReferenceWalkState::new(&refs_src_dir)?;
                collect_references(
                    &refs_src_dir,
                    &refs_src_dir,
                    root,
                    &refs_install_dir,
                    0,
                    &mut ref_limits,
                )?
            } else {
                Vec::new()
            };

            out.push(ResolvedModule {
                id: id.to_string(),
                layer_label: layer_label.to_string(),
                source_path: module_file,
                install_path,
                references_install_dir: if references.is_empty() {
                    None
                } else {
                    Some(refs_install_dir)
                },
                when: parsed.frontmatter.when,
                inline: parsed.frontmatter.inline,
                runtimes: parsed.frontmatter.runtimes,
                raw_content: normalized,
                body: parsed.body,
                sha256,
                references,
            });
        }
    }

    Ok(out)
}

struct ReferenceWalkState {
    visited_dirs: BTreeSet<PathBuf>,
    seen_rel_paths_folded: BTreeMap<String, String>,
    file_count: usize,
    total_bytes: u64,
}

impl ReferenceWalkState {
    fn new(root_dir: &Path) -> Result<Self> {
        let mut visited_dirs = BTreeSet::new();
        let canon = root_dir
            .canonicalize()
            .map_err(|e| OnefoldError::io(root_dir, e))?;
        visited_dirs.insert(canon);
        Ok(Self {
            visited_dirs,
            seen_rel_paths_folded: BTreeMap::new(),
            file_count: 0,
            total_bytes: 0,
        })
    }
}

/// Recursively collect reference assets (text or binary screenshots), hashing
/// non-UTF-8 assets as raw opaque byte blobs, with bounded depth/count/size
/// and strict UTF-8 relative path validation.
fn collect_references(
    base_refs_dir: &Path,
    current_dir: &Path,
    trusted_layer_root: &Path,
    install_refs_root: &Path,
    depth: usize,
    state: &mut ReferenceWalkState,
) -> Result<Vec<ResolvedReference>> {
    if depth > MAX_REF_DEPTH {
        return Err(OnefoldError::Config(format!(
            "references directory {} exceeds maximum nesting depth ({MAX_REF_DEPTH})",
            current_dir.display()
        )));
    }
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(current_dir).map_err(|e| OnefoldError::io(current_dir, e))? {
        let entry = entry.map_err(|e| OnefoldError::io(current_dir, e))?;
        entries.push(entry.path());
    }
    entries.sort();

    let mut collected = Vec::new();
    for path in entries {
        ensure_inside_root(&path, trusted_layer_root)?;
        if path.is_dir() {
            let canon = path
                .canonicalize()
                .map_err(|e| OnefoldError::io(&path, e))?;
            if !state.visited_dirs.insert(canon) {
                return Err(OnefoldError::UnsafePath(format!(
                    "directory symlink cycle detected at {}",
                    path.display()
                )));
            }
            let mut nested = collect_references(
                base_refs_dir,
                &path,
                trusted_layer_root,
                install_refs_root,
                depth + 1,
                state,
            )?;
            collected.append(&mut nested);
        } else if path.is_file() {
            state.file_count += 1;
            if state.file_count > MAX_REF_FILES {
                return Err(OnefoldError::Config(format!(
                    "module references under {} exceed maximum file count ({MAX_REF_FILES})",
                    base_refs_dir.display()
                )));
            }
            let meta = std::fs::metadata(&path).map_err(|e| OnefoldError::io(&path, e))?;
            if meta.len() > MAX_REF_FILE_BYTES {
                return Err(OnefoldError::Config(format!(
                    "reference file {} ({} bytes) exceeds maximum single-file size ({MAX_REF_FILE_BYTES} bytes)",
                    path.display(),
                    meta.len()
                )));
            }
            state.total_bytes = state.total_bytes.saturating_add(meta.len());
            if state.total_bytes > MAX_REF_TOTAL_BYTES {
                return Err(OnefoldError::Config(format!(
                    "module references under {} exceed maximum cumulative size ({MAX_REF_TOTAL_BYTES} bytes)",
                    base_refs_dir.display()
                )));
            }

            let rel = path.strip_prefix(base_refs_dir).map_err(|_| {
                OnefoldError::UnsafePath(format!("reference escapes {}", base_refs_dir.display()))
            })?;
            let mut parts = Vec::new();
            for comp in rel.components() {
                let Some(s) = comp.as_os_str().to_str() else {
                    return Err(OnefoldError::Config(format!(
                        "reference path {} contains non-UTF-8 filename component",
                        path.display()
                    )));
                };
                validate_portable_path_component(s, "reference path component")?;
                parts.push(s.to_owned());
            }
            let rel_slash = parts.join("/");
            let rel_folded = rel_slash.to_ascii_lowercase();
            if let Some(prev) = state
                .seen_rel_paths_folded
                .insert(rel_folded, rel_slash.clone())
            {
                let msg = if prev == rel_slash {
                    format!(
                        "duplicate reference key '{rel_slash}' under {}",
                        base_refs_dir.display()
                    )
                } else {
                    format!(
                        "case-colliding reference paths '{rel_slash}' and '{prev}' under {} (not portable across macOS and Windows)",
                        base_refs_dir.display()
                    )
                };
                return Err(OnefoldError::Config(msg));
            }
            let install_path = install_refs_root.join(rel);
            let raw_bytes = read_bounded_bytes(&path, MAX_REF_FILE_BYTES)?;

            let (canonical_bytes, is_binary) = match std::str::from_utf8(&raw_bytes) {
                Ok(text) if !raw_bytes.contains(&0) => {
                    let norm = normalize_newlines(text);
                    assert_no_conflict_markers(&norm, &path)?;
                    (norm.into_bytes(), false)
                }
                _ => (raw_bytes, true),
            };
            let sha256 = sha256_hex(&canonical_bytes);

            collected.push(ResolvedReference {
                rel_path: rel_slash,
                source_path: path,
                install_path,
                raw_bytes: canonical_bytes,
                sha256,
                is_binary,
            });
        }
    }
    Ok(collected)
}

struct TargetMeasurement {
    existing_user_bytes: usize,
    total_projected_bytes: usize,
    measurement_error: Option<String>,
}

fn measure_projected_target(
    runtime: RuntimeKind,
    target_path: &Path,
    home_dir: &Path,
    compiled_block: &str,
) -> TargetMeasurement {
    let preamble = runtime.default_preamble();
    let default_created_len =
        splice_block_with_preamble(None, compiled_block, preamble, target_path)
            .map(|o| o.new_content.len())
            .unwrap_or(compiled_block.len() + 1);
    let bytes = match read_regular_optional(target_path, home_dir) {
        Ok(None) => {
            return TargetMeasurement {
                existing_user_bytes: 0,
                total_projected_bytes: default_created_len,
                measurement_error: None,
            };
        }
        Ok(Some(b)) => b,
        Err(err) => {
            return TargetMeasurement {
                existing_user_bytes: 0,
                total_projected_bytes: default_created_len,
                measurement_error: Some(err.to_string()),
            };
        }
    };
    let text = match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(_) => {
            return TargetMeasurement {
                existing_user_bytes: 0,
                total_projected_bytes: default_created_len,
                measurement_error: Some(format!(
                    "instruction file is not valid UTF-8: {}",
                    target_path.display()
                )),
            };
        }
    };
    let normalized = normalize_newlines(&text);
    let existing_user_bytes = match extract_block(&normalized, target_path) {
        Ok(Some((start, end, _))) => {
            if preamble.is_some_and(|p| {
                is_only_canonical_preamble(&normalized[..start], &normalized[end..], p)
            }) {
                0
            } else {
                let before = normalized[..start].trim_end_matches('\n');
                let after = normalized[end..]
                    .trim_start_matches('\n')
                    .trim_end_matches('\n');
                match (before.is_empty(), after.is_empty()) {
                    (true, true) => 0,
                    (false, true) => before.len(),
                    (true, false) => after.len(),
                    (false, false) => before.len() + 2 + after.len(),
                }
            }
        }
        Ok(None) => {
            let trimmed = normalized.trim_end_matches('\n');
            if preamble.is_some_and(|p| trimmed.trim() == p) {
                0
            } else {
                trimmed.len()
            }
        }
        Err(err) => {
            return TargetMeasurement {
                existing_user_bytes: 0,
                total_projected_bytes: default_created_len,
                measurement_error: Some(err.to_string()),
            };
        }
    };

    match splice_block_with_preamble(Some(&text), compiled_block, preamble, target_path) {
        Ok(outcome) => TargetMeasurement {
            existing_user_bytes,
            total_projected_bytes: outcome.new_content.len(),
            measurement_error: None,
        },
        Err(err) => TargetMeasurement {
            existing_user_bytes,
            total_projected_bytes: default_created_len,
            measurement_error: Some(err.to_string()),
        },
    }
}

fn assert_no_onefold_markers(text: &str, path: &Path, context: &str) -> Result<()> {
    if text.contains(MARKER_BEGIN) || text.contains(MARKER_END) {
        return Err(OnefoldError::Config(format!(
            "source file {} ({context}) must not contain reserved onefold markers ({MARKER_BEGIN} / {MARKER_END})",
            path.display()
        )));
    }
    Ok(())
}

fn ensure_inside_root(path: &Path, canonical_root: &Path) -> Result<()> {
    let resolved = path.canonicalize().map_err(|e| OnefoldError::io(path, e))?;
    if !resolved.starts_with(canonical_root) {
        return Err(OnefoldError::UnsafePath(format!(
            "source path {} escapes trusted layer root {}",
            path.display(),
            canonical_root.display()
        )));
    }
    Ok(())
}

pub fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn normalize_newlines_bytes(bytes: &[u8]) -> String {
    let lossy = String::from_utf8_lossy(bytes);
    normalize_newlines(&lossy)
}

pub fn normalize_markdown(raw: &str) -> String {
    let stripped = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let normalized = normalize_newlines(stripped);
    let trimmed = normalized.trim_end_matches('\n');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}\n")
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Refuse literal Git merge-conflict markers in source files so a broken merge
/// never compiles conflict text into every runtime instruction file.
fn assert_no_conflict_markers(text: &str, path: &Path) -> Result<()> {
    for (idx, line) in text.lines().enumerate() {
        if line == "<<<<<<<"
            || line.starts_with("<<<<<<< ")
            || line == ">>>>>>>"
            || line.starts_with(">>>>>>> ")
        {
            return Err(OnefoldError::Config(format!(
                "source file {}:{} contains an unresolved Git merge-conflict marker; resolve conflicts before running onefold",
                path.display(),
                idx + 1
            )));
        }
    }
    Ok(())
}
