use std::path::PathBuf;

use serde::Serialize;

use crate::config::RuntimeKind;
use crate::env::OnefoldEnv;
use crate::error::{OnefoldError, Result};
use crate::fs_safe::{
    assert_safe_target, atomic_write, read_regular_optional, save_first_touch_backup,
    with_writer_lock,
};
use crate::markers::{
    RemoveOutcome, extract_block, remove_block_with_preamble, strip_yaml_frontmatter,
};
use crate::presets::build_starter;
use crate::render::normalize_markdown;
use crate::t3::{AntigravityBridgeState, discover_t3};

const DEFAULT_GITATTRIBUTES: &str = "\
* text=auto eol=lf
*.png binary
*.jpg binary
*.jpeg binary
*.webp binary
*.gif binary
*.pdf binary
";

#[derive(Debug, Clone, Serialize)]
pub struct DiscoveredInstructionFile {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
    pub bytes: usize,
    pub lines: usize,
    pub has_onefold_block: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inspection_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedSource {
    pub runtime: RuntimeKind,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct InitReport {
    pub report_schema: u32,
    pub command: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    pub config_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub core_path: PathBuf,
    pub backed_up_files: Vec<PathBuf>,
    pub discovered_files: Vec<DiscoveredInstructionFile>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<ImportedSource>,
    pub examples_created: Vec<String>,
    pub antigravity_homes_found: usize,
    pub antigravity_homes_unlinked: usize,
    pub link_antigravity_enabled: bool,
}

impl InitReport {
    pub fn format_summary(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "Initialized onefold config at {}\n",
            self.config_dir.display()
        ));

        if !self.backed_up_files.is_empty() {
            out.push_str("\nBacked up existing config files before overwriting:\n");
            for b in &self.backed_up_files {
                out.push_str(&format!("  - {}\n", b.display()));
            }
        }

        if !self.examples_created.is_empty() {
            out.push_str("\nCreated editable taste & judgment example modules:\n");
            for rel in &self.examples_created {
                out.push_str(&format!("  - {}\n", self.config_dir.join(rel).display()));
            }
        }

        out.push_str("\nExisting runtime instruction files discovered (left untouched by init):\n");
        if self.discovered_files.is_empty() {
            out.push_str("  (none found)\n");
        } else {
            for f in &self.discovered_files {
                let block_note = if let Some(ref err) = f.inspection_error {
                    format!(" [inspection warning: {err}]")
                } else if f.has_onefold_block {
                    " [contains onefold block]".to_string()
                } else {
                    " [preserved outside onefold block on install]".to_string()
                };
                out.push_str(&format!(
                    "  - {:<12} {} ({} lines, {} B){}\n",
                    f.runtime.as_str(),
                    f.path.display(),
                    f.lines,
                    f.bytes,
                    block_note
                ));
            }
        }

        if let Some(ref imported) = self.imported_from {
            out.push_str(&format!(
                "\nImported existing {} instructions from {} into {}.\n",
                imported.runtime,
                imported.path.display(),
                self.core_path.display()
            ));
            out.push_str(
                "Original runtime file was not modified — after `onefold install --apply`, trim the unmanaged copy in that file if you don't want it loaded twice.\n",
            );
        } else if !self.discovered_files.is_empty() {
            out.push_str(
                "\nTip: Your existing files stay untouched outside `<!-- onefold:begin --> ... <!-- onefold:end -->`.\n",
            );
            out.push_str(
                "     To consolidate an existing file into `~/.config/onefold/core.md`, rerun with `--import <runtime> --force`.\n",
            );
        }

        if self.antigravity_homes_found > 0 {
            out.push_str(&format!(
                "\nDetected {} T3 Antigravity provider home(s) ({} unlinked, t3.link_antigravity = {}).\n",
                self.antigravity_homes_found,
                self.antigravity_homes_unlinked,
                self.link_antigravity_enabled
            ));
            if self.antigravity_homes_unlinked > 0 && !self.link_antigravity_enabled {
                out.push_str(
                    "  Run `onefold t3 link-antigravity --apply` after install (or set `link_antigravity = true` in onefold.toml).\n",
                );
            }
        }

        out.push_str("\nNext steps:\n");
        out.push_str("  1. Inspect your context budget:   onefold render --explain\n");
        out.push_str(
            "  2. Test module triggers:          onefold why --runtime claude \"restyle the settings UI layout\"\n",
        );
        out.push_str("  3. Preview changes (zero edits):  onefold install\n");
        out.push_str("  4. Apply atomically with backups: onefold install --apply\n");
        if self.antigravity_homes_unlinked > 0 && !self.link_antigravity_enabled {
            out.push_str(
                "  5. Link T3 Antigravity homes:     onefold t3 link-antigravity --apply\n",
            );
            out.push_str("  6. Verify live state:             onefold doctor\n");
        } else {
            out.push_str("  5. Verify live state:             onefold doctor\n");
        }
        out
    }
}

