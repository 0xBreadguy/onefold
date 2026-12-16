use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::config::{LoadedConfig, RuntimeKind};
use crate::env::OnefoldEnv;
use crate::t3::{T3Discovery, discover_t3};

#[derive(Debug, Clone, Serialize)]
pub struct RuntimeTarget {
    pub runtime: RuntimeKind,
    pub config_home: PathBuf,
    pub instruction_path: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct CustomHomeWarning {
    pub instance_id: String,
    pub runtime: RuntimeKind,
    pub custom_home_path: PathBuf,
}

#[derive(Debug, Clone, Serialize)]
pub struct SkippedRuntime {
    pub runtime: RuntimeKind,
    pub config_home: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct TargetPlan {
    pub targets: Vec<RuntimeTarget>,
    pub skipped: Vec<SkippedRuntime>,
    pub t3: Option<T3Discovery>,
    pub custom_home_warnings: Vec<CustomHomeWarning>,
}

/// Resolve canonical deduplicated install targets from the user's manifest,
/// optional `<data_dir>/host.toml`, host presence gating, and read-only T3 discovery.
///
/// Crucially:
/// - `onefold` writes to canonical shared runtime homes (`~/.codex`, `~/.claude`,
///   `~/.config/opencode`, `~/.gemini/config`, `~/.cursor/rules/onefold.mdc`, plus opt-in
///   `~/.grok`, `~/.pi/agent`, `~/.kiro/steering/onefold.md`) and any host-local
///   `[[extra_homes]]` explicitly declared in `<data_dir>/host.toml`.
/// - By default, runtimes are presence-gated: a runtime is targeted only if its
///   config home directory exists on this host or T3 discovery finds an enabled
///   provider instance / profile home for it. `onefold` never creates unused runtime
///   directories on headless or single-tool machines.
/// - Setting `runtimes = [...]` in `<data_dir>/host.toml` explicitly overrides
///   presence gating (useful to pre-seed a runtime before its first launch).
/// - Codex shadow homes under `~/.t3/userdata/providers/codex/*/shadow` are NEVER
///   write targets (replacing a symlink there with a regular file breaks T3 Codex startup).
/// - Custom per-instance `homePath`s discovered in T3 are surfaced as explicit warnings
///   rather than silently overwritten.
pub fn resolve_targets(env: &OnefoldEnv, loaded: &LoadedConfig) -> TargetPlan {
    let t3 = if loaded.manifest.t3.discover {
        Some(discover_t3(env, &loaded.effective_t3_state_dir))
    } else {
        None
    };

    let mut seen_paths = BTreeSet::new();
    let mut targets = Vec::new();
    let mut skipped = Vec::new();

    if let Some(ref explicit) = loaded.host_runtimes_override {
        for &runtime in explicit {
            let config_home = runtime.default_config_home(&env.home_dir);
            let instruction_path = runtime.default_instruction_path(&env.home_dir);
            if seen_paths.insert(instruction_path.clone()) {
                targets.push(RuntimeTarget {
                    runtime,
                    config_home,
                    instruction_path,
                });
            }
        }
        for &runtime in &loaded.manifest.runtimes {
            if !explicit.contains(&runtime) {
                skipped.push(SkippedRuntime {
                    runtime,
                    config_home: runtime.default_config_home(&env.home_dir),
                    reason: format!(
                        "excluded by `runtimes` in {}",
                        env.host_config_path().display()
                    ),
                });
            }
        }
    } else {
        for &runtime in &loaded.manifest.runtimes {
            let config_home = runtime.default_config_home(&env.home_dir);
            if loaded.host_skip_runtimes.contains(&runtime) {
                skipped.push(SkippedRuntime {
                    runtime,
                    config_home,
                    reason: format!(
                        "skipped by `skip_runtimes` in {}",
                        env.host_config_path().display()
                    ),
                });
                continue;
            }
            if !is_runtime_present(runtime, &config_home, t3.as_ref()) {
                skipped.push(SkippedRuntime {
                    runtime,
                    config_home: config_home.clone(),
                    reason: format!(
                        "runtime home {} not found (launch {} once, create the directory, or set `runtimes` in {})",
                        config_home.display(),
                        runtime,
                        env.host_config_path().display()
                    ),
                });
                continue;
            }
            let instruction_path = runtime.default_instruction_path(&env.home_dir);
            if seen_paths.insert(instruction_path.clone()) {
                targets.push(RuntimeTarget {
                    runtime,
                    config_home,
                    instruction_path,
                });
            }
        }
    }

    // Include any host-local `[[extra_homes]]` declared in `host.toml` (for multi-account
    // launchers or T3 custom `homePath` profiles), deduplicated by instruction path.
    for extra in &loaded.host_extra_homes {
        if seen_paths.insert(extra.instruction_path.clone()) {
            targets.push(RuntimeTarget {
                runtime: extra.runtime,
                config_home: extra.config_home.clone(),
                instruction_path: extra.instruction_path.clone(),
            });
        }
    }

    let mut custom_home_warnings = Vec::new();
    let mut seen_custom_warnings = BTreeSet::new();
    if let Some(ref disc) = t3 {
        for inst in &disc.instances {
            if !inst.enabled {
                continue;
            }
            if let Some(ref custom) = inst.custom_home_path {
                let default_home = inst.runtime.default_config_home(&env.home_dir);
                let custom_instr = inst.runtime.instruction_path_for_home(custom);
                if custom != &default_home
                    && !seen_paths.contains(&custom_instr)
                    && seen_custom_warnings.insert((inst.id.clone(), custom.clone()))
                {
                    custom_home_warnings.push(CustomHomeWarning {
                        instance_id: inst.id.clone(),
                        runtime: inst.runtime,
                        custom_home_path: custom.clone(),
                    });
                }
            }
            for env_ov in &inst.env_home_overrides {
                if let Some(ref custom) = env_ov.path {
                    let default_home = env_ov.runtime.default_config_home(&env.home_dir);
                    let custom_instr = env_ov.runtime.instruction_path_for_home(custom);
                    if custom != &default_home
                        && !seen_paths.contains(&custom_instr)
                        && seen_custom_warnings.insert((inst.id.clone(), custom.clone()))
                    {
                        custom_home_warnings.push(CustomHomeWarning {
                            instance_id: inst.id.clone(),
                            runtime: env_ov.runtime,
                            custom_home_path: custom.clone(),
                        });
                    }
                }
            }
        }
    }

    TargetPlan {
        targets,
        skipped,
        t3,
        custom_home_warnings,
    }
}

fn is_runtime_present(runtime: RuntimeKind, config_home: &Path, t3: Option<&T3Discovery>) -> bool {
    if config_home.is_dir() {
        return true;
    }
    if let Some(disc) = t3 {
        // T3 Code retired its legacy `grok` ACP adapter in favor of `cursor` (displayed as
        // Grok Build), but older settings.json files often retain `"grok": {"enabled": true}`.
        // Require `~/.grok/` on disk for opt-in standalone `grok` rather than letting a retired
        // T3 settings entry recreate `~/.grok/`.
        if runtime != RuntimeKind::Grok
            && disc
                .instances
                .iter()
                .any(|inst| inst.enabled && inst.runtime == runtime)
        {
            return true;
        }
        if runtime == RuntimeKind::Antigravity && !disc.antigravity_homes.is_empty() {
            return true;
        }
        if runtime == RuntimeKind::Codex && !disc.codex_shadows.is_empty() {
            return true;
        }
    }
    false
}
