use std::path::Path;
use anyhow::Result;
use crate::models::{FileEntry, DetectedCapability, ScanReceipt, Symbol};

pub fn generate_reports(out: &Path, files: &[FileEntry], symbols: &[Symbol], caps: &[DetectedCapability]) -> Result<()> {
    let reports = out.join("reports");
    std::fs::create_dir_all(&reports)?;

    // capability_inventory.json — list of all detected capabilities
    let cap_json = serde_json::to_string_pretty(caps)?;
    std::fs::write(reports.join("capability_inventory.json"), cap_json)?;

    // symbol_index.json — all extracted symbols
    let sym_json = serde_json::to_string_pretty(symbols)?;
    std::fs::write(reports.join("symbol_index.json"), sym_json)?;

    // file_inventory.json — all scanned files
    let file_json = serde_json::to_string_pretty(files)?;
    std::fs::write(reports.join("file_inventory.json"), file_json)?;

    // Markdown summaries
    std::fs::write(reports.join("CAPABILITY_INVENTORY.md"), build_capability_md(caps))?;
    std::fs::write(reports.join("PROJECT_ATLAS.md"), build_atlas_md(files, caps))?;

    Ok(())
}

fn build_capability_md(caps: &[DetectedCapability]) -> String {
    let mut md = String::from("# Capability Inventory\n\n");
    md.push_str("| Capability | File | Evidence | Confidence |\n");
    md.push_str("| ---------- | ---- | -------- | ---------: |\n");
    for c in caps {
        let short = c.file_path.rsplit('/').next().unwrap_or(&c.file_path);
        md.push_str(&format!(
            "| {} | {} | {} | {:.0}% |\n",
            c.capability, short, c.evidence_type, c.confidence * 100.0
        ));
    }
    md
}

fn build_atlas_md(files: &[FileEntry], caps: &[DetectedCapability]) -> String {
    let mut md = String::from("# Project Atlas\n\n");
    md.push_str(&format!("- **Files scanned:** {}\n", files.len()));
    md.push_str(&format!("- **Capabilities detected:** {}\n\n", caps.len()));
    md
}

// Kept for backwards compat with integration tests that may call this
pub fn generate_rdf_fallback(_files: &[FileEntry], _caps: &[DetectedCapability], receipt: &ScanReceipt, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out.join("catalog"))?;
    let ttl = format!(
        "@prefix prov: <http://www.w3.org/ns/prov#> .\n<urn:cpmp:scan:{}> a prov:Activity .",
        receipt.id
    );
    std::fs::write(out.join("catalog/cpmp-catalog.ttl"), ttl)?;
    Ok(())
}
