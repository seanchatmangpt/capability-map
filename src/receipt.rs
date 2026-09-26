use std::path::{Path, PathBuf};
use anyhow::{Result};
use crate::models::{FileEntry, ScanReceipt};
use uuid::Uuid;

pub struct NoDeletionReport {
    pub pass: bool,
    pub deleted_files: Vec<PathBuf>,
}

pub fn generate_receipt(out: &Path, files: &[FileEntry]) -> Result<ScanReceipt> {
    let id = Uuid::new_v4().to_string();
    let total_bytes = files.iter().map(|f| f.size).sum();
    let mut root_hasher = blake3::Hasher::new();
    for f in files { root_hasher.update(f.hash.as_bytes()); }
    let root_hash = root_hasher.finalize().to_hex().to_string();
    let receipt = ScanReceipt { 
        id, 
        timestamp: chrono::Utc::now().to_rfc3339(), 
        root_hash, 
        file_count: files.len() as i64, 
        total_bytes, 
        files: files.to_vec() 
    };
    std::fs::create_dir_all(out.join("receipts"))?;
    let receipt_path = out.join(format!("receipts/{}.receipt.toml", receipt.id));
    let toml = toml::to_string(&receipt)?;
    std::fs::write(&receipt_path, toml)?;
    Ok(receipt)
}

pub fn verify_no_deletion(before: &ScanReceipt, after: &ScanReceipt) -> NoDeletionReport {
    let mut deleted_files = Vec::new();
    for bf in &before.files { 
        if !after.files.iter().any(|af| af.path == bf.path) { 
            deleted_files.push(bf.path.clone()); 
        } 
    }
    NoDeletionReport {
        pass: deleted_files.is_empty(),
        deleted_files,
    }
}
