use std::path::{Path, PathBuf};
use anyhow::Result;
use ignore::WalkBuilder;
use crate::models::{FileEntry, ScanReceipt};
use crate::receipt;
use crate::projection;
use crate::symbol;
use crate::capability;
use crate::db;
use crate::mem;
use crate::rdf;
use crate::language::detect_language;

pub fn scan(paths: &[PathBuf], out: &Path) -> Result<ScanReceipt> {
    scan_with_opts(paths, out, false, false, None)
}

pub fn scan_with_opts(paths: &[PathBuf], out: &Path, use_groq: bool, incremental: bool, max_files: Option<usize>) -> Result<ScanReceipt> {
    std::fs::create_dir_all(out)?;

    // Load existing hash index when running in incremental mode.
    // Keys are canonical path strings; values are the stored BLAKE3 hex hashes.
    let db_path = out.join("workspace.sqlite");
    let existing_hashes: std::collections::HashMap<String, String> = if incremental && db_path.exists() {
        fn load_hashes(db_path: &std::path::Path) -> anyhow::Result<std::collections::HashMap<String, String>> {
            let conn = db::open(db_path)?;
            let mut stmt = conn.prepare("SELECT path, hash FROM files")?;
            let map: std::collections::HashMap<String, String> = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
                .filter_map(|r| r.ok())
                .collect();
            Ok(map)
        }
        load_hashes(&db_path).unwrap_or_default()
    } else {
        std::collections::HashMap::new()
    };

    let mut files = Vec::new();
    let mut all_symbols = Vec::new();
    let mut all_capabilities = Vec::new();
    let mut binary_skipped: usize = 0;
    for p in paths {
        let walker = WalkBuilder::new(p).hidden(false).git_ignore(true).build();
        for entry in walker.filter_map(|e| e.ok()) {
            if entry.file_type().map_or(false, |ft| ft.is_file()) {
                let content_bytes = std::fs::read(entry.path()).unwrap_or_default();
                let hash = blake3::hash(&content_bytes).to_hex().to_string();
                let size = entry.metadata().map(|m| m.len() as i64).unwrap_or(0);
                let language = detect_language(entry.path());

                // Skip binary files — catalog for receipt integrity but skip extraction.
                if is_likely_binary(entry.path(), &content_bytes) {
                    binary_skipped += 1;
                    files.push(FileEntry {
                        path: entry.path().to_path_buf(),
                        hash,
                        size,
                        language: "binary".to_string(),
                    });
                    if let Some(limit) = max_files {
                        if files.len() >= limit {
                            eprintln!("[scan] --max-files {} reached, stopping early", limit);
                            break;
                        }
                    }
                    continue;
                }

                let path_key = entry.path().to_string_lossy().to_string();
                let is_unchanged = incremental
                    && existing_hashes.get(&path_key).map(|h| h == &hash).unwrap_or(false);
                if !is_unchanged {
                    let content = String::from_utf8_lossy(&content_bytes).to_string();
                    all_symbols.extend(symbol::extract_symbols(entry.path(), &content));
                    all_capabilities.extend(capability::detect_capabilities(entry.path(), &content, &language, &[]));
                }
                files.push(FileEntry { path: entry.path().to_path_buf(), hash, size, language });
                if let Some(limit) = max_files {
                    if files.len() >= limit {
                        eprintln!("[scan] --max-files {} reached, stopping early", limit);
                        break;
                    }
                }
            }
        }
    }

    if binary_skipped > 0 {
        eprintln!("[scan] skipped {} binary files", binary_skipped);
    }

    // Report incremental skip stats.
    if incremental {
        let skipped = files.iter().filter(|f| {
            existing_hashes.get(&f.path.to_string_lossy().to_string())
                .map(|h| h == &f.hash)
                .unwrap_or(false)
        }).count();
        if skipped > 0 {
            eprintln!("[incr] {} files unchanged, {} re-processed", skipped, files.len() - skipped);
        }
    }
    // Groq MuStar augmentation: run once per scan over the full capability set
    if use_groq {
        let roots_summary = paths.iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let summary = format!(
            "Project roots: {}. Files scanned: {}. Languages detected: {}.",
            roots_summary,
            files.len(),
            {
                let mut langs: Vec<_> = files.iter().map(|f| f.language.as_str()).collect();
                langs.sort_unstable(); langs.dedup();
                langs.join(", ")
            }
        );
        let groq_caps = capability::groq_augment(&all_capabilities, &summary);
        if !groq_caps.is_empty() {
            eprintln!("[groq] {} additional capabilities inferred", groq_caps.len());
            all_capabilities.extend(groq_caps);
        }
    }

    let rec = receipt::generate_receipt(out, &files)?;

    // Persist to SQLite catalog
    let db_path = out.join("workspace.sqlite");
    let mut conn = db::open(&db_path)?;
    db::init_db(&conn)?;
    let scan_id = uuid::Uuid::new_v4().to_string();
    let roots_str = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(",");
    db::begin_scan(&conn, &scan_id, &roots_str)?;
    db::insert_files(&mut conn, &files)?;
    db::insert_symbols(&mut conn, &all_symbols)?;
    db::insert_capabilities(&mut conn, &all_capabilities)?;

    // Emit OCEL events — Van der Aalst evidence layer.
    // Each detected capability becomes a traceable invocation event so
    // conformance replay can compare actual vs declared POWL sequence.
    for (i, cap) in all_capabilities.iter().enumerate() {
        let event_id = format!("{}-cap-{}", scan_id, i);
        let hint = crate::rdf::CAPABILITY_TAXONOMY.iter()
            .find(|t| t.name.eq_ignore_ascii_case(&cap.capability));
        let declared_agent = hint.map(|h| h.agent_hint);
        let _ = db::insert_ocel_event(
            &conn, &event_id, &scan_id,
            "capability_detected", cap,
            declared_agent,
            hint.map(|h| h.mcp_tool),
            &scan_id,
        );

        // ── Jidoka conformance check ─────────────────────────────────────────
        // Compare the agent that was actually assigned (from the taxonomy lookup)
        // against the capability's own classification field, which may carry an
        // explicit agent override from Groq augmentation.  When a capability has
        // no taxonomy entry the routing is undefined — flag as a violation so the
        // operator can add it to CAPABILITY_TAXONOMY.
        let actual_agent = cap.evidence_type.as_str(); // groq-inferred caps set evidence_type="INFERRED"
        let is_violation = match declared_agent {
            None => {
                // No taxonomy entry — unknown routing; flag if the capability name
                // is non-trivial (skip empty / whitespace names).
                !cap.capability.trim().is_empty()
            }
            Some(decl) => {
                // Agent mismatch: only flag when evidence_type explicitly contains
                // "INFERRED" and the declared agent is not "groq" (meaning a
                // non-groq agent is declared but Groq was used for inference).
                actual_agent == "INFERRED" && !decl.eq_ignore_ascii_case("groq")
            }
        };

        if is_violation {
            let declared_str = declared_agent.unwrap_or("(none)");
            let inferred_str = if declared_agent.is_none() { "groq" } else { "groq (INFERRED)" };
            eprintln!(
                "[jidoka] VIOLATION: capability {} routed to {} but manifest declares {}",
                cap.capability, inferred_str, declared_str
            );
            // Insert a jidoka_violation event so conformance replay can detect it.
            let viol_id = format!("{}-jidoka-{}", scan_id, i);
            let viol_cap = crate::models::DetectedCapability {
                capability: cap.capability.clone(),
                file_path: cap.file_path.clone(),
                matched_term: cap.matched_term.clone(),
                snippet: format!("jidoka: routed={} declared={}", inferred_str, declared_str),
                classification: "JIDOKA_VIOLATION".to_string(),
                evidence_type: cap.evidence_type.clone(),
                confidence: cap.confidence,
            };
            let _ = db::insert_ocel_event(
                &conn, &viol_id, &scan_id,
                "jidoka_violation", &viol_cap,
                declared_agent,
                hint.map(|h| h.mcp_tool),
                &scan_id,
            );
            // Mark the violation event as non-conformant
            let _ = conn.execute(
                "UPDATE ocel_events SET conformant = 0 WHERE id = ?1",
                [&viol_id],
            );
        }
    }

    db::finish_scan(&conn, &scan_id, files.len() as i64, files.iter().map(|f| f.size).sum())?;
    db::insert_receipt(&conn, &scan_id, &rec)?;

    // ── Regression detection (Van der Aalst non-deletion + Jidoka) ──────────
    // Compare this scan against the previous finished scan.  Any capability whose
    // file-count dropped is a silent loss — emit a capability_regression OCEL event
    // (conformant=0) so conformance replay can detect the regression in evidence.
    match db::compare_scans(&conn, "", &scan_id) {
        Ok(deltas) => {
            let regressions: Vec<_> = deltas.iter()
                .filter(|d| d.status == "regression" || d.status == "lost")
                .collect();
            if !regressions.is_empty() {
                eprintln!("[jidoka] {} capability regression(s) detected this scan:", regressions.len());
                for d in &regressions {
                    eprintln!("  {} '{}': {} → {} (delta {})",
                        d.status.to_uppercase(), d.capability, d.count_a, d.count_b, d.delta);
                    let _ = db::insert_regression_event(&conn, d, &scan_id);
                }
            }
        }
        Err(e) => {
            eprintln!("[jidoka] regression check skipped: {}", e);
        }
    }

    let catalog_dir = out.join("catalog");
    std::fs::create_dir_all(&catalog_dir)?;
    projection::generate_reports(out, &files, &all_symbols, &all_capabilities)?;
    rdf::build_and_emit(&files, &all_symbols, &all_capabilities, &rec, &catalog_dir)?;

    // Load into the persistent open-ontologies graph store (~/.open-ontologies/oxigraph/).
    // Capabilities accumulate across scans without losing history.
    let ttl_path = catalog_dir.join("cpmp-catalog.ttl");
    match mem::load_ttl_with_delta(&ttl_path, None) {
        Ok((loaded, net_new)) => eprintln!(
            "[mem] +{} loaded, +{} net-new → ~/.open-ontologies/oxigraph/",
            loaded, net_new
        ),
        Err(e) => eprintln!("[mem] graph store unavailable ({}); SQLite only", e),
    }

    Ok(rec)
}

/// Returns true if a file is likely binary and should be skipped for content extraction.
///
/// Two-stage check:
///   1. Fast: known binary extension list.
///   2. Content: presence of a null byte in the first 512 bytes (reliable binary indicator).
fn is_likely_binary(path: &std::path::Path, first_bytes: &[u8]) -> bool {
    const BINARY_EXTS: &[&str] = &[
        "beam", "png", "jpg", "jpeg", "gif", "ico", "bmp", "webp",
        "zip", "gz", "tar", "tgz", "bz2", "xz", "7z", "rar",
        "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx",
        "db", "sqlite", "sqlite3",
        "wasm", "o", "a", "so", "dylib", "dll", "exe",
        "class", "jar", "war",
        "mp3", "mp4", "wav", "ogg", "flac",
        "ttf", "otf", "woff", "woff2",
        "pack",  // git pack files
    ];
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        let ext_lower = ext.to_ascii_lowercase();
        if BINARY_EXTS.contains(&ext_lower.as_str()) {
            return true;
        }
    }
    // Null-byte heuristic: reliable across all binary formats not covered above.
    let sample = &first_bytes[..first_bytes.len().min(512)];
    sample.contains(&0u8)
}