pub fn run_init(
    env: &OnefoldEnv,
    include_examples: bool,
    import_runtime: Option<RuntimeKind>,
    link_antigravity: bool,
    force: bool,
) -> Result<InitReport> {
    with_writer_lock(&env.lock_path(), &env.data_dir, || {
        run_init_locked(
            env,
            include_examples,
            import_runtime,
            link_antigravity,
            force,
        )
    })
}

fn run_init_locked(
    env: &OnefoldEnv,
    include_examples: bool,
    import_runtime: Option<RuntimeKind>,
    link_antigravity: bool,
    force: bool,
) -> Result<InitReport> {
    if env.config_dir.starts_with(&env.home_dir) {
        assert_safe_target(&env.config_dir, &env.home_dir)?;
    } else if let Ok(meta) = std::fs::symlink_metadata(&env.config_dir)
        && meta.file_type().is_symlink()
    {
        return Err(OnefoldError::UnsafePath(format!(
            "refusing symlink config root: {}",
            env.config_dir.display()
        )));
    }

    let starter = build_starter(
        RuntimeKind::DEFAULT_RUNTIMES,
        link_antigravity,
        include_examples,
    );

    let manifest_path = env.config_dir.join("onefold.toml");
    let core_path = env.config_dir.join("core.md");
    let modules_dir = env.config_dir.join("modules");
    let gitattributes_path = env.config_dir.join(".gitattributes");

    assert_safe_target(&manifest_path, &env.config_dir)?;
    assert_safe_target(&core_path, &env.config_dir)?;
    assert_safe_target(&modules_dir, &env.config_dir)?;
    assert_safe_target(&gitattributes_path, &env.config_dir)?;
    for (rel, _) in &starter.example_files {
        let dest = env.config_dir.join(rel);
        assert_safe_target(&dest, &env.config_dir)?;
    }

    if !force {
        if std::fs::symlink_metadata(&manifest_path).is_ok() {
            return Err(OnefoldError::Config(format!(
                "config already exists at {} (pass --force to re-initialize; existing files will be backed up first)",
                manifest_path.display()
            )));
        }
        if std::fs::symlink_metadata(&core_path).is_ok() {
            return Err(OnefoldError::Config(format!(
                "core.md already exists at {} (pass --force to overwrite; existing files will be backed up first)",
                core_path.display()
            )));
        }
        for (rel, _) in &starter.example_files {
            let dest = env.config_dir.join(rel);
            if std::fs::symlink_metadata(&dest).is_ok() {
                return Err(OnefoldError::Config(format!(
                    "starter example destination already exists at {} (pass --force to overwrite; existing files will be backed up first)",
                    dest.display()
                )));
            }
        }
    }

    let discovered_files = scan_existing_runtime_files(env);
    let t3 = discover_t3(env, &env.t3_state_dir);

    let mut imported_core: Option<(RuntimeKind, PathBuf, String)> = None;
    if let Some(rt) = import_runtime {
        let src_path = rt.default_instruction_path(&env.home_dir);
        let Some(raw_bytes) = read_regular_optional(&src_path, &env.home_dir)? else {
            return Err(OnefoldError::Config(format!(
                "cannot --import {rt}: file does not exist at {}",
                src_path.display()
            )));
        };
        let raw = String::from_utf8(raw_bytes).map_err(|_| {
            OnefoldError::Config(format!(
                "cannot --import {rt}: {} is not valid UTF-8",
                src_path.display()
            ))
        })?;
        let cleaned = match remove_block_with_preamble(&raw, rt.default_preamble(), &src_path)? {
            RemoveOutcome::NotPresent => {
                if rt == RuntimeKind::Cursor {
                    normalize_markdown(&strip_yaml_frontmatter(&raw))
                } else {
                    normalize_markdown(&raw)
                }
            }
            RemoveOutcome::DeleteFile => String::new(),
            RemoveOutcome::Rewrite { new_content, .. } => {
                if rt == RuntimeKind::Cursor {
                    normalize_markdown(&strip_yaml_frontmatter(&new_content))
                } else {
                    normalize_markdown(&new_content)
                }
            }
        };
        if cleaned.trim().is_empty() {
            return Err(OnefoldError::Config(format!(
                "cannot --import {rt}: {} contains no content outside onefold markers",
                src_path.display()
            )));
        }
        imported_core = Some((rt, src_path, cleaned));
    }

    let mut backed_up_files = Vec::new();
    if force {
        if let Some(existing) = read_regular_optional(&manifest_path, &env.config_dir)? {
            backed_up_files.push(save_first_touch_backup(
                &env.backups_dir(),
                "onefold",
                "onefold.toml",
                &existing,
            )?);
        }
        if let Some(existing_core) = read_regular_optional(&core_path, &env.config_dir)? {
            backed_up_files.push(save_first_touch_backup(
                &env.backups_dir(),
                "onefold",
                "core.md",
                &existing_core,
            )?);
        }
        for (rel, _) in &starter.example_files {
            let dest = env.config_dir.join(rel);
            if let Some(existing) = read_regular_optional(&dest, &env.config_dir)? {
                let slug_name = rel.replace('/', "_");
                backed_up_files.push(save_first_touch_backup(
                    &env.backups_dir(),
                    "onefold",
                    &slug_name,
                    &existing,
                )?);
            }
        }
    }

    assert_safe_target(&manifest_path, &env.config_dir)?;
    atomic_write(&manifest_path, starter.manifest_toml.as_bytes(), 0o600)?;

    let core_content = imported_core
        .as_ref()
        .map(|(_, _, text)| text.as_str())
        .unwrap_or(starter.core_md);
    assert_safe_target(&core_path, &env.config_dir)?;
    atomic_write(&core_path, core_content.as_bytes(), 0o600)?;

    assert_safe_target(&modules_dir, &env.config_dir)?;
    std::fs::create_dir_all(&modules_dir).map_err(|e| OnefoldError::io(&modules_dir, e))?;

    // Write a portable `.gitattributes` if absent so cross-OS Git clones preserve LF
    // line endings for Markdown/TOML and never mangle binary visual references.
    if std::fs::symlink_metadata(&gitattributes_path).is_err() {
        assert_safe_target(&gitattributes_path, &env.config_dir)?;
        atomic_write(&gitattributes_path, DEFAULT_GITATTRIBUTES.as_bytes(), 0o600)?;
    }

    let mut examples_created = Vec::new();
    for (rel, content) in starter.example_files {
        let dest = env.config_dir.join(rel);
        assert_safe_target(&dest, &env.config_dir)?;
        atomic_write(&dest, content.as_bytes(), 0o600)?;
        examples_created.push(rel.to_string());
    }

    let antigravity_homes_unlinked = t3
        .antigravity_homes
        .iter()
        .filter(|h| h.state != AntigravityBridgeState::Linked)
        .count();

    Ok(InitReport {
        report_schema: 1,
        command: "init".to_string(),
        onefold_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        ok: true,
        config_dir: env.config_dir.clone(),
        manifest_path,
        core_path,
        backed_up_files,
        discovered_files,
        imported_from: imported_core.map(|(runtime, path, _)| ImportedSource { runtime, path }),
        examples_created,
        antigravity_homes_found: t3.antigravity_homes.len(),
        antigravity_homes_unlinked,
        link_antigravity_enabled: link_antigravity,
    })
}

