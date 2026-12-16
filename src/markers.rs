use std::path::Path;

use serde::Serialize;

use crate::error::{OnefoldError, Result};
use crate::render::{MARKER_BEGIN, MARKER_END, normalize_newlines, sha256_hex};

/// Canonical YAML frontmatter for `~/.cursor/rules/onefold.mdc` so Cursor / `cursor-agent`
/// (and Grok Build) loads global instructions unconditionally across all workspaces.
pub const CURSOR_MDC_FRONTMATTER: &str =
    "---\ndescription: Onefold managed global instructions\nalwaysApply: true\n---";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SpliceAction {
    Create,
    Append,
    Update,
    Unchanged,
}

#[derive(Debug, Clone)]
pub struct SpliceOutcome {
    pub action: SpliceAction,
    pub new_content: String,
    pub existing_block: Option<String>,
    pub existing_block_sha256: Option<String>,
    pub preserved_user_lines: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoveOutcome {
    NotPresent,
    DeleteFile,
    Rewrite {
        new_content: String,
        preserved_user_lines: usize,
    },
}

/// Locate `<!-- onefold:begin --> ... <!-- onefold:end -->` byte offsets directly in `raw`
/// and return `(raw_start, raw_end, normalized_block)`.
/// Fails closed on unpaired, inverted, or duplicated markers.
fn find_block_span(raw: &str, path: &Path) -> Result<Option<(usize, usize, String)>> {
    let begin_positions: Vec<usize> = raw.match_indices(MARKER_BEGIN).map(|(i, _)| i).collect();
    let end_positions: Vec<usize> = raw.match_indices(MARKER_END).map(|(i, _)| i).collect();

    if begin_positions.is_empty() && end_positions.is_empty() {
        return Ok(None);
    }
    if begin_positions.len() != 1 || end_positions.len() != 1 {
        return Err(OnefoldError::MarkerConflict {
            path: path.to_path_buf(),
            reason: format!(
                "expected 1 begin and 1 end marker, found {} begin and {} end",
                begin_positions.len(),
                end_positions.len()
            ),
        });
    }
    let start = begin_positions[0];
    let end_marker_start = end_positions[0];
    if end_marker_start < start {
        return Err(OnefoldError::MarkerConflict {
            path: path.to_path_buf(),
            reason: "end marker appears before begin marker".into(),
        });
    }
    let end = end_marker_start + MARKER_END.len();
    let block = normalize_newlines(&raw[start..end]);
    Ok(Some((start, end, block)))
}

/// Extract the exact normalized `<!-- onefold:begin --> ... <!-- onefold:end -->` block if present.
/// Fails closed on unpaired, inverted, or duplicated markers.
pub fn extract_block(text: &str, path: &Path) -> Result<Option<(usize, usize, String)>> {
    find_block_span(text, path)
}

/// Splice `new_block` into `existing` while preserving all hand-written content outside markers,
/// including existing line endings (CRLF or LF) and surrounding whitespace.
pub fn splice_block(existing: Option<&str>, new_block: &str, path: &Path) -> Result<SpliceOutcome> {
    let new_block = normalize_newlines(new_block);

    let Some(raw) = existing else {
        return Ok(SpliceOutcome {
            action: SpliceAction::Create,
            new_content: format!("{new_block}\n"),
            existing_block: None,
            existing_block_sha256: None,
            preserved_user_lines: 0,
        });
    };

    match find_block_span(raw, path)? {
        None => {
            if raw.trim_end_matches(['\r', '\n']).is_empty() {
                return Ok(SpliceOutcome {
                    action: SpliceAction::Append,
                    new_content: format!("{new_block}\n"),
                    existing_block: None,
                    existing_block_sha256: None,
                    preserved_user_lines: 0,
                });
            }
            let eol = if raw.contains("\r\n") { "\r\n" } else { "\n" };
            let preserved_user_lines =
                count_nonempty_or_all_lines(raw.trim_end_matches(['\r', '\n']));
            let sep = if raw.ends_with("\r\n\r\n") || raw.ends_with("\n\n") {
                ""
            } else if raw.ends_with('\n') {
                eol
            } else {
                if eol == "\r\n" { "\r\n\r\n" } else { "\n\n" }
            };
            let new_content = format!("{raw}{sep}{new_block}\n");
            Ok(SpliceOutcome {
                action: SpliceAction::Append,
                new_content,
                existing_block: None,
                existing_block_sha256: None,
                preserved_user_lines,
            })
        }
        Some((start, end, existing_block)) => {
            let existing_sha = sha256_hex(existing_block.as_bytes());
            let before = &raw[..start];
            let after = &raw[end..];
            let preserved_user_lines = count_preserved_outside(before, after);

            let mut rebuilt = String::with_capacity(before.len() + new_block.len() + after.len());
            rebuilt.push_str(before);
            rebuilt.push_str(&new_block);
            rebuilt.push_str(after);
            if after.is_empty() && !rebuilt.ends_with('\n') {
                rebuilt.push('\n');
            }

            let action = if rebuilt == raw {
                SpliceAction::Unchanged
            } else {
                SpliceAction::Update
            };

            Ok(SpliceOutcome {
                action,
                new_content: rebuilt,
                existing_block: Some(existing_block),
                existing_block_sha256: Some(existing_sha),
                preserved_user_lines,
            })
        }
    }
}

/// Splice `new_block` into `existing` with an optional runtime file preamble (such as
/// Cursor's `alwaysApply: true` `.mdc` YAML frontmatter).
///
/// - When creating a new file (or populating an empty/whitespace-only file), prepends
///   `preamble` followed by a blank line before `new_block`.
/// - When updating an existing file, never mutates content outside the managed markers,
///   and avoids counting the exact canonical `preamble` as preserved user-authored lines.
pub fn splice_block_with_preamble(
    existing: Option<&str>,
    new_block: &str,
    preamble: Option<&str>,
    path: &Path,
) -> Result<SpliceOutcome> {
    let Some(p) = preamble else {
        return splice_block(existing, new_block, path);
    };
    let new_block_norm = normalize_newlines(new_block);

    let Some(raw) = existing else {
        return Ok(SpliceOutcome {
            action: SpliceAction::Create,
            new_content: format!("{p}\n\n{new_block_norm}\n"),
            existing_block: None,
            existing_block_sha256: None,
            preserved_user_lines: 0,
        });
    };

    if raw.trim_end_matches(['\r', '\n']).is_empty() {
        return Ok(SpliceOutcome {
            action: SpliceAction::Append,
            new_content: format!("{p}\n\n{new_block_norm}\n"),
            existing_block: None,
            existing_block_sha256: None,
            preserved_user_lines: 0,
        });
    }

    let mut outcome = splice_block(Some(raw), &new_block_norm, path)?;
    match find_block_span(raw, path)? {
        Some((start, end, _)) => {
            if is_only_canonical_preamble(&raw[..start], &raw[end..], p) {
                outcome.preserved_user_lines = 0;
            }
        }
        None => {
            if normalize_newlines(raw).trim() == p {
                outcome.preserved_user_lines = 0;
            }
        }
    }
    Ok(outcome)
}

/// Remove only the `<!-- onefold:begin --> ... <!-- onefold:end -->` block, deleting the file
/// when only the canonical runtime `preamble` (if any) would remain.
pub fn remove_block_with_preamble(
    existing: &str,
    preamble: Option<&str>,
    path: &Path,
) -> Result<RemoveOutcome> {
    let outcome = remove_block(existing, path)?;
    if let (Some(p), RemoveOutcome::Rewrite { new_content, .. }) = (preamble, &outcome)
        && normalize_newlines(new_content).trim() == p
    {
        return Ok(RemoveOutcome::DeleteFile);
    }
    Ok(outcome)
}

/// Return `true` when `text` starts at byte 0 (after optional UTF-8 BOM) with YAML frontmatter
/// (`--- ... ---`) setting a unique top-level (unindented) bare lowercase boolean
/// `alwaysApply: true`.
///
/// Matches the strict parser in `cursor-agent` / T3 Grok Build: quoted `"true"`/`'true'`,
/// uppercase `TRUE`/`True`, unspaced `true#comment`, nested indented keys under `metadata:`,
/// and ambiguous duplicate `alwaysApply:` keys are all rejected.
pub fn has_always_apply_frontmatter(text: &str) -> bool {
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = normalize_newlines(stripped);
    let lines: Vec<&str> = normalized.split('\n').collect();
    if lines.first().map(|l| l.trim_end()) != Some("---") {
        return false;
    }
    let Some(close_idx) = lines.iter().enumerate().skip(1).find_map(|(idx, line)| {
        if line.trim() == "---" {
            Some(idx)
        } else {
            None
        }
    }) else {
        return false;
    };

    let mut seen_count = 0usize;
    let mut always_apply = false;
    for raw_line in &lines[1..close_idx] {
        // Reject indented keys (e.g. `metadata:\n  alwaysApply: true`).
        if raw_line.starts_with([' ', '\t']) {
            continue;
        }
        let trimmed_end = raw_line.trim_end_matches([' ', '\t']);
        if trimmed_end.is_empty() || trimmed_end.starts_with('#') {
            continue;
        }
        let Some((raw_key, raw_val)) = trimmed_end.split_once(':') else {
            continue;
        };
        if raw_key == "alwaysApply" {
            seen_count += 1;
            let val = raw_val.trim_start_matches([' ', '\t']);
            let is_strict_true = val == "true"
                || val.strip_prefix("true").is_some_and(|rest| {
                    let after_ws = rest.trim_start_matches([' ', '\t']);
                    rest.starts_with([' ', '\t']) && after_ws.starts_with('#')
                });
            always_apply = is_strict_true;
        }
    }
    seen_count == 1 && always_apply
}

/// Detect Cursor `.mdc` frontmatter keys (`scopedTo`, `environments`, `disabledEnvironments`)
/// that cause standalone `grok` to exclude the rule from local sessions.
pub fn cursor_mdc_grok_exclusion_keys(text: &str) -> Vec<&'static str> {
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = normalize_newlines(stripped);
    let lines: Vec<&str> = normalized.split('\n').collect();
    if lines.first().map(|l| l.trim_end()) != Some("---") {
        return Vec::new();
    }
    let Some(close_idx) = lines.iter().enumerate().skip(1).find_map(|(idx, line)| {
        if line.trim() == "---" {
            Some(idx)
        } else {
            None
        }
    }) else {
        return Vec::new();
    };

