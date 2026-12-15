use std::path::Path;

use serde::Serialize;

use crate::error::{OnefoldError, Result};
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
}
