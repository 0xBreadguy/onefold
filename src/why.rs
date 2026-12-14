use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::Serialize;

use crate::config::{ANTIGRAVITY_RULE_BYTE_LIMIT, LoadedConfig, RuntimeKind};
use crate::doctor::{TargetHealth, run_doctor};
use crate::env::KithEnv;
use crate::error::Result;
use crate::render::RenderedBundle;
use crate::t3::AntigravityBridgeState;
use crate::targets::TargetPlan;

const STOP_WORDS: &[&str] = &[
    "the", "and", "for", "with", "this", "that", "from", "into", "when", "your", "our", "are",
    "was", "were", "have", "has", "had", "will", "would", "should", "could", "can", "may", "not",
    "but", "all", "any", "only", "make", "use", "using", "about", "just", "some", "new", "one",
];

#[derive(Debug, Clone, Serialize)]
pub struct MatchedModule {
    pub id: String,
    pub when: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline: Option<String>,
    pub install_path: PathBuf,
    pub body_bytes: usize,
    pub references_count: usize,
    pub matched_terms: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AlwaysLoadedInline {
    pub module_id: String,
    pub inline: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WhyRuntimeReport {
    pub runtime: RuntimeKind,
    pub target_path: PathBuf,
    pub core_bytes: usize,
    pub index_bytes: usize,
    pub existing_user_bytes: usize,
    pub total_projected_bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antigravity_headroom: Option<isize>,
    pub always_loaded_inlines: Vec<AlwaysLoadedInline>,
    pub matched_modules: Vec<MatchedModule>,
    pub other_discoverable_modules: Vec<String>,
    pub excluded_by_runtime: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WhyReport {
    pub task: String,
    pub query_terms: Vec<String>,
    pub runtimes: Vec<WhyRuntimeReport>,
}

impl WhyReport {
    pub fn format_human(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("kith why: \"{}\"\n", self.task));
        out.push_str(&format!(
            "  query terms: {}\n",
            if self.query_terms.is_empty() {
                "(none)".into()
            } else {
                self.query_terms.join(", ")
            }
        ));

        for rt in &self.runtimes {
            out.push_str(&format!(
                "\n[{}] {}\n",
                rt.runtime.as_str(),
                rt.target_path.display()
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
                    out.push_str(&format!(
                        "    - {} [matched: {}] -> {} ({} B{})\n",
                        m.id,
                        m.matched_terms.join(", "),
                        m.install_path.display(),
                        m.body_bytes,
                        refs
                    ));
                    out.push_str(&format!("        when: {}\n", m.when));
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

        out
    }
}

pub fn run_why(
    env: &KithEnv,
    loaded: &LoadedConfig,
    bundle: &RenderedBundle,
    target_plan: &TargetPlan,
    runtime_filter: Option<RuntimeKind>,
    task: &str,
) -> Result<WhyReport> {
    let query_terms = tokenize(task);
    let doctor = run_doctor(env, loaded, bundle, target_plan, false)?;
    let budget_rows = bundle.budget_rows(env, runtime_filter);

    let mut runtimes = Vec::new();
    for row in budget_rows {
        let mut always_loaded_inlines = Vec::new();
        let mut matched_modules = Vec::new();
        let mut other_discoverable_modules = Vec::new();
        let mut excluded_by_runtime = Vec::new();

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
                matched_modules.push(MatchedModule {
                    id: m.id.clone(),
                    when: m.when.clone(),
                    inline: m.inline.clone(),
                    install_path: m.install_path.clone(),
                    body_bytes: m.raw_content.len(),
                    references_count: m.references.len(),
                    matched_terms: matched,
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

        let mut warnings = Vec::new();
        if let Some(doc_row) = doctor.targets.iter().find(|t| t.runtime == row.runtime) {
            if doc_row.health != TargetHealth::Ok {
                warnings.push(format!(
                    "live install state is `{:?}` — run `kith doctor` / `kith install --apply`",
                    doc_row.health
                ));
            }
            for f in &doc_row.findings {
                warnings.push(f.clone());
            }
        }
        if row.runtime == RuntimeKind::Antigravity
            && let Some(ref t3) = target_plan.t3
        {
            for home in &t3.antigravity_homes {
                if home.state != AntigravityBridgeState::Linked {
                    warnings.push(format!(
                        "T3 Antigravity home {} is not linked ({:?})",
                        home.agents_link_path.display(),
                        home.state
                    ));
                }
            }
        }

        runtimes.push(WhyRuntimeReport {
            runtime: row.runtime,
            target_path: row.target_path,
            core_bytes: row.core_bytes,
            index_bytes: row.index_bytes,
            existing_user_bytes: row.existing_user_bytes,
            total_projected_bytes: row.total_projected_bytes,
            antigravity_headroom: row.antigravity_headroom,
            always_loaded_inlines,
            matched_modules,
            other_discoverable_modules,
            excluded_by_runtime,
            warnings,
        });
    }

    Ok(WhyReport {
        task: task.to_string(),
        query_terms,
        runtimes,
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
}
