use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::Serialize;

use crate::config::{LoadedConfig, RuntimeKind};
use crate::env::KithEnv;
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

#[derive(Debug, Clone)]
pub struct TargetPlan {
    pub targets: Vec<RuntimeTarget>,
    pub t3: Option<T3Discovery>,
    pub custom_home_warnings: Vec<CustomHomeWarning>,
}

/// Resolve canonical deduplicated install targets from the user's manifest
/// plus optional read-only T3 provider discovery.
///
/// Crucially:
/// - `kith` writes only to canonical shared runtime homes (`~/.codex`, `~/.claude`,
///   `~/.config/opencode`, `~/.gemini/config`, `~/.grok`).
/// - Codex shadow homes under `~/.t3/userdata/providers/codex/*/shadow` are NEVER
///   write targets (replacing a symlink there with a regular file breaks T3 Codex startup).
/// - Custom per-instance `homePath`s discovered in T3 are surfaced as explicit warnings
///   rather than silently overwritten.
pub fn resolve_targets(env: &KithEnv, loaded: &LoadedConfig) -> TargetPlan {
    let mut seen_paths = BTreeSet::new();
    let mut targets = Vec::new();

    for &runtime in &loaded.manifest.runtimes {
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

    let t3 = if loaded.manifest.t3.discover {
        Some(discover_t3(env, &loaded.effective_t3_state_dir))
    } else {
        None
    };

    let mut custom_home_warnings = Vec::new();
    if let Some(ref disc) = t3 {
        for inst in &disc.instances {
            if !inst.enabled {
                continue;
            }
            if let Some(ref custom) = inst.custom_home_path {
                let default_home = inst.runtime.default_config_home(&env.home_dir);
                if custom != &default_home {
                    custom_home_warnings.push(CustomHomeWarning {
                        instance_id: inst.id.clone(),
                        runtime: inst.runtime,
                        custom_home_path: custom.clone(),
                    });
                }
            }
        }
    }

    TargetPlan {
        targets,
        t3,
        custom_home_warnings,
    }
}
