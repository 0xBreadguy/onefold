use serde::Serialize;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub type Result<T> = std::result::Result<T, OnefoldError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictKind {
    Install,
    Uninstall,
    Concurrent,
}

#[derive(Debug, Error)]
pub enum OnefoldError {
    #[error("configuration error: {0}")]
    Config(String),

    #[error("overlay error: {0}")]
    Overlay(String),

    #[error("path safety violation: {0}")]
    UnsafePath(String),

    #[error("marked-block conflict in {path}: {reason}")]
    MarkerConflict { path: PathBuf, reason: String },

    #[error("ownership conflict in {path}: {reason}")]
    OwnershipConflict {
        path: PathBuf,
        reason: String,
        kind: ConflictKind,
    },

    #[error("Antigravity rule cap exceeded for {path}: {bytes} bytes > {limit} byte limit")]
    AntigravityCapExceeded {
        path: PathBuf,
        bytes: usize,
        limit: usize,
    },

    #[error("OpenCode instruction cap exceeded for {path}: {bytes} bytes > {limit} byte limit")]
    OpencodeCapExceeded {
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

#[derive(Debug, Clone, Serialize)]
pub struct CommandErrorDetail {
    pub kind: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandErrorReport {
    pub report_schema: u32,
    pub command: String,
    pub onefold_version: String,
    pub os: String,
    pub ok: bool,
    pub error: CommandErrorDetail,
}

impl CommandErrorReport {
    pub fn from_error(command: &str, err: &OnefoldError) -> Self {
        Self {
            report_schema: 1,
            command: command.to_string(),
            onefold_version: env!("CARGO_PKG_VERSION").to_string(),
            os: std::env::consts::OS.to_string(),
            ok: false,
            error: CommandErrorDetail::from_error(err),
        }
    }
}

impl CommandErrorDetail {
    pub fn from_error(err: &OnefoldError) -> Self {
        Self {
            kind: err.kind_slug().to_string(),
            message: err.to_string(),
            path: err.path().map(Path::to_path_buf),
            hint: err.hint(),
        }
    }
}

impl OnefoldError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    pub fn install_conflict(path: impl Into<PathBuf>, reason: impl Into<String>) -> Self {
        Self::OwnershipConflict {
            path: path.into(),
            reason: reason.into(),
            kind: ConflictKind::Install,
        }
    }

    pub fn uninstall_conflict(path: impl Into<PathBuf>, reason: impl Into<String>) -> Self {
        Self::OwnershipConflict {
            path: path.into(),
            reason: reason.into(),
            kind: ConflictKind::Uninstall,
        }
    }

    pub fn concurrent_conflict(path: impl Into<PathBuf>, reason: impl Into<String>) -> Self {
        Self::OwnershipConflict {
            path: path.into(),
            reason: reason.into(),
            kind: ConflictKind::Concurrent,
        }
    }

    pub fn kind_slug(&self) -> &'static str {
        match self {
            Self::Config(_) => "config",
            Self::Overlay(_) => "overlay",
            Self::UnsafePath(_) => "unsafe_path",
            Self::MarkerConflict { .. } => "marker_conflict",
            Self::OwnershipConflict { .. } => "ownership_conflict",
            Self::AntigravityCapExceeded { .. } => "antigravity_cap_exceeded",
            Self::OpencodeCapExceeded { .. } => "opencode_cap_exceeded",
            Self::LockHeld(_) => "lock_held",
            Self::Io { .. } => "io",
            Self::Toml { .. } => "toml",
            Self::Json { .. } => "json",
        }
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::MarkerConflict { path, .. }
            | Self::OwnershipConflict { path, .. }
            | Self::AntigravityCapExceeded { path, .. }
            | Self::OpencodeCapExceeded { path, .. }
            | Self::Io { path, .. }
            | Self::Toml { path, .. }
            | Self::Json { path, .. } => Some(path.as_path()),
            Self::LockHeld(path) => Some(path.as_path()),
            Self::Config(_) | Self::Overlay(_) | Self::UnsafePath(_) => None,
        }
    }

    pub fn hint(&self) -> Option<String> {
        match self {
            Self::AntigravityCapExceeded { bytes, limit, .. } => Some(format!(
                "Exceeds Antigravity limit by {} bytes. Run `onefold render --explain --runtime antigravity` to see managed vs. unmanaged byte counts, trim core.md or move detail into modules/, or exclude Antigravity on this host via `skip_runtimes = [\"antigravity\"]` in host.toml.",
                bytes.saturating_sub(*limit)
            )),
            Self::OpencodeCapExceeded { bytes, limit, .. } => Some(format!(
                "Exceeds OpenCode 512 KiB limit by {} bytes (OpenCode silently drops files above {} bytes). Run `onefold render --explain --runtime opencode`, trim unmanaged text or core.md, or exclude OpenCode via `skip_runtimes = [\"opencode\"]` in host.toml.",
                bytes.saturating_sub(*limit),
                limit
            )),
            Self::LockHeld(_) => Some(
                "Another onefold process is writing state; wait for it to finish and retry.".into(),
            ),
            Self::UnsafePath(_) => Some(
                "onefold refuses symlinks and paths outside allowed roots. Track ~/.config/onefold/ instead of symlinking runtime instruction files, or exclude a symlink-managed runtime on this host via `skip_runtimes = [\"<runtime>\"]` in host.toml.".into(),
            ),
            Self::OwnershipConflict { kind, .. } => Some(match kind {
                ConflictKind::Install => "Inspect differences with `onefold install --diff`. To replace external edits (saving a backup first), rerun `onefold install --adopt --apply`.".into(),
                ConflictKind::Uninstall => "Inspect and preserve your edits first, or rerun `onefold uninstall --force --apply` (a backup will be saved first).".into(),
                ConflictKind::Concurrent => "The file changed on disk during this operation. Review the current file and rerun the command.".into(),
            }),
            Self::MarkerConflict { .. } => Some(
                "Repair or remove the unpaired <!-- onefold:begin --> / <!-- onefold:end --> markers in the target file, then rerun `onefold doctor`.".into(),
            ),
            Self::Config(_)
            | Self::Overlay(_)
            | Self::Io { .. }
            | Self::Toml { .. }
            | Self::Json { .. } => None,
        }
    }
}