    let mut found = Vec::new();
    for raw_line in &lines[1..close_idx] {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((raw_key, _)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        for candidate in ["scopedTo", "environments", "disabledEnvironments"] {
            if key == candidate && !found.contains(&candidate) {
                found.push(candidate);
            }
        }
    }
    found
}

/// Strip leading YAML frontmatter (`--- ... ---`) if present, returning the body remainder.
pub fn strip_yaml_frontmatter(text: &str) -> String {
    let stripped = text.strip_prefix('\u{feff}').unwrap_or(text);
    let normalized = normalize_newlines(stripped);
    let lines: Vec<&str> = normalized.split('\n').collect();
    if lines.first().map(|l| l.trim_end()) != Some("---") {
        return normalized;
    }
    let Some(close_idx) = lines.iter().enumerate().skip(1).find_map(|(idx, line)| {
        if line.trim() == "---" {
            Some(idx)
        } else {
            None
        }
    }) else {
        return normalized;
    };
    lines[close_idx + 1..]
        .join("\n")
        .trim_start_matches('\n')
        .to_string()
}

pub fn is_only_canonical_preamble(before: &str, after: &str, preamble: &str) -> bool {
    after.trim_matches(['\r', '\n']).is_empty()
        && normalize_newlines(before).trim() == preamble.trim()
}

/// Remove only the `<!-- onefold:begin --> ... <!-- onefold:end -->` block, preserving all user text
/// and line endings outside the markers.
pub fn remove_block(existing: &str, path: &Path) -> Result<RemoveOutcome> {
    let Some((start, end, _block)) = find_block_span(existing, path)? else {
        return Ok(RemoveOutcome::NotPresent);
    };

    let raw_before = &existing[..start];
    let raw_after = &existing[end..];
    let before_non_ws = raw_before.trim_end_matches(['\r', '\n']);
    let after_non_ws = raw_after.trim_start_matches(['\r', '\n']);
    let eol = if raw_before.contains("\r\n") || raw_after.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };

