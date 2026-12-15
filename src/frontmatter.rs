use std::collections::BTreeSet;
use std::path::Path;
use std::str::FromStr;

use crate::config::{RuntimeKind, suggest_runtime_typo};
use crate::error::{OnefoldError, Result};
use crate::render::normalize_newlines;

const MAX_INLINE_CHARS: usize = 320;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleFrontmatter {
    pub when: String,
    pub inline: Option<String>,
    pub runtimes: Option<Vec<RuntimeKind>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedModule {
    pub frontmatter: ModuleFrontmatter,
    pub body: String,
    pub warnings: Vec<String>,
}

/// Parse a strict flat frontmatter header (`when`, optional `inline`, optional `runtimes`).
///
/// Rules:
/// - Strips a leading UTF-8 BOM and normalizes CRLF to LF.
/// - Only treats a leading `---` as frontmatter when line 2 is either `---` or
///   contains a `key: value` colon, so a Markdown horizontal rule on line 1 is not
///   misinterpreted as malformed frontmatter.
/// - Unknown keys, duplicate keys, empty `when`, overly long `inline`, or empty
///   `runtimes: []` all fail closed.
pub fn parse_module_markdown(raw: &str, path: &Path) -> Result<ParsedModule> {
    let stripped_bom = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let normalized = normalize_newlines(stripped_bom);
    let lines: Vec<&str> = normalized.split('\n').collect();

    if !looks_like_frontmatter(&lines) {
        return Err(OnefoldError::Config(format!(
            "module {} is missing required frontmatter with a `when:` trigger (expected `---\\nwhen: ...\\n---`)",
            path.display()
        )));
    }

    let mut end_idx = None;
    for (idx, line) in lines.iter().enumerate().skip(1) {
        if line.trim() == "---" {
            end_idx = Some(idx);
            break;
        }
    }
    let Some(close_idx) = end_idx else {
        return Err(OnefoldError::Config(format!(
            "module {} has unclosed frontmatter (missing closing `---`)",
            path.display()
        )));
    };

    let mut when: Option<String> = None;
    let mut inline: Option<String> = None;
    let mut runtimes: Option<Vec<RuntimeKind>> = None;
    let mut warnings = Vec::new();

    for (offset, raw_line) in lines[1..close_idx].iter().enumerate() {
        let line_no = offset + 2;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some((raw_key, raw_val)) = trimmed.split_once(':') else {
            return Err(OnefoldError::Config(format!(
                "module {}:{line_no}: expected `key: value` in frontmatter, got `{trimmed}`",
                path.display()
            )));
        };
        let key = raw_key.trim();
        let val = raw_val.trim();

        match key {
            "when" => {
                if when.is_some() {
                    return Err(OnefoldError::Config(format!(
                        "module {}:{line_no}: duplicate `when` key in frontmatter",
                        path.display()
                    )));
                }
                let parsed = parse_scalar_string(val, path, line_no, "when")?;
                when = Some(parsed);
            }
            "inline" => {
                if inline.is_some() {
                    return Err(OnefoldError::Config(format!(
                        "module {}:{line_no}: duplicate `inline` key in frontmatter",
                        path.display()
                    )));
                }
                let parsed = parse_scalar_string(val, path, line_no, "inline")?;
                if parsed.chars().count() > MAX_INLINE_CHARS {
                    return Err(OnefoldError::Config(format!(
                        "module {}:{line_no}: `inline` digest exceeds {MAX_INLINE_CHARS} characters; keep always-loaded axioms crisp and put detail in the module body",
                        path.display()
                    )));
                }
                inline = Some(parsed);
            }
            "runtimes" => {
                if runtimes.is_some() {
                    return Err(OnefoldError::Config(format!(
                        "module {}:{line_no}: duplicate `runtimes` key in frontmatter",
                        path.display()
                    )));
                }
                let parsed = parse_runtime_list(val, path, line_no, &mut warnings)?;
                runtimes = Some(parsed);
            }
            unknown => {
                return Err(OnefoldError::Config(format!(
                    "module {}:{line_no}: unknown frontmatter key `{unknown}` (allowed: when, inline, runtimes; this module may require a newer onefold — installed v{})",
                    path.display(),
                    env!("CARGO_PKG_VERSION")
                )));
            }
        }
    }

    let Some(when_val) = when else {
        return Err(OnefoldError::Config(format!(
            "module {} frontmatter is missing required `when:` trigger",
            path.display()
        )));
    };

    let body_raw = lines[close_idx + 1..].join("\n");
    let body = body_raw.trim_start_matches('\n').trim_end_matches('\n');
    let body = if body.is_empty() {
        String::new()
    } else {
        format!("{body}\n")
    };

    Ok(ParsedModule {
        frontmatter: ModuleFrontmatter {
            when: when_val,
            inline,
            runtimes,
        },
        body,
        warnings,
    })
}

fn looks_like_frontmatter(lines: &[&str]) -> bool {
    if lines.first().map(|l| l.trim()) != Some("---") {
        return false;
    }
    let Some(second) = lines.get(1).map(|l| l.trim()) else {
        return false;
    };
    second == "---" || (!second.starts_with('#') && second.contains(':'))
}

fn parse_scalar_string(raw: &str, path: &Path, line_no: usize, key: &str) -> Result<String> {
    if raw.is_empty() {
        return Err(OnefoldError::Config(format!(
            "module {}:{line_no}: `{key}` must not be empty",
            path.display()
        )));
    }
    let unquoted = if (raw.starts_with('"') && raw.ends_with('"') && raw.len() >= 2)
        || (raw.starts_with('\'') && raw.ends_with('\'') && raw.len() >= 2)
    {
        &raw[1..raw.len() - 1]
    } else {
        raw
    };
    let trimmed = unquoted.trim();
    if trimmed.is_empty() {
        return Err(OnefoldError::Config(format!(
            "module {}:{line_no}: `{key}` must not be empty",
            path.display()
        )));
    }
    Ok(trimmed.to_string())
}

fn parse_runtime_list(
    raw: &str,
    path: &Path,
    line_no: usize,
    warnings: &mut Vec<String>,
) -> Result<Vec<RuntimeKind>> {
    // Allow optional inline `# comment` after `]`, but reject non-comment trailing text.
    let before_comment = match raw.find(']') {
        Some(end) => {
            let trailing = raw[end + 1..].trim();
            if !trailing.is_empty() && !trailing.starts_with('#') {
                return Err(OnefoldError::Config(format!(
                    "module {}:{line_no}: unexpected trailing content after `]` in `runtimes`: `{trailing}`",
                    path.display()
                )));
            }
            &raw[..=end]
        }
        None => raw,
    };
    if !before_comment.starts_with('[') || !before_comment.ends_with(']') {
        return Err(OnefoldError::Config(format!(
            "module {}:{line_no}: `runtimes` must be an inline list like `[codex, claude]`",
            path.display()
        )));
    }
    let inner = &before_comment[1..before_comment.len() - 1].trim();
    if inner.is_empty() {
        return Err(OnefoldError::Config(format!(
            "module {}:{line_no}: `runtimes` must not be empty (omit the key to target all runtimes)",
            path.display()
        )));
    }

    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut unknown_tokens = Vec::new();
    for item in inner.split(',') {
        let token = item.trim().trim_matches(['"', '\'']);
        if token.is_empty() {
            return Err(OnefoldError::Config(format!(
                "module {}:{line_no}: empty entry in `runtimes` list",
                path.display()
            )));
        }
        match RuntimeKind::from_str(token) {
            Ok(rt) => {
                if seen.insert(rt) {
                    out.push(rt);
                }
            }
            Err(_) => {
                if let Some(suggestion) = suggest_runtime_typo(token) {
                    return Err(OnefoldError::Config(format!(
                        "module {}:{line_no}: unknown runtime `{token}` in `runtimes` (did you mean `{suggestion}`?)",
                        path.display()
                    )));
                }
                unknown_tokens.push(token.to_string());
                warnings.push(format!(
                    "module {}:{line_no}: ignoring unknown runtime `{token}` (upgrade onefold if this is a newer runtime)",
                    path.display()
                ));
            }
        }
    }
    if out.is_empty() {
        return Err(OnefoldError::Config(format!(
            "module {}:{line_no}: no recognized runtimes in `runtimes` list ({}); check spelling or upgrade onefold if this module targets a newer runtime",
            path.display(),
            unknown_tokens.join(", ")
        )));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_bom_crlf_frontmatter_with_inline_and_runtimes() {
        let raw = "\u{feff}---\r\nwhen: \"Designing UI: layouts and polish\"\r\ninline: Prefer dense tables over card grids.\r\nruntimes: [codex, claude] # scoped\r\n---\r\n\r\n# Visual taste\r\nDetails here.\r\n";
        let parsed = parse_module_markdown(raw, Path::new("visual.md")).unwrap();
        assert_eq!(parsed.frontmatter.when, "Designing UI: layouts and polish");
        assert_eq!(
            parsed.frontmatter.inline.as_deref(),
            Some("Prefer dense tables over card grids.")
        );
        assert_eq!(
            parsed.frontmatter.runtimes,
            Some(vec![RuntimeKind::Codex, RuntimeKind::Claude])
        );
        assert_eq!(parsed.body, "# Visual taste\nDetails here.\n");
    }

    #[test]
    fn rejects_unknown_keys_and_empty_runtimes() {
        let bad_key = "---\nwhen: Testing\nunknown: foo\n---\nbody\n";
        assert!(parse_module_markdown(bad_key, Path::new("m.md")).is_err());

        let empty_rt = "---\nwhen: Testing\nruntimes: []\n---\nbody\n";
        assert!(parse_module_markdown(empty_rt, Path::new("m.md")).is_err());
    }

    #[test]
    fn line_one_horizontal_rule_is_not_misread_as_frontmatter() {
        let hr = "---\n\n# Heading\n\n---\nBody\n";
        let err = parse_module_markdown(hr, Path::new("hr.md")).unwrap_err();
        assert!(err.to_string().contains("missing required frontmatter"));
    }
}
