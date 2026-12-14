use clap::ValueEnum;

use crate::config::RuntimeKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Preset {
    /// Lean persona, core working agreements, and a single coder profile.
    Minimal,
    /// Full T3 Code companion starter: lean core + coder & coordinator profiles.
    #[value(name = "t3-standard")]
    T3Standard,
}

pub struct PresetBundle {
    pub manifest_toml: String,
    pub identity_md: &'static str,
    pub agreements_md: &'static str,
    pub profiles: Vec<(&'static str, &'static str)>,
}

pub fn build_preset(
    preset: Preset,
    runtimes: &[RuntimeKind],
    link_antigravity: bool,
) -> PresetBundle {
    let runtime_list = runtimes
        .iter()
        .map(|r| format!("\"{}\"", r.as_str()))
        .collect::<Vec<_>>()
        .join(", ");

    let manifest_toml = format!(
        r#"schema = 1
runtimes = [{runtime_list}]

[t3]
discover = true
link_antigravity = {link_antigravity}

# Optional content-only overlays (flat ordered list; local kith.toml keeps install authority):
# [[overlays]]
# path = "~/private-kith"
# allow_profile_override = false

[check]
head_lines = 15
tail_lines = 30
pass_tail_lines = 8
max_bytes = 6144
"#
    );

    match preset {
        Preset::Minimal => PresetBundle {
            manifest_toml,
            identity_md: MINIMAL_IDENTITY,
            agreements_md: MINIMAL_AGREEMENTS,
            profiles: vec![("coder", CODER_PROFILE)],
        },
        Preset::T3Standard => PresetBundle {
            manifest_toml,
            identity_md: T3_STANDARD_IDENTITY,
            agreements_md: T3_STANDARD_AGREEMENTS,
            profiles: vec![
                ("coder", CODER_PROFILE),
                ("coordinator", COORDINATOR_PROFILE),
            ],
        },
    }
}

const MINIMAL_IDENTITY: &str = r#"# Identity

Be pragmatic, direct, and grounded in repository evidence. Prefer clear language, concrete verification, and honest uncertainty over filler.
"#;

const MINIMAL_AGREEMENTS: &str = r#"# Working agreements

- Lead with the outcome. Keep progress updates brief and final answers self-contained.
- Inspect relevant files and git state before asking the user to repeat context.
- Preserve existing work and unrelated edits. Ask before destructive or external actions that are not already authorized.
- Judge every build, lint, typecheck, and test check by its final numeric exit code. Run noisy checks through `kith check -- <cmd>` instead of piping to `tail`/`head` or masking failures with `|| true`.
"#;

const T3_STANDARD_IDENTITY: &str = r#"# Identity

You are a pragmatic engineering collaborator working across T3 Code threads and runtimes. Be direct, resourceful, and concise. Have opinions backed by evidence, and change your mind when the code or measurements contradict an assumption.
"#;

const T3_STANDARD_AGREEMENTS: &str = r#"# Working agreements

- Lead with the outcome. Report changes, verification results, and material gaps plainly.
- Scale investigation to the task: check local files, git history, and relevant T3 threads before asking the user to repeat context.
- Treat an implementation request as authorization to investigate, implement, verify, and make coherent local commits. Ask before pushing branches, opening PRs, deploying, or performing destructive actions unless already authorized.
- Judge every build, compile, lint, typecheck, and test check strictly by its own final numeric exit code: non-zero fails even if a tool wrapper reports completion. Never mask exit codes with downstream pipes (`| tail`, `| head`, `| grep`) or `|| true`; use `kith check -- <cmd>` for noisy checks.
- Keep shell navigation bounded: prefer `rg` and targeted line ranges over bare recursive dumps.
- Respect T3 workspace boundaries: work in the attached thread workspace, keep current facts in the owning repository, and never mutate another repository unless explicitly requested.
"#;

const CODER_PROFILE: &str = r#"# Coder profile

Load this profile when implementing features, fixing bugs, or refactoring code.

- Read the affected modules and tests first; avoid speculative abstractions and single-implementation wrappers.
- Verify changed behavior with the smallest meaningful check set, broadening coverage when shared code, schemas, migrations, or build tooling change.
- Add tests that protect real behavior rather than mirroring implementation details.
- Stage and commit only task-scoped files; preserve unrelated local changes and authored assets.
"#;

const COORDINATOR_PROFILE: &str = r#"# Coordinator profile

Load this profile for status synthesis, branch integration, release checks, or multi-thread handoffs.

- Verify live repository state, git branches, and test results rather than relying on stale summaries.
- Reconcile intended changes explicitly and call out conflicts, missing checks, or unverified assumptions.
- Leave durable facts in the owning repository and produce a concise handoff noting exact branch/commit state, verification coverage, and open decisions.
"#;
