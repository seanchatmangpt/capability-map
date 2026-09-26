use serde::{Serialize, Deserialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry { pub path: PathBuf, pub hash: String, pub size: i64, pub language: String }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Symbol { pub file_path: String, pub name: String, pub kind: String }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedCapability {
    pub file_path: String,
    pub capability: String,
    pub matched_term: String,
    pub snippet: String,
    pub classification: String,
    #[serde(default)]
    pub evidence_type: String,
    #[serde(default)]
    pub confidence: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScanReceipt {
    pub id: String,
    pub timestamp: String,
    pub root_hash: String,
    pub file_count: i64,
    pub total_bytes: i64,
    pub files: Vec<FileEntry>,
}

impl ScanReceipt {
    pub fn load<P: AsRef<Path>>(path: P) -> anyhow::Result<Self> {
        let content = std::fs::read_to_string(path)?;
        Ok(toml::from_str(&content)?)
    }
}
