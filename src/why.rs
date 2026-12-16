use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::Serialize;

use crate::config::{ANTIGRAVITY_RULE_BYTE_LIMIT, LoadedConfig, RuntimeKind};
use crate::doctor::{TargetHealth, run_doctor};
use crate::env::OnefoldEnv;
use crate::error::Result;
use crate::render::RenderedBundle;
use crate::t3::AntigravityBridgeState;
use crate::targets::{SkippedRuntime, TargetPlan};

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "this", "that", "from", "into", "when", "your", "our", "are",
    "was", "were", "have", "has", "had", "will", "would", "should", "could", "can", "may", "not",
    "but", "all", "any", "only", "make", "use", "using", "about", "just", "some", "new", "one",
    "in", "to", "of", "on", "at", "is", "it", "as", "by", "an", "or", "be", "if", "we", "do", "so",
    "no", "my", "me", "us", "up", "am", "how", "what", "which", "its", "you", "also", "then",
    "than", "does", "did", "need", "want", "please",
];

#[derive(Debug, Clone, Serialize)]
pub struct MatchedModule {
    pub id: String,
    pub layer: String,
    pub when: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline: Option<String>,
    pub source_path: PathBuf,
    pub install_path: PathBuf,
    pub body_bytes: usize,
    pub references_count: usize,
    pub matched_terms: Vec<String>,
    pub asset_health: TargetHealth,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub asset_findings: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub reference_findings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlwaysLoadedInline {
    pub module_id: String,
    pub inline: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WhyRuntimeReport {
    pub runtime: RuntimeKind,
    pub active_on_host: bool,
    pub target_path: PathBuf,
    pub core_bytes: usize,
    pub index_bytes: usize,
    pub existing_user_bytes: usize,
    pub total_projected_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antigravity_headroom: Option<isize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measurement_error: Option<String>,
    pub always_loaded_inlines: Vec<AlwaysLoadedInline>,
    pub matched_modules: Vec<MatchedModule>,
    pub other_discoverable_modules: Vec<String>,
    pub excluded_by_runtime: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WhyReport {
    pub report_schema: u32,
    pub command: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    pub matching_mode: String,
    pub config_dir: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_config_path: Option<PathBuf>,
    pub task: String,
    pub query_terms: Vec<String>,
    pub runtimes: Vec<WhyRuntimeReport>,
    pub skipped_runtimes: Vec<SkippedRuntime>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl WhyReport {
    pub fn format_human(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "onefold why ({} trigger match): \"{}\"\n",
            self.matching_mode, self.task
        ));
        out.push_str(&format!(
            "  query terms: {}\n",
            if self.query_terms.is_empty() {
                "(none)".into()
            } else {
                self.query_terms.join(", ")
            }
        ));

        for rt in &self.runtimes {
            let skipped_tag = if rt.active_on_host {
                ""
            } else {
                " [skipped on this host]"
            };
            out.push_str(&format!(
                "\n[{}] {}{}\n",
                rt.runtime.as_str(),
                rt.target_path.display(),
                skipped_tag
            ));
            let cap = match rt.antigravity_headroom {
                Some(rem) if rem >= 0 => format!(
                    " ({} / {} B Antigravity limit, {rem} B left)",
                    rt.total_projected_bytes, ANTIGRAVITY_RULE_BYTE_LIMIT
                ),
                Some(rem) => format!(
                    " (EXCEEDS Antigravity 24 KB limit by {} B!)",
                    rem.unsigned_abs()
                ),
                None => String::new(),
            };
            out.push_str(&format!(
                "  always loaded: core={} B + index={} B + unmanaged={} B => {} B{}\n",
                rt.core_bytes,
                rt.index_bytes,
                rt.existing_user_bytes,
                rt.total_projected_bytes,
                cap
            ));
            if !rt.always_loaded_inlines.is_empty() {
                out.push_str("  always-inlined axioms:\n");
                for item in &rt.always_loaded_inlines {
                    out.push_str(&format!("    - {}: {}\n", item.module_id, item.inline));
                }
            }

            out.push_str("  matched on-demand modules:\n");
            if rt.matched_modules.is_empty() {
                out.push_str("    (none matched by keywords — agent still sees the full index)\n");
            } else {
                for m in &rt.matched_modules {
                    let refs = if m.references_count > 0 {
                        format!(", +{} ref(s)", m.references_count)
                    } else {
                        String::new()
                    };
                    let health_tag = if m.asset_health != TargetHealth::Ok {
                        format!(" [health: {}]", m.asset_health.as_str())
                    } else {
                        String::new()
                    };
                    out.push_str(&format!(
                        "    - {} [matched: {}]{} -> {} ({} B{})\n",
                        m.id,
                        m.matched_terms.join(", "),
                        health_tag,
                        m.install_path.display(),
                        m.body_bytes,
                        refs
                    ));
                    out.push_str(&format!("        when: {}\n", m.when));
                    for f in &m.asset_findings {
                        out.push_str(&format!("        ! module asset: {f}\n"));
                    }
                    for f in &m.reference_findings {
                        out.push_str(&format!("        ! reference asset: {f}\n"));
                    }
                }
            }

            if !rt.other_discoverable_modules.is_empty() {
                out.push_str(&format!(
                    "  other discoverable modules: {}\n",
                    rt.other_discoverable_modules.join(", ")
                ));
            }
            if !rt.excluded_by_runtime.is_empty() {
                out.push_str(&format!(
                    "  excluded by runtime scope: {}\n",
                    rt.excluded_by_runtime.join(", ")
                ));
            }
            if !rt.warnings.is_empty() {
                out.push_str("  dropped / shadowed / live warnings:\n");
                for w in &rt.warnings {
                    out.push_str(&format!("    ! {w}\n"));
                }
            }
        }

        if !self.skipped_runtimes.is_empty() {
            let omitted: Vec<String> = self
                .skipped_runtimes
                .iter()
                .filter(|s| !self.runtimes.iter().any(|r| r.runtime == s.runtime))
                .map(|s| format!("{} ({})", s.runtime.as_str(), s.reason))
                .collect();
            if !omitted.is_empty() {
                out.push_str(&format!(
                    "\nskipped on this host: {} (pass --runtime <name> to inspect anyway)\n",
                    omitted.join(", ")
                ));
            }
        }

        if !self.warnings.is_empty() {
            out.push_str("\nwarnings:\n");
            for w in &self.warnings {
                out.push_str(&format!("  ! {w}\n"));
            }
        }

        out
    }
}

pub fn run_why(
    env: &OnefoldEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
    runtime_filter: Option<RuntimeKind>,
    task: &str,
) -> Result<WhyReport> {
    let query_terms = tokenize(task);
    let doctor = run_doctor(env, loaded, bundle, target_plan, false)?;
    let budget_rows = bundle.budget_rows(env, runtime_filter);
    let active_runtimes: BTreeSet<RuntimeKind> =
        target_plan.targets.iter().map(|t| t.runtime).collect();

    let mut runtimes = Vec::new();
    let mut overall_ok = true;
    for row in budget_rows {
        let active_on_host = active_runtimes.contains(&row.runtime);
        if runtime_filter.is_none() && !active_runtimes.is_empty() && !active_on_host {
            continue;
        }
        let mut always_loaded_inlines = Vec::new();
        let mut matched_modules = Vec::new();
        let mut other_discoverable_modules = Vec::new();
        let mut excluded_by_runtime = Vec::new();
        let mut warnings = Vec::new();

        if let Some(ref err) = row.measurement_error {
            warnings.push(format!(
                "existing target could not be measured accurately: {err}"
            ));
        }

        for m in &bundle.modules {
            if !m.applies_to(row.runtime) {
                excluded_by_runtime.push(m.id.clone());
                continue;
            }
            if let Some(ref axiom) = m.inline {
                always_loaded_inlines.push(AlwaysLoadedInline {
                    module_id: m.id.clone(),
                    inline: axiom.clone(),
                });
            }

            let matched = match_module(&query_terms, &m.id, &m.when, m.inline.as_deref());
            if !matched.is_empty() {
                let (asset_health, asset_findings) = doctor
                    .assets
                    .iter()
                    .find(|a| a.key == m.id)
                    .map(|a| (a.health, a.findings.clone()))
                    .unwrap_or((
                        TargetHealth::Missing,
                        vec!["installed asset missing".into()],
                    ));

                let ref_prefix = format!("{}/references/", m.id);
                let mut reference_findings = Vec::new();
                for a in &doctor.assets {
                    if a.key.starts_with(&ref_prefix) && a.health != TargetHealth::Ok {
                        let detail = if a.findings.is_empty() {
                            a.health.as_str().to_string()
                        } else {
                            format!("{} ({})", a.health.as_str(), a.findings.join("; "))
                        };
                        reference_findings.push(format!("{}: {detail}", a.key));
                    }
                }

                if active_on_host && asset_health != TargetHealth::Ok {
                    overall_ok = false;
                    warnings.push(format!(
                        "matched module '{}' installed asset is `{}` ({}) — verify with `onefold doctor` before trusting {}",
                        m.id,
                        asset_health.as_str(),
                        if asset_findings.is_empty() {
                            "unhealthy".to_string()
                        } else {
                            asset_findings.join("; ")
                        },
                        m.install_path.display()
                    ));
                }
                if active_on_host && !reference_findings.is_empty() {
                    overall_ok = false;
                    warnings.push(format!(
                        "matched module '{}' has unhealthy reference assets: {}",
                        m.id,
                        reference_findings.join(", ")
                    ));
                }

                matched_modules.push(MatchedModule {
                    id: m.id.clone(),
                    layer: m.layer_label.clone(),
                    when: m.when.clone(),
                    inline: m.inline.clone(),
                    source_path: m.source_path.clone(),
                    install_path: m.install_path.clone(),
                    body_bytes: m.raw_content.len(),
                    references_count: m.references.len(),
                    matched_terms: matched,
                    asset_health,
                    asset_findings,
                    reference_findings,
                });
            } else {
                other_discoverable_modules.push(m.id.clone());
            }
        }

        matched_modules.sort_by(|a, b| {
            b.matched_terms
                .len()
                .cmp(&a.matched_terms.len())
                .then_with(|| a.id.cmp(&b.id))
        });

        if let Some(doc_row) = doctor.targets.iter().find(|t| t.runtime == row.runtime) {
            if doc_row.health != TargetHealth::Ok || !doc_row.findings.is_empty() {
                overall_ok = false;
                if doc_row.health != TargetHealth::Ok {
                    let action_hint = match doc_row.health {
                        TargetHealth::Tampered | TargetHealth::Conflict => {
                            "inspect with `onefold doctor` / `onefold install --diff`"
                        }
                        _ => "run `onefold doctor` / `onefold install --apply`",
                    };
                    warnings.push(format!(
                        "live install state is `{}` — {action_hint}",
                        doc_row.health.as_str()
                    ));
                }
            }
            for f in &doc_row.findings {
                warnings.push(f.clone());
            }
        }
        if active_on_host
            && row.runtime == RuntimeKind::Antigravity
            && let Some(ref t3) = target_plan.t3
        {
            for home in &t3.antigravity_homes {
                if home.state != AntigravityBridgeState::Linked {
                    if !loaded.host_disabled_antigravity_link {
                        overall_ok = false;
                    }
                    warnings.push(format!(
                        "T3 Antigravity home {} is not linked ({})",
                        home.agents_link_path.display(),
                        home.state.label()
                    ));
                }
            }
        }

        runtimes.push(WhyRuntimeReport {
            runtime: row.runtime,
            active_on_host,
            target_path: row.target_path,
            core_bytes: row.core_bytes,
            index_bytes: row.index_bytes,
            existing_user_bytes: row.existing_user_bytes,
            total_projected_bytes: row.total_projected_bytes,
            antigravity_headroom: row.antigravity_headroom,
            measurement_error: row.measurement_error,
            always_loaded_inlines,
            matched_modules,
            other_discoverable_modules,
            excluded_by_runtime,
            warnings,
        });
    }

    Ok(WhyReport {
        report_schema: 1,
        command: "why".to_string(),
        onefold_version: env!("CARGO_PKG_VERSION").to_string(),
        os: std::env::consts::OS.to_string(),
        ok: overall_ok,
        matching_mode: "heuristic".to_string(),
        config_dir: env.config_dir.clone(),
        host_config_path: loaded.host_config_path.clone(),
        task: task.to_string(),
        query_terms,
        runtimes,
        skipped_runtimes: target_plan.skipped.clone(),
        warnings: doctor.warnings,
    })
}

fn tokenize(text: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for raw in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        let lower = raw.to_ascii_lowercase();
        if lower.len() < 2 || STOP_WORDS.contains(&lower.as_str()) {
            continue;
        }
        if seen.insert(lower.clone()) {
            out.push(lower);
        }
    }
    out
}

fn match_module(query_terms: &[String], id: &str, when: &str, inline: Option<&str>) -> Vec<String> {
    let mut haystack = tokenize(id);
    haystack.extend(tokenize(when));
    if let Some(i) = inline {
        haystack.extend(tokenize(i));
    }

    let mut matched = Vec::new();
    for q in query_terms {
        let hit = haystack.iter().any(|h| terms_match(q, h));
        if hit {
            matched.push(q.clone());
        }
    }
    matched
}

fn terms_match(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let sa = simple_stem(a);
    let sb = simple_stem(b);
    if sa == sb && sa.len() >= 3 {
        return true;
    }
    sa.len() >= 4 && sb.len() >= 4 && (sa.starts_with(sb) || sb.starts_with(sa))
}

fn simple_stem(word: &str) -> &str {
    for suffix in ["ing", "ed", "es", "s"] {
        if word.len() >= suffix.len() + 3
            && let Some(stem) = word.strip_suffix(suffix)
        {
            return stem;
        }
    }
    word
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stems_and_matches_task_terms_cleanly() {
        let q = tokenize("restyle the settings UI layout");
        let hits = match_module(
            &q,
            "visual",
            "Designing, building, or reviewing user-facing UI, layouts, or visual polish",
            None,
        );
        assert!(hits.contains(&"ui".to_string()));
        assert!(hits.contains(&"layout".to_string()));
    }

    #[test]
    fn ignores_two_letter_filler_words_while_keeping_short_technical_terms() {
        let q = tokenize("fix a typo in CI");
        assert_eq!(q, vec!["fix", "typo", "ci"]);

        let filler_only = tokenize("in to of on at is it or by as an be if");
        assert!(filler_only.is_empty());

        let onefold_hits = match_module(
            &q,
            "onefold",
            "Updating global agent rules, modules, or byte budgets",
            Some("Edit shared judgment in ~/.config/onefold/ and run onefold install --apply."),
        );
        assert!(onefold_hits.is_empty());
    }
}