    match (before_non_ws.is_empty(), after_non_ws.is_empty()) {
        (true, true) => Ok(RemoveOutcome::DeleteFile),
        (false, true) => {
            let new_content = format!("{before_non_ws}{eol}");
            let preserved = count_nonempty_or_all_lines(before_non_ws);
            Ok(RemoveOutcome::Rewrite {
                new_content,
                preserved_user_lines: preserved,
            })
        }
        (true, false) => {
            let new_content = if after_non_ws.ends_with('\n') {
                after_non_ws.to_string()
            } else {
                format!("{after_non_ws}{eol}")
            };
            let preserved =
                count_nonempty_or_all_lines(after_non_ws.trim_end_matches(['\r', '\n']));
            Ok(RemoveOutcome::Rewrite {
                new_content,
                preserved_user_lines: preserved,
            })
        }
        (false, false) => {
            let trailing = if after_non_ws.ends_with('\n') {
                ""
            } else {
                eol
            };
            let new_content = format!("{before_non_ws}{eol}{eol}{after_non_ws}{trailing}");
            let preserved = count_nonempty_or_all_lines(before_non_ws)
                + count_nonempty_or_all_lines(after_non_ws.trim_end_matches(['\r', '\n']));
            Ok(RemoveOutcome::Rewrite {
                new_content,
                preserved_user_lines: preserved,
            })
        }
    }
}

