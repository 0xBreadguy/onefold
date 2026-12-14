use std::path::PathBuf;
use thiserror::Error;

pub type Result<T> = std::result::Result<T, KithError>;

#[derive(Debug, Error)]
pub enum KithError {
    #[error("configuration error: {0}")]
    Config(String),

    #[error("overlay error: {0}")]
    Overlay(String),

    #[error("path safety violation: {0}")]
    UnsafePath(String),

    #[error("marked-block conflict in {path}: {reason}")]
    MarkerConflict { path: PathBuf, reason: String },

    #[error("ownership conflict in {path}: {reason}")]
    OwnershipConflict { path: PathBuf, reason: String },

    #[error("Antigravity rule cap exceeded for {path}: {bytes} bytes > {limit} byte limit")]
    AntigravityCapExceeded {
        path: PathBuf,
        bytes: usize,
        limit: usize,
    },

    #[error("concurrent writer lock held at {0}")]
    LockHeld(PathBuf),

    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse TOML at {path}: {source}")]
    Toml {
        path: PathBuf,
        #[source]
        source: Box<toml::de::Error>,
    },

    #[error("failed to parse JSON at {path}: {source}")]
    Json {
        path: PathBuf,
        #[source]
        source: serde_json::Error,
    },
}

impl KithError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
