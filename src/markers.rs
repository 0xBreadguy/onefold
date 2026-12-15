use std::path::Path;

use serde::Serialize;

use crate::error::{KithError, Result};
use crate::render::{MARKER_BEGIN, MARKER_END, normalize_newlines, sha256_hex};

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

/// Extract the exact normalized `<!-- kith:begin --> ... <!-- kith:end -->` block if present.
/// Fails closed on unpaired, inverted, or duplicated markers.
pub fn extract_block(text: &str, path: &Path) -> Result<Option<(usize, usize, String)>> {
    let normalized = normalize_newlines(text);
    let begin_positions: Vec<usize> = normalized
        .match_indices(MARKER_BEGIN)
        .map(|(i, _)| i)
        .collect();
    let end_positions: Vec<usize> = normalized
        .match_indices(MARKER_END)
        .map(|(i, _)| i)
        .collect();

    if begin_positions.is_empty() && end_positions.is_empty() {
        return Ok(None);
    }
    if begin_positions.len() != 1 || end_positions.len() != 1 {
        return Err(KithError::MarkerConflict {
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
        return Err(KithError::MarkerConflict {
            path: path.to_path_buf(),
            reason: "end marker appears before begin marker".into(),
        });
    }
    let end = end_marker_start + MARKER_END.len();
    let block = normalized[start..end].to_string();
    Ok(Some((start, end, block)))
}

/// Splice `new_block` into `existing` while preserving all hand-written content outside markers.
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

    let normalized = normalize_newlines(raw);
    match extract_block(&normalized, path)? {
        None => {
            let trimmed_end = normalized.trim_end_matches('\n');
            if trimmed_end.is_empty() {
                return Ok(SpliceOutcome {
                    action: SpliceAction::Append,
                    new_content: format!("{new_block}\n"),
                    existing_block: None,
                    existing_block_sha256: None,
                    preserved_user_lines: 0,
                });
            }
            let preserved_user_lines = count_nonempty_or_all_lines(trimmed_end);
            let new_content = format!("{trimmed_end}\n\n{new_block}\n");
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
            let before = &normalized[..start];
            let after = &normalized[end..];
            let preserved_user_lines = count_preserved_outside(before, after);

            let mut rebuilt = String::with_capacity(before.len() + new_block.len() + after.len());
            rebuilt.push_str(before);
            rebuilt.push_str(&new_block);
            rebuilt.push_str(after);
            if !rebuilt.ends_with('\n') {
                rebuilt.push('\n');
            }

            let action = if rebuilt == normalized {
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

/// Remove only the `<!-- kith:begin --> ... <!-- kith:end -->` block, preserving all user text.
pub fn remove_block(existing: &str, path: &Path) -> Result<RemoveOutcome> {
    let normalized = normalize_newlines(existing);
    let Some((start, end, _block)) = extract_block(&normalized, path)? else {
        return Ok(RemoveOutcome::NotPresent);
    };

    let before = normalized[..start].trim_end_matches('\n');
    let after = normalized[end..].trim_start_matches('\n');

    match (before.is_empty(), after.is_empty()) {
        (true, true) => Ok(RemoveOutcome::DeleteFile),
        (false, true) => {
            let new_content = format!("{before}\n");
            let preserved = count_nonempty_or_all_lines(before);
            Ok(RemoveOutcome::Rewrite {
                new_content,
                preserved_user_lines: preserved,
            })
        }
        (true, false) => {
            let trimmed_after = after.trim_end_matches('\n');
            let new_content = format!("{trimmed_after}\n");
            let preserved = count_nonempty_or_all_lines(trimmed_after);
            Ok(RemoveOutcome::Rewrite {
                new_content,
                preserved_user_lines: preserved,
            })
        }
        (false, false) => {
            let trimmed_after = after.trim_end_matches('\n');
            let new_content = format!("{before}\n\n{trimmed_after}\n");
            let preserved =
                count_nonempty_or_all_lines(before) + count_nonempty_or_all_lines(trimmed_after);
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
    let b = before.trim_matches('\n');
    let a = after.trim_matches('\n');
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
        assert!(extract_block("<!-- kith:begin -->\norphan", p).is_err());
        assert!(extract_block("<!-- kith:end -->\n<!-- kith:begin -->", p).is_err());
    }
}