fn count_nonempty_or_all_lines(s: &str) -> usize {
    if s.is_empty() { 0 } else { s.lines().count() }
}

fn count_preserved_outside(before: &str, after: &str) -> usize {
    let b = before.trim_matches(['\r', '\n']);
    let a = after.trim_matches(['\r', '\n']);
    count_nonempty_or_all_lines(b) + count_nonempty_or_all_lines(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_preserves_existing_user_text_and_uninstall_restores_it() {
        let user = "# My personal rules\n\nAlways write tests.\n";
        let block = format!("{MARKER_BEGIN}\n# Identity\nHello\n{MARKER_END}");
        let p = Path::new("/tmp/CLAUDE.md");

        let spliced = splice_block(Some(user), &block, p).unwrap();
        assert_eq!(spliced.action, SpliceAction::Append);
        assert_eq!(spliced.preserved_user_lines, 3);
        assert!(spliced.new_content.starts_with("# My personal rules"));
        assert!(spliced.new_content.contains(&block));

        let removed = remove_block(&spliced.new_content, p).unwrap();
        assert_eq!(
            removed,
            RemoveOutcome::Rewrite {
                new_content: user.to_string(),
                preserved_user_lines: 3,
            }
        );
    }

    #[test]
    fn detects_malformed_markers() {
        let p = Path::new("/tmp/AGENTS.md");
        assert!(extract_block("<!-- onefold:begin -->\norphan", p).is_err());
        assert!(extract_block("<!-- onefold:end -->\n<!-- onefold:begin -->", p).is_err());
    }

    #[test]
    fn preserves_crlf_user_content_verbatim_across_splice_and_remove() {
        let user = "# Personal Rules\r\n\r\nKeep CRLF intact.\r\n";
        let block = format!("{MARKER_BEGIN}\n# Identity\nHello\n{MARKER_END}");
        let p = Path::new("/tmp/CLAUDE.md");

        let spliced = splice_block(Some(user), &block, p).unwrap();
        assert_eq!(spliced.action, SpliceAction::Append);
        assert!(spliced.new_content.starts_with(user));

        let updated_block = format!("{MARKER_BEGIN}\n# Identity\nUpdated\n{MARKER_END}");
        let updated = splice_block(Some(&spliced.new_content), &updated_block, p).unwrap();
        assert_eq!(updated.action, SpliceAction::Update);
        assert!(updated.new_content.starts_with(user));

        let removed = remove_block(&updated.new_content, p).unwrap();
        assert_eq!(
            removed,
            RemoveOutcome::Rewrite {
                new_content: user.to_string(),
                preserved_user_lines: 3,
            }
        );
    }

    #[test]
    fn cursor_mdc_preamble_create_update_and_clean_delete() {
        let block = format!("{MARKER_BEGIN}\n# Core\nHello\n{MARKER_END}");
        let p = Path::new("/tmp/onefold.mdc");

        let created =
            splice_block_with_preamble(None, &block, Some(CURSOR_MDC_FRONTMATTER), p).unwrap();
        assert_eq!(created.action, SpliceAction::Create);
        assert_eq!(created.preserved_user_lines, 0);
        assert!(has_always_apply_frontmatter(&created.new_content));
        assert!(created.new_content.starts_with("---\n"));

        // Re-splicing identical block is unchanged and reports 0 preserved user lines.
        let unchanged = splice_block_with_preamble(
            Some(&created.new_content),
            &block,
            Some(CURSOR_MDC_FRONTMATTER),
            p,
        )
        .unwrap();
        assert_eq!(unchanged.action, SpliceAction::Unchanged);
        assert_eq!(unchanged.preserved_user_lines, 0);

        // Updating block keeps frontmatter and reports 0 preserved user lines.
        let block2 = format!("{MARKER_BEGIN}\n# Core\nUpdated\n{MARKER_END}");
        let updated = splice_block_with_preamble(
            Some(&created.new_content),
            &block2,
            Some(CURSOR_MDC_FRONTMATTER),
            p,
        )
        .unwrap();
        assert_eq!(updated.action, SpliceAction::Update);
        assert_eq!(updated.preserved_user_lines, 0);
        assert!(has_always_apply_frontmatter(&updated.new_content));

        // Removing block when only canonical frontmatter remains deletes the file cleanly.
        let removed =
            remove_block_with_preamble(&updated.new_content, Some(CURSOR_MDC_FRONTMATTER), p)
                .unwrap();
        assert_eq!(removed, RemoveOutcome::DeleteFile);
    }

    #[test]
    fn cursor_mdc_preserves_custom_user_prose_on_uninstall() {
        let block = format!("{MARKER_BEGIN}\n# Core\nHello\n{MARKER_END}");
        let p = Path::new("/tmp/onefold.mdc");
        let existing =
            format!("{CURSOR_MDC_FRONTMATTER}\n\n{block}\n\n# Personal Cursor note\nKeep this.\n");

        let updated_block = format!("{MARKER_BEGIN}\n# Core\nUpdated\n{MARKER_END}");
        let spliced = splice_block_with_preamble(
            Some(&existing),
            &updated_block,
            Some(CURSOR_MDC_FRONTMATTER),
            p,
        )
        .unwrap();
        assert_eq!(spliced.action, SpliceAction::Update);
        assert!(spliced.preserved_user_lines > 0);
        assert!(spliced.new_content.contains("# Personal Cursor note"));

        let removed =
            remove_block_with_preamble(&spliced.new_content, Some(CURSOR_MDC_FRONTMATTER), p)
                .unwrap();
        match removed {
            RemoveOutcome::Rewrite { new_content, .. } => {
                assert!(has_always_apply_frontmatter(&new_content));
                assert!(new_content.contains("# Personal Cursor note\nKeep this."));
                assert!(!new_content.contains(MARKER_BEGIN));
            }
            other => panic!("expected Rewrite preserving custom notes, got {other:?}"),
        }
    }

    #[test]
    fn validates_always_apply_frontmatter_strictly() {
        assert!(has_always_apply_frontmatter(
            "---\ndescription: test\nalwaysApply: true\n---\nbody\n"
        ));
        assert!(has_always_apply_frontmatter(
            "\u{feff}---\r\nalwaysApply: true # always on\r\n---\r\nbody\r\n"
        ));
        assert!(!has_always_apply_frontmatter(
            "---\ndescription: test\nalwaysApply: false\n---\nbody\n"
        ));
        assert!(!has_always_apply_frontmatter(
            "---\nalwaysApply: \"true\"\n---\nbody\n"
        ));
        assert!(!has_always_apply_frontmatter(
            "---\nalwaysApply: 'true'\n---\nbody\n"
        ));
        assert!(!has_always_apply_frontmatter(
            "---\nalwaysApply: TRUE\n---\nbody\n"
        ));
        assert!(!has_always_apply_frontmatter(
            "---\nalwaysApply: true#comment\n---\nbody\n"
        ));
        assert!(!has_always_apply_frontmatter(
            "---\nmetadata:\n  alwaysApply: true\n---\nbody\n"
        ));
        assert!(!has_always_apply_frontmatter(
            "---\nalwaysApply: false\nalwaysApply: true\n---\nbody\n"
        ));
        assert!(!has_always_apply_frontmatter(
            "---\ndescription: missing flag\n---\nbody\n"
        ));
        assert!(!has_always_apply_frontmatter(
            "<!-- onefold:begin -->\n---\nalwaysApply: true\n---\n<!-- onefold:end -->\n"
        ));
        assert!(!has_always_apply_frontmatter("no frontmatter at all\n"));
        assert_eq!(
            cursor_mdc_grok_exclusion_keys(
                "---\nalwaysApply: true\nmetadata:\n  scopedTo: [acct]\n  disabledEnvironments: [local]\n---\n"
            ),
            vec!["scopedTo", "disabledEnvironments"]
        );
    }
}
