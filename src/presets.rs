use std::borrow::Cow;

use crate::config::RuntimeKind;

const SKILL_SOURCE: &str = include_str!("../skills/onefold/SKILL.md");

pub struct StarterBundle {
    pub manifest_toml: String,
    pub core_md: &'static str,
    pub example_files: Vec<(&'static str, Cow<'static, str>)>,
}

pub fn build_starter(
    runtimes: &[RuntimeKind],
    link_antigravity: bool,
    include_examples: bool,
) -> StarterBundle {
    let runtime_list = runtimes
        .iter()
        .map(|r| format!("\"{}\"", r.as_str()))
        .collect::<Vec<_>>()
        .join(", ");

    let manifest_toml = format!(
        r#"schema = 1
runtimes = [{runtime_list}]

# Flat, content-only overlays (local onefold.toml always retains install authority):
# [[overlays]]
# path = "~/private-onefold"
# allow_override = false

[t3]
discover = true
link_antigravity = {link_antigravity}
"#
    );

    let example_files = if include_examples {
        vec![
            ("modules/engineering.md", Cow::Borrowed(EXAMPLE_ENGINEERING)),
            ("modules/writing.md", Cow::Borrowed(EXAMPLE_WRITING)),
            (
                "modules/visual/module.md",
                Cow::Borrowed(EXAMPLE_VISUAL_MODULE),
            ),
            (
                "modules/visual/references/examples.md",
                Cow::Borrowed(EXAMPLE_VISUAL_REFERENCES),
            ),
            (
                "modules/onefold.md",
                Cow::Owned(build_onefold_operator_module()),
            ),
        ]
    } else {
        Vec::new()
    };

    StarterBundle {
        manifest_toml,
        core_md: NEUTRAL_CORE,
        example_files,
    }
}

fn build_onefold_operator_module() -> String {
    let body = strip_leading_frontmatter(SKILL_SOURCE).trim_start_matches('\n');
    format!(
        "---\nwhen: Inspecting, updating, diffing, or auditing the user's persistent onefold instructions, taste modules, or multi-machine setup\ninline: Edit shared rules in ~/.config/onefold/ and host overrides in ~/.local/share/onefold/host.toml; run `onefold install --diff` before `--apply` and verify with `onefold doctor --json`.\n---\n\n{body}"
    )
}

fn strip_leading_frontmatter(raw: &str) -> &str {
    let normalized = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let Some(rest) = normalized
        .strip_prefix("---\r\n")
        .or_else(|| normalized.strip_prefix("---\n"))
    else {
        return normalized;
    };
    if let Some(idx) = rest.find("\n---\n") {
        &rest[idx + 5..]
    } else if let Some(idx) = rest.find("\r\n---\r\n") {
        &rest[idx + 7..]
    } else {
        normalized
    }
}

const NEUTRAL_CORE: &str = r#"# Core context

Keep this file lean—it is loaded on every turn across every enabled runtime. Put domain-specific judgment, aesthetics, and detailed examples into `modules/`.

- Lead with the outcome, verification status, and any real uncertainty.
- Inspect the repository and existing files before asking the user to repeat context.
- Preserve existing work and unrelated edits. Ask before destructive or external actions that are not already authorized.
- Verify changes against actual command exit codes and observable behavior rather than assumptions.
"#;

const EXAMPLE_ENGINEERING: &str = r#"---
when: Designing architecture, refactoring modules, or reviewing code changes
inline: Introduce an abstraction only when independent implementations actually vary; keep tests focused on behavior rather than mirroring implementation details.
---

# Engineering taste

Edit this module to reflect how *you* judge code quality. Each rule works best when it states a **preference**, **rationale**, **exception**, and **concrete comparison**.

## Abstractions & boundaries
- **Preference:** Keep cohesive logic direct until a second real implementation needs polymorphism.
- **Rationale:** Single-implementation traits, DI wrappers, and speculative layers add indirection for both humans and agents.
- **Exception:** Create a boundary up front when crossing process, network, or untrusted-plugin walls.
- **Comparison:**
  - *Avoid:* `UserService` -> `UserRepositoryTrait` -> `PostgresUserRepository` for one SQLite table.
  - *Prefer:* A plain `users.rs` module with clear functions taking `&Connection`.

## Verification
- **Preference:** Run the smallest meaningful check set that exercises the changed behavior, and judge checks strictly by their final numeric exit code.
- **Rationale:** Broad reruns waste time; masked exit codes (`cmd | tail`, `cmd || true`) hide broken builds.
- **Exception:** Run full integration checks when changing shared schemas, auth boundaries, or build/release configuration.
"#;

const EXAMPLE_WRITING: &str = r#"---
when: Writing READMEs, technical explanations, commit messages, PR descriptions, or UI copy
inline: Lead with the concrete outcome; lead with uncertainty when evidence is incomplete; prefer plain verbs over corporate filler.
---

# Writing taste

## Structure & candor
- **Preference:** Put the answer, change, or recommendation in the first sentence, then show the evidence.
- **Rationale:** Readers scan for the decision first and only read deeper when they need the mechanism.
- **Exception:** When a claim is unverified or blocked, lead with the exact gap rather than burying it in a caveat.
- **Comparison:**
  - *Avoid:* "After conducting a comprehensive analysis of the various configuration layers, we have identified an opportunity to streamline..."
  - *Prefer:* "Cut MCP config sync from v1: T3 Code already manages cross-provider MCP servers natively."

## Interface copy
- **Preference:** Name what actually happened and the next concrete step.
- **Rationale:** Generic "Something went wrong" messages force users to guess.
- **Exception:** Never leak secrets, tokens, or internal stack traces into user-facing copy.
"#;

const EXAMPLE_VISUAL_MODULE: &str = r#"---
when: Designing, building, or reviewing user-facing UI, landing pages, dashboards, or visual layouts
inline: Prefer dense tables for repeated comparison over card grids; lock one coherent visual direction before coding and verify rendered output directly.
---

# Visual & interface taste

See `references/examples.md` alongside this file for concrete before/after comparisons (and add your own annotated screenshots or code snippets there).

## Information density & layout
- **Preference:** Use aligned tables or tight lists when comparing repeated items; reserve cards for items that genuinely need independent visual hierarchy.
- **Rationale:** Repeated identical cards waste viewport height and make scanning across attributes slow.
- **Exception:** Media-first grids (video posters, photo galleries) where visual recognition is the primary scan key.

## Typography & color
- **Preference:** Establish one restrained palette and clear type scale before styling individual components.
- **Rationale:** Ad-hoc gradients, drop shadows, and competing accents create generic "AI template" clutter.
- **Exception:** Match an existing brand or design system whenever one is already established in the repository.
"#;

const EXAMPLE_VISUAL_REFERENCES: &str = r#"# Visual taste examples

Examples calibrate taste better than adjectives. Replace or extend these with screenshots, component snippets, and links from projects you admire.

## Example 1: Settings / status overview
- **Before (avoid):** Four equal-width rounded cards with large icons, pastel gradients, and redundant subtitles repeating the title.
- **After (prefer):** One clean key/value table with monospace alignment for hashes/paths, muted labels, and high-contrast status only where action is required.

## Example 2: Adding visual references
- Drop annotated `.png` or `.webp` screenshots into this `references/` directory alongside a short text caption here explaining *what* to borrow and *what* to leave behind (so text-only runtimes still get the lesson).
"#;