pub fn scan_existing_runtime_files(env: &OnefoldEnv) -> Vec<DiscoveredInstructionFile> {
    let mut found = Vec::new();
    for &rt in RuntimeKind::ALL {
        let path = rt.default_instruction_path(&env.home_dir);
        match read_regular_optional(&path, &env.home_dir) {
            Ok(None) => {}
            Ok(Some(bytes)) => match String::from_utf8(bytes) {
                Ok(text) => match extract_block(&text, &path) {
                    Ok(opt) => found.push(DiscoveredInstructionFile {
                        runtime: rt,
                        path,
                        bytes: text.len(),
                        lines: text.lines().count(),
                        has_onefold_block: opt.is_some(),
                        inspection_error: None,
                    }),
                    Err(err) => found.push(DiscoveredInstructionFile {
                        runtime: rt,
                        path,
                        bytes: text.len(),
                        lines: text.lines().count(),
                        has_onefold_block: false,
                        inspection_error: Some(err.to_string()),
                    }),
                },
                Err(_) => found.push(DiscoveredInstructionFile {
                    runtime: rt,
                    path,
                    bytes: 0,
                    lines: 0,
                    has_onefold_block: false,
                    inspection_error: Some("file is not valid UTF-8".into()),
                }),
            },
            Err(err) => {
                if std::fs::symlink_metadata(&path).is_ok() {
                    found.push(DiscoveredInstructionFile {
                        runtime: rt,
                        path,
                        bytes: 0,
                        lines: 0,
                        has_onefold_block: false,
                        inspection_error: Some(err.to_string()),
                    });
                }
            }
        }
    }
    found
}
