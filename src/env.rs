use std::path::{Path, PathBuf};

use crate::error::{KithError, Result};

/// Resolved filesystem roots for a `kith` invocation.
///
/// Keeping all roots explicit lets CLI flags, environment variables, and
/// integration tests run hermetically without touching the host's real `$HOME`.
#[derive(Debug, Clone)]
pub struct KithEnv {
    pub home_dir: PathBuf,
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub t3_state_dir: PathBuf,
}

impl KithEnv {
    pub fn resolve(
        home_override: Option<&Path>,
        config_override: Option<&Path>,
        data_override: Option<&Path>,
        t3_state_override: Option<&Path>,
    ) -> Result<Self> {
        let home_dir = if let Some(p) = home_override {
            p.to_path_buf()
        } else if let Ok(v) = std::env::var("KITH_HOME") {
            PathBuf::from(v)
        } else {
            dirs::home_dir()
                .ok_or_else(|| KithError::Config("could not determine home directory".into()))?
        };

        let config_dir = if let Some(p) = config_override {
            expand_tilde(p, &home_dir)
        } else if let Ok(v) = std::env::var("KITH_CONFIG_DIR") {
            expand_tilde(Path::new(&v), &home_dir)
        } else {
            // Keep `~/.config/kith` consistent across Linux & macOS; on Windows use
            // `%APPDATA%\kith` only when no explicit home override is supplied.
            #[cfg(windows)]
            {
                if home_override.is_none() && std::env::var_os("KITH_HOME").is_none() {
                    dirs::config_dir()
                        .map(|d| d.join("kith"))
                        .unwrap_or_else(|| home_dir.join(".config").join("kith"))
                } else {
                    home_dir.join(".config").join("kith")
                }
            }
            #[cfg(not(windows))]
            {
                home_dir.join(".config").join("kith")
            }
        };

        let data_dir = if let Some(p) = data_override {
            expand_tilde(p, &home_dir)
        } else if let Ok(v) = std::env::var("KITH_DATA_DIR") {
            expand_tilde(Path::new(&v), &home_dir)
        } else {
            #[cfg(windows)]
            {
                if home_override.is_none() && std::env::var_os("KITH_HOME").is_none() {
                    dirs::data_local_dir()
                        .map(|d| d.join("kith"))
                        .unwrap_or_else(|| home_dir.join(".local").join("share").join("kith"))
                } else {
                    home_dir.join(".local").join("share").join("kith")
                }
            }
            #[cfg(not(windows))]
            {
                home_dir.join(".local").join("share").join("kith")
            }
        };

        let t3_state_dir = if let Some(p) = t3_state_override {
            expand_tilde(p, &home_dir)
        } else if let Ok(v) = std::env::var("KITH_T3_STATE_DIR") {
            expand_tilde(Path::new(&v), &home_dir)
        } else {
            home_dir.join(".t3").join("userdata")
        };

        Ok(Self {
            home_dir,
            config_dir,
            data_dir,
            t3_state_dir,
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
