use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::RuntimeKind;
use crate::error::{OnefoldError, Result};
use crate::fs_safe::{MAX_CONFIG_FILE_BYTES, atomic_write, read_bounded_string};

pub const CURRENT_RECEIPT_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TargetReceipt {
    pub runtime: RuntimeKind,
    pub block_sha256: String,
    pub input_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_touch_backup: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AssetReceipt {
    pub install_path: PathBuf,
    pub sha256: String,
    #[serde(default)]
    pub is_binary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeLinkReceipt {
    pub target: PathBuf,
    pub state_dir: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceiptStore {
    pub schema: u32,
    #[serde(default)]
    pub input_sha256: String,
    #[serde(default)]
    pub block_sha256: String,
    /// Keyed by target instruction file path string.
    #[serde(default)]
    pub targets: BTreeMap<String, TargetReceipt>,
    /// Keyed by logical asset id (`<module>` or `<module>/references/<rel>`).
    #[serde(default)]
    pub assets: BTreeMap<String, AssetReceipt>,
    /// Keyed by symlink path string for onefold-created T3 Antigravity bridges.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bridge_links: BTreeMap<String, BridgeLinkReceipt>,
}

impl Default for ReceiptStore {
    fn default() -> Self {
        Self {
            schema: CURRENT_RECEIPT_SCHEMA,
            input_sha256: String::new(),
            block_sha256: String::new(),
            targets: BTreeMap::new(),
            assets: BTreeMap::new(),
            bridge_links: BTreeMap::new(),
        }
    }
}

impl ReceiptStore {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = read_bounded_string(path, MAX_CONFIG_FILE_BYTES)?;
        let value: serde_json::Value =
            serde_json::from_str(&raw).map_err(|e| OnefoldError::Json {
                path: path.to_path_buf(),
                source: e,
            })?;
        // Day-1 persistence invariant: check `schema` before full typed deserialization so
        // newer receipt schemas that change field shapes still fail with an upgrade message.
        if let Some(schema_val) = value.get("schema") {
            let schema = schema_val.as_u64().ok_or_else(|| {
                OnefoldError::Config(format!(
                    "invalid non-integer receipt store schema at {}",
                    path.display()
                ))
            })?;
            if schema > CURRENT_RECEIPT_SCHEMA as u64 {
                return Err(OnefoldError::Config(format!(
                    "receipt store at {} has schema {} which is newer than this onefold binary (max schema {}); upgrade onefold before modifying state",
                    path.display(),
                    schema,
                    CURRENT_RECEIPT_SCHEMA
                )));
            }
            if schema == 0 {
                return Err(OnefoldError::Config(format!(
                    "invalid receipt store schema 0 at {}",
                    path.display()
                )));
            }
        }
        let store: ReceiptStore =
            serde_json::from_value(value).map_err(|e| OnefoldError::Json {
                path: path.to_path_buf(),
                source: e,
            })?;
        if store.schema > CURRENT_RECEIPT_SCHEMA {
            return Err(OnefoldError::Config(format!(
                "receipt store at {} has schema {} which is newer than this onefold binary (max schema {}); upgrade onefold before modifying state",
                path.display(),
                store.schema,
                CURRENT_RECEIPT_SCHEMA
            )));
        }
        if store.schema == 0 {
            return Err(OnefoldError::Config(format!(
                "invalid receipt store schema 0 at {}",
                path.display()
            )));
        }
        Ok(store)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(self).map_err(|e| OnefoldError::Json {
            path: path.to_path_buf(),
            source: e,
        })?;
        bytes.push(b'\n');
        atomic_write(path, &bytes, 0o600)
    }

    pub fn target_key(path: &Path) -> String {
        path.to_string_lossy().to_string()
    }
}
