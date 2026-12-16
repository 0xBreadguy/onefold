use std::path::{Path, PathBuf};

use crate::error::{OnefoldError, Result};

/// Resolved filesystem roots for a `onefold` invocation.
///
/// Keeping all roots explicit lets CLI flags, environment variables, and
/// integration tests run hermetically without touching the host's real `$HOME`.
#[derive(Debug, Clone)]
pub struct OnefoldEnv {
    pub home_dir: PathBuf,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub t3_state_dir: PathBuf,
    /// True when `--t3-state-dir` or `ONEFOLD_T3_STATE_DIR` was explicitly passed, so
    /// CLI/env precedence wins over `[t3] state_dir` in `onefold.toml` / `host.toml`.
    pub t3_state_dir_explicit: bool,
}

impl OnefoldEnv {
    pub fn resolve(
        home_override: Option<&Path>,
        config_override: Option<&Path>,
        data_override: Option<&Path>,
        t3_state_override: Option<&Path>,
    ) -> Result<Self> {
        let home_dir = if let Some(p) = home_override {
            absolutize_path(p)?
        } else if let Ok(v) = std::env::var("ONEFOLD_HOME") {
            absolutize_path(Path::new(&v))?
        } else {
            dirs::home_dir()
                .ok_or_else(|| OnefoldError::Config("could not determine home directory".into()))?
        };

        let config_dir = if let Some(p) = config_override {
            absolutize_path(&expand_tilde(p, &home_dir))?
        } else if let Ok(v) = std::env::var("ONEFOLD_CONFIG_DIR") {
            absolutize_path(&expand_tilde(Path::new(&v), &home_dir))?
        } else {
            // Keep `~/.config/onefold` consistent across Linux & macOS; on Windows use
            // `%APPDATA%\onefold` only when no explicit home override is supplied.
            #[cfg(windows)]
            {
                if home_override.is_none() && std::env::var_os("ONEFOLD_HOME").is_none() {
                    dirs::config_dir()
                        .map(|d| d.join("onefold"))
                        .unwrap_or_else(|| home_dir.join(".config").join("onefold"))
                } else {
                    home_dir.join(".config").join("onefold")
                }
            }
            #[cfg(not(windows))]
            {
                home_dir.join(".config").join("onefold")
            }
        };

        let data_dir = if let Some(p) = data_override {
            absolutize_path(&expand_tilde(p, &home_dir))?
        } else if let Ok(v) = std::env::var("ONEFOLD_DATA_DIR") {
            absolutize_path(&expand_tilde(Path::new(&v), &home_dir))?
        } else {
            #[cfg(windows)]
            {
                if home_override.is_none() && std::env::var_os("ONEFOLD_HOME").is_none() {
                    dirs::data_local_dir()
                        .map(|d| d.join("onefold"))
                        .unwrap_or_else(|| home_dir.join(".local").join("share").join("onefold"))
                } else {
                    home_dir.join(".local").join("share").join("onefold")
                }
            }
            #[cfg(not(windows))]
            {
                home_dir.join(".local").join("share").join("onefold")
            }
        };

        let (t3_state_dir, t3_state_dir_explicit) = if let Some(p) = t3_state_override {
            (absolutize_path(&expand_tilde(p, &home_dir))?, true)
        } else if let Ok(v) = std::env::var("ONEFOLD_T3_STATE_DIR") {
            (
                absolutize_path(&expand_tilde(Path::new(&v), &home_dir))?,
                true,
            )
        } else {
            (home_dir.join(".t3").join("userdata"), false)
        };

        Ok(Self {
            home_dir,
            config_dir,
            data_dir,
            t3_state_dir,
            t3_state_dir_explicit,
        })
    }

    pub fn modules_install_dir(&self) -> PathBuf {
        self.data_dir.join("modules")
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }

    pub fn receipts_path(&self) -> PathBuf {
        self.data_dir.join("receipts.json")
    }

    pub fn lock_path(&self) -> PathBuf {
        self.data_dir.join("writer.lock")
    }

    pub fn host_config_path(&self) -> PathBuf {
        self.data_dir.join("host.toml")
    }
}

pub fn expand_tilde(path: &Path, home_dir: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if raw == "~" {
        return home_dir.to_path_buf();
    }
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return home_dir.join(rest);
    }
    path.to_path_buf()
}

/// Convert a relative path into an absolute normalized path anchored at the current working
/// directory without dereferencing symlinks (so `assert_safe_target` still catches symlinks).
pub fn absolutize_path(path: &Path) -> Result<PathBuf> {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        let cwd = std::env::current_dir().map_err(|e| OnefoldError::io(path, e))?;
        cwd.join(path)
    };
    let mut normalized = PathBuf::new();
    for comp in joined.components() {
        match comp {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other),
        }
    }
    Ok(normalized)
}
