use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::config::{ANTIGRAVITY_RULE_BYTE_LIMIT, LoadedConfig, validate_profile_id};
use crate::env::KithEnv;
use crate::error::{KithError, Result};

pub const MARKER_BEGIN: &str = "<!-- kith:begin -->";
pub const MARKER_END: &str = "<!-- kith:end -->";

#[derive(Debug, Clone)]
pub struct LayerFragment {
    pub layer_label: String,
    pub source_path: PathBuf,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct ResolvedProfile {
    pub id: String,
    pub layer_label: String,
    pub source_path: PathBuf,
    pub install_path: PathBuf,
    pub summary: String,
    pub content: String,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct RenderedBundle {
    pub identity_fragments: Vec<LayerFragment>,
    pub agreement_fragments: Vec<LayerFragment>,
    pub profiles: Vec<ResolvedProfile>,
    pub managed_block: String,
    pub block_sha256: String,
    pub input_sha256: String,
    pub layer_labels: Vec<String>,
}

impl RenderedBundle {
    pub fn block_bytes(&self) -> usize {
        self.managed_block.len()
    }

    pub fn format_explain(&self) -> String {
        let mut out = String::new();
        out.push_str("kith render provenance\n");
        out.push_str(&format!("  layers: {}\n", self.layer_labels.join(" -> ")));
        out.push_str(&format!("  input_sha256: {}\n", self.input_sha256));
        out.push_str(&format!("  block_sha256: {}\n", self.block_sha256));
        out.push_str(&format!(
            "  block_bytes: {} / {} (Antigravity 24 KB rule limit)\n",
            self.block_bytes(),
            ANTIGRAVITY_RULE_BYTE_LIMIT
        ));

        out.push_str("\n  identity fragments:\n");
        if self.identity_fragments.is_empty() {
            out.push_str("    (none)\n");
        } else {
            for f in &self.identity_fragments {
                out.push_str(&format!(
                    "    - [{}] {} ({} bytes)\n",
                    f.layer_label,
                    f.source_path.display(),
                    f.content.len()
                ));
            }
        }

        out.push_str("\n  agreement fragments:\n");
        if self.agreement_fragments.is_empty() {
            out.push_str("    (none)\n");
        } else {
            for f in &self.agreement_fragments {
                out.push_str(&format!(
                    "    - [{}] {} ({} bytes)\n",
                    f.layer_label,
                    f.source_path.display(),
                    f.content.len()
                ));
            }
        }

        out.push_str("\n  on-demand profiles:\n");
        if self.profiles.is_empty() {
            out.push_str("    (none)\n");
        } else {
            for p in &self.profiles {
                out.push_str(&format!(
                    "    - {} [{}] {} -> {}\n",
                    p.id,
                    p.layer_label,
                    p.source_path.display(),
                    p.install_path.display()
                ));
            }
        }
        out
    }
}

pub fn render_bundle(env: &KithEnv, loaded: &LoadedConfig) -> Result<RenderedBundle> {
    let mut layers: Vec<(String, PathBuf, bool)> =
        vec![("base".to_string(), loaded.base_dir.clone(), false)];
    for ov in &loaded.overlays {
        layers.push((
            format!("overlay:{}", ov.label),
            ov.path.clone(),
            ov.allow_profile_override,
        ));
    }

    let mut identity_fragments = Vec::new();
    let mut agreement_fragments = Vec::new();
    let mut profile_map: BTreeMap<String, ResolvedProfile> = BTreeMap::new();
    let mut input_hasher = Sha256::new();

    // Hash canonical manifest bytes so manifest changes show up in `input_sha256`.
    let manifest_bytes = std::fs::read(&loaded.manifest_path)
        .map_err(|e| KithError::io(&loaded.manifest_path, e))?;
    input_hasher.update(b"manifest\0");
    input_hasher.update(normalize_newlines_bytes(&manifest_bytes).as_bytes());
    input_hasher.update(b"\0");

    let profiles_install_root = env.profiles_install_dir();
    let mut layer_labels = Vec::with_capacity(layers.len());

    for (label, root, allow_profile_override) in &layers {
        layer_labels.push(label.clone());
        input_hasher.update(b"layer\0");
        input_hasher.update(label.as_bytes());
        input_hasher.update(b"\0");

        if let Some(frag) = read_optional_markdown(root, "identity.md", label)? {
            input_hasher.update(b"identity\0");
            input_hasher.update(frag.content.as_bytes());
            input_hasher.update(b"\0");
            identity_fragments.push(frag);
        }

        if let Some(frag) = read_optional_markdown(root, "agreements.md", label)? {
            input_hasher.update(b"agreements\0");
            input_hasher.update(frag.content.as_bytes());
            input_hasher.update(b"\0");
            agreement_fragments.push(frag);
        }

        let profiles_dir = root.join("profiles");
        if profiles_dir.exists() {
            ensure_inside_root(&profiles_dir, root)?;
            if !profiles_dir.is_dir() {
                return Err(KithError::Config(format!(
                    "expected directory at {}",
                    profiles_dir.display()
                )));
            }
            let mut entries = Vec::new();
            for entry in
                std::fs::read_dir(&profiles_dir).map_err(|e| KithError::io(&profiles_dir, e))?
            {
                let entry = entry.map_err(|e| KithError::io(&profiles_dir, e))?;
                entries.push(entry.path());
            }
            // Deterministic ordering regardless of filesystem readdir order.
            entries.sort();

            for path in entries {
                if path.extension().and_then(|e| e.to_str()) != Some("md") {
                    continue;
                }
                ensure_inside_root(&path, root)?;
                if !path.is_file() {
                    continue;
                }
                let stem = path.file_stem().and_then(|s| s.to_str()).ok_or_else(|| {
                    KithError::Config(format!(
                        "invalid UTF-8 profile filename: {}",
                        path.display()
                    ))
                })?;
                validate_profile_id(stem)?;

                if let Some(existing) = profile_map.get(stem)
                    && !allow_profile_override
                {
                    return Err(KithError::Overlay(format!(
                        "duplicate profile '{stem}' in layer '{label}' ({}) conflicts with layer '{}' ({}); set `allow_profile_override = true` on this overlay to replace it intentionally",
                        path.display(),
                        existing.layer_label,
                        existing.source_path.display()
                    )));
                }

                let raw = std::fs::read_to_string(&path).map_err(|e| KithError::io(&path, e))?;
                let content = normalize_markdown(&raw);
                let sha256 = sha256_hex(content.as_bytes());
                let summary = extract_profile_summary(&content, stem);
                let install_path = profiles_install_root.join(format!("{stem}.md"));

                input_hasher.update(b"profile\0");
                input_hasher.update(stem.as_bytes());
                input_hasher.update(b"\0");
                input_hasher.update(content.as_bytes());
                input_hasher.update(b"\0");

                profile_map.insert(
                    stem.to_string(),
                    ResolvedProfile {
                        id: stem.to_string(),
                        layer_label: label.clone(),
                        source_path: path,
                        install_path,
                        summary,
                        content,
                        sha256,
                    },
                );
            }
        }
    }

    if identity_fragments.is_empty() && agreement_fragments.is_empty() && profile_map.is_empty() {
        return Err(KithError::Config(format!(
            "no content found in {} (expected identity.md, agreements.md, or profiles/*.md)",
            loaded.base_dir.display()
        )));
    }

    let profiles: Vec<ResolvedProfile> = profile_map.into_values().collect();
    let managed_block =
        assemble_managed_block(&identity_fragments, &agreement_fragments, &profiles);
    let block_sha256 = sha256_hex(managed_block.as_bytes());
    let input_sha256 = format!("{:x}", input_hasher.finalize());

    Ok(RenderedBundle {
        identity_fragments,
        agreement_fragments,
        profiles,
        managed_block,
        block_sha256,
        input_sha256,
        layer_labels,
    })
}

fn assemble_managed_block(
    identity: &[LayerFragment],
    agreements: &[LayerFragment],
    profiles: &[ResolvedProfile],
) -> String {
    let mut sections: Vec<String> = Vec::new();

    for frag in identity {
        if !frag.content.trim().is_empty() {
            sections.push(frag.content.trim().to_string());
        }
    }
    for frag in agreements {
        if !frag.content.trim().is_empty() {
            sections.push(frag.content.trim().to_string());
        }
    }

    if !profiles.is_empty() {
        let mut table = String::from(
            "# On-demand role profiles\n\nRead only the profile relevant to the current task using your file-read tool:\n",
        );
        for p in profiles {
            table.push_str(&format!(
                "\n- **{}**: `{}` — {}",
                p.id,
                p.install_path.display(),
                p.summary
            ));
        }
        sections.push(table);
    }

    let body = sections.join("\n\n");
    format!("{MARKER_BEGIN}\n{body}\n{MARKER_END}")
}

fn read_optional_markdown(
    root: &Path,
    filename: &str,
    layer_label: &str,
) -> Result<Option<LayerFragment>> {
    let path = root.join(filename);
    if !path.exists() {
        return Ok(None);
    }
    ensure_inside_root(&path, root)?;
    if !path.is_file() {
        return Err(KithError::Config(format!(
            "expected regular file at {}",
            path.display()
        )));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| KithError::io(&path, e))?;
    let content = normalize_markdown(&raw);
    if content.contains(MARKER_BEGIN) || content.contains(MARKER_END) {
        return Err(KithError::Config(format!(
            "source file {} must not contain kith markers ({MARKER_BEGIN} / {MARKER_END})",
            path.display()
        )));
    }
    Ok(Some(LayerFragment {
        layer_label: layer_label.to_string(),
        source_path: path,
        content,
    }))
}

fn ensure_inside_root(path: &Path, canonical_root: &Path) -> Result<()> {
    let resolved = path.canonicalize().map_err(|e| KithError::io(path, e))?;
    if !resolved.starts_with(canonical_root) {
        return Err(KithError::UnsafePath(format!(
            "source path {} escapes trusted layer root {}",
            path.display(),
            canonical_root.display()
        )));
    }
    Ok(())
}

fn extract_profile_summary(content: &str, fallback_id: &str) -> String {
    let mut heading: Option<String> = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('#') {
            if heading.is_none() {
                heading = Some(rest.trim_start_matches('#').trim().to_string());
            }
            continue;
        }
        // First non-heading sentence/line is the clearest description.
        let clean = trimmed.trim_start_matches(['-', '*', ' ']).trim();
        if !clean.is_empty() {
            return truncate_chars(clean, 140);
        }
    }
    heading.unwrap_or_else(|| format!("{fallback_id} profile"))
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut iter = s.chars();
    let collected: String = iter.by_ref().take(max_chars).collect();
    if iter.next().is_some() {
        format!("{collected}...")
    } else {
        collected
    }
}

pub fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn normalize_newlines_bytes(bytes: &[u8]) -> String {
    let lossy = String::from_utf8_lossy(bytes);
    normalize_newlines(&lossy)
}

pub fn normalize_markdown(raw: &str) -> String {
    let normalized = normalize_newlines(raw);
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
