use std::path::Path;
use anyhow::Result;
use rusqlite::Connection;
use crate::models::{FileEntry, Symbol, DetectedCapability, ScanReceipt};

pub fn open(path: &Path) -> Result<Connection> {
    Ok(Connection::open(path)?)
}

pub fn init_db(conn: &Connection) -> Result<()> {
    conn.execute_batch("
        CREATE TABLE IF NOT EXISTS files (
            path TEXT PRIMARY KEY, hash TEXT NOT NULL,
            size INTEGER NOT NULL, language TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS symbols (
            file_path TEXT, name TEXT, kind TEXT
        );
        CREATE TABLE IF NOT EXISTS capabilities (
            file_path TEXT, capability TEXT, matched_term TEXT,
            classification TEXT, evidence_type TEXT,
            confidence REAL, line_number INTEGER, context TEXT
        );
        CREATE TABLE IF NOT EXISTS scan_runs (
            id TEXT PRIMARY KEY, timestamp TEXT,
            roots TEXT, file_count INTEGER, total_bytes INTEGER,
            finished_at TEXT
        );
        CREATE TABLE IF NOT EXISTS receipts (
            id TEXT PRIMARY KEY, root_hash TEXT,
            file_count INTEGER, total_bytes INTEGER,
            timestamp TEXT, scan_run_id TEXT
        );
        CREATE TABLE IF NOT EXISTS repositories (
            root TEXT, name TEXT, ecosystem TEXT, head TEXT
        );
        CREATE TABLE IF NOT EXISTS capability_transitions (
            from_cap TEXT, to_cap TEXT
        );
        -- OCEL invocation event log (Van der Aalst: the evidence layer).
        -- Each row is one capability invocation observed in the system.
        -- case_id groups events into a trace; conformant=1 if the invocation
        -- matched the declared POWL sequence for this capability.
        CREATE TABLE IF NOT EXISTS ocel_events (
            id TEXT PRIMARY KEY,
            case_id TEXT NOT NULL,
            timestamp TEXT NOT NULL,
            activity TEXT NOT NULL,
            capability TEXT NOT NULL,
            agent TEXT,
            mcp_tool TEXT,
            file_path TEXT,
            confidence REAL,
            conformant INTEGER DEFAULT 1,
            fitness REAL,
            scan_run_id TEXT
        );
        CREATE TABLE IF NOT EXISTS dependencies (
            file_path TEXT, name TEXT, version TEXT, kind TEXT
        );
        CREATE TABLE IF NOT EXISTS tests (
            file_path TEXT, name TEXT, kind TEXT, status TEXT
        );
        CREATE TABLE IF NOT EXISTS docs (
            file_path TEXT, title TEXT, doc_type TEXT, word_count INTEGER
        );
        CREATE TABLE IF NOT EXISTS patterns (
            pattern TEXT, category TEXT, file_path TEXT, line_number INTEGER
        );
        CREATE TABLE IF NOT EXISTS classifications (
            file_path TEXT, classifier TEXT, label TEXT, confidence REAL
        );
    ")?;
    Ok(())
}

pub fn insert_files(conn: &mut Connection, files: &[FileEntry]) -> Result<()> {
    let tx = conn.transaction()?;
    for f in files {
        tx.execute(
            "INSERT OR REPLACE INTO files (path, hash, size, language) VALUES (?1, ?2, ?3, ?4)",
            (f.path.to_string_lossy().as_ref(), &f.hash, &f.size, &f.language),
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn insert_symbols(conn: &mut Connection, symbols: &[Symbol]) -> Result<()> {
    let tx = conn.transaction()?;
    for s in symbols {
        tx.execute(
            "INSERT INTO symbols (file_path, name, kind) VALUES (?1, ?2, ?3)",
            (&s.file_path, &s.name, &s.kind),
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn insert_capabilities(conn: &mut Connection, caps: &[DetectedCapability]) -> Result<()> {
    let tx = conn.transaction()?;
    for c in caps {
        tx.execute(
            "INSERT INTO capabilities \
             (file_path, capability, matched_term, classification, evidence_type, confidence, line_number, context) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            (
                &c.file_path, &c.capability, &c.matched_term, &c.classification,
                &c.evidence_type, &c.confidence, &0i64, &c.snippet,
            ),
        )?;
    }
    tx.commit()?;
    Ok(())
}

pub fn begin_scan(conn: &Connection, scan_id: &str, roots: &str) -> Result<()> {
    let ts = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT OR REPLACE INTO scan_runs (id, timestamp, roots) VALUES (?1, ?2, ?3)",
        (scan_id, &ts, roots),
    )?;
    Ok(())
}

pub fn finish_scan(conn: &Connection, scan_id: &str, count: i64, bytes: i64) -> Result<()> {
    let ts = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "UPDATE scan_runs SET file_count=?1, total_bytes=?2, finished_at=?3 WHERE id=?4",
        (count, bytes, &ts, scan_id),
    )?;
    Ok(())
}

pub fn insert_capability_hit(conn: &Connection, _scan_id: &str, cap: &DetectedCapability) -> Result<()> {
    conn.execute(
        "INSERT INTO capabilities \
         (file_path, capability, matched_term, classification, evidence_type, confidence, line_number, context) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (
            &cap.file_path, &cap.capability, &cap.matched_term, &cap.classification,
            &cap.evidence_type, &cap.confidence, &0i64, &cap.snippet,
        ),
    )?;
    Ok(())
}

pub fn insert_receipt(conn: &Connection, scan_id: &str, receipt: &ScanReceipt) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO receipts (id, root_hash, file_count, total_bytes, timestamp, scan_run_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        (
            &receipt.id, &receipt.root_hash, &receipt.file_count,
            &receipt.total_bytes, &receipt.timestamp, scan_id,
        ),
    )?;
    Ok(())
}

pub fn list_receipts(conn: &Connection) -> Result<Vec<ScanReceipt>> {
    let mut stmt = conn.prepare(
        "SELECT id, timestamp, root_hash, file_count, total_bytes FROM receipts ORDER BY timestamp DESC"
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ScanReceipt {
            id: r.get(0)?,
            timestamp: r.get(1)?,
            root_hash: r.get(2)?,
            file_count: r.get(3)?,
            total_bytes: r.get(4)?,
            files: vec![],
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

pub fn query_capability(conn: &Connection, name: &str) -> Result<Vec<DetectedCapability>> {
    let pattern = format!("%{}%", name.to_ascii_lowercase());
    let mut stmt = conn.prepare(
        "SELECT file_path, capability, matched_term, context, classification, evidence_type, confidence \
         FROM capabilities WHERE LOWER(capability) LIKE ?1 ORDER BY file_path"
    )?;
    let rows = stmt.query_map([&pattern], |r| {
        Ok(DetectedCapability {
            file_path: r.get(0)?,
            capability: r.get(1)?,
            matched_term: r.get(2)?,
            snippet: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            classification: r.get::<_, Option<String>>(4)?.unwrap_or_else(|| "LIVE".to_string()),
            evidence_type: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
            confidence: r.get::<_, Option<f64>>(6)?.unwrap_or(0.0),
        })
    })?;
    Ok(rows.filter_map(|r| r.ok()).collect())
}

/// Returns (scan_runs, distinct_capabilities, receipts, total_capability_hits)
pub fn get_summary(conn: &Connection) -> Result<(i64, i64, i64, i64)> {
    let runs: i64 = conn.query_row("SELECT COUNT(*) FROM scan_runs", [], |r| r.get(0))?;
    let caps: i64 = conn.query_row("SELECT COUNT(DISTINCT capability) FROM capabilities", [], |r| r.get(0))?;
    let receipts: i64 = conn.query_row("SELECT COUNT(*) FROM receipts", [], |r| r.get(0))?;
    let hits: i64 = conn.query_row("SELECT COUNT(*) FROM capabilities", [], |r| r.get(0))?;
    Ok((runs, caps, receipts, hits))
}

pub fn integrity_check(conn: &Connection) -> Result<bool> {
    let result: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    Ok(result == "ok")
}

/// Append one OCEL capability-invocation event to the event log.
/// This is the Van der Aalst evidence layer: call this whenever a capability
/// is actually invoked (not just declared) so conformance can be checked later.
pub fn insert_ocel_event(
    conn: &Connection,
    id: &str,
    case_id: &str,
    activity: &str,
    cap: &DetectedCapability,
    agent: Option<&str>,
    mcp_tool: Option<&str>,
    scan_run_id: &str,
) -> Result<()> {
    let ts = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT OR IGNORE INTO ocel_events \
         (id, case_id, timestamp, activity, capability, agent, mcp_tool, \
          file_path, confidence, conformant, scan_run_id) \
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,1,?10)",
        (id, case_id, &ts, activity, &cap.capability,
         agent, mcp_tool, &cap.file_path, &cap.confidence, scan_run_id),
    )?;
    Ok(())
}

/// Return OCEL event count for a given capability name.
pub fn ocel_event_count(conn: &Connection, capability: &str) -> Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM ocel_events WHERE capability = ?1",
        [capability], |r| r.get(0)
    ).map_err(Into::into)
}

/// Scan-to-scan capability count delta (Van der Aalst non-deletion check).
///
/// A negative `delta` means files implementing that capability disappeared
/// between scan A and scan B — a silent regression.
#[derive(Debug, Clone)]
pub struct CapabilityDelta {
    pub capability: String,
    pub count_a: i64,
    pub count_b: i64,
    /// count_b − count_a  (negative ⇒ regression)
    pub delta: i64,
    /// "regression" | "growth" | "stable" | "new" | "lost"
    pub status: String,
}

/// Compare capability file-counts between two scan runs.
///
/// Pass `scan_id_b = ""` to use the latest finished scan.
/// Pass `scan_id_a = ""` to use the second-latest finished scan.
///
/// SQLite has no FULL OUTER JOIN, so we perform two queries and merge in Rust.
pub fn compare_scans(
    conn: &Connection,
    scan_id_a: &str,
    scan_id_b: &str,
) -> Result<Vec<CapabilityDelta>> {
    // Resolve "" → latest / second-latest finished scan ids.
    let resolved_b: String = if scan_id_b.is_empty() {
        conn.query_row(
            "SELECT id FROM scan_runs WHERE finished_at IS NOT NULL ORDER BY finished_at DESC LIMIT 1",
            [],
            |r| r.get(0),
        ).unwrap_or_default()
    } else {
        scan_id_b.to_string()
    };

    let resolved_a: String = if scan_id_a.is_empty() {
        conn.query_row(
            "SELECT id FROM scan_runs WHERE finished_at IS NOT NULL AND id <> ?1 \
             ORDER BY finished_at DESC LIMIT 1",
            [&resolved_b],
            |r| r.get(0),
        ).unwrap_or_default()
    } else {
        scan_id_a.to_string()
    };

    // Capability file-counts per scan run.
    // We use the `capabilities` rows whose file_path appears in `ocel_events`
    // for a given scan_run_id, so we count actual scan hits — not cumulative rows.
    let count_for_scan = |sid: &str| -> Result<std::collections::HashMap<String, i64>> {
        if sid.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let mut stmt = conn.prepare(
            "SELECT capability, COUNT(DISTINCT file_path) AS cnt \
             FROM capabilities \
             WHERE file_path IN ( \
                 SELECT file_path FROM ocel_events WHERE scan_run_id = ?1 \
             ) \
             GROUP BY capability"
        )?;
        let map: std::collections::HashMap<String, i64> = stmt
            .query_map([sid], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?
            .filter_map(|r| r.ok())
            .collect();
        Ok(map)
    };

    let counts_a = count_for_scan(&resolved_a)?;
    let counts_b = count_for_scan(&resolved_b)?;

    // Merge: union of all capability names seen in either scan.
    let mut all_caps: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    all_caps.extend(counts_a.keys().cloned());
    all_caps.extend(counts_b.keys().cloned());

    let mut deltas: Vec<CapabilityDelta> = all_caps
        .into_iter()
        .map(|cap| {
            let a = *counts_a.get(&cap).unwrap_or(&0);
            let b = *counts_b.get(&cap).unwrap_or(&0);
            let delta = b - a;
            let status = if a == 0 && b > 0 {
                "new"
            } else if b == 0 && a > 0 {
                "lost"
            } else if delta < 0 {
                "regression"
            } else if delta > 0 {
                "growth"
            } else {
                "stable"
            };
            CapabilityDelta {
                capability: cap,
                count_a: a,
                count_b: b,
                delta,
                status: status.to_string(),
            }
        })
        .collect();

    // Sort: regressions first, then lost, then by absolute delta desc.
    deltas.sort_by(|x, y| {
        let rank = |s: &str| match s { "lost" => 0, "regression" => 1, "new" => 2, "growth" => 3, _ => 4 };
        rank(&x.status).cmp(&rank(&y.status))
            .then(x.delta.cmp(&y.delta))
            .then(x.capability.cmp(&y.capability))
    });

    Ok(deltas)
}

/// Return the two most-recent finished scan ids (latest first).
pub fn latest_scan_ids(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT id FROM scan_runs WHERE finished_at IS NOT NULL ORDER BY finished_at DESC LIMIT 2"
    )?;
    let ids: Vec<String> = stmt
        .query_map([], |r| r.get(0))?
        .filter_map(|r| r.ok())
        .collect();
    Ok(ids)
}

/// Insert a capability_regression OCEL event for a single CapabilityDelta.
pub fn insert_regression_event(
    conn: &Connection,
    delta: &CapabilityDelta,
    scan_id: &str,
) -> Result<()> {
    let ts = chrono::Utc::now().to_rfc3339();
    let event_id = format!("{}-regression-{}", scan_id, delta.capability.replace(' ', "_"));
    // Build a minimal DetectedCapability so we can reuse insert_ocel_event.
    let cap = crate::models::DetectedCapability {
        file_path: String::new(),
        capability: delta.capability.clone(),
        matched_term: delta.capability.clone(),
        snippet: format!("regression: count {} → {}", delta.count_a, delta.count_b),
        classification: "REGRESSION".to_string(),
        evidence_type: "regression".to_string(),
        confidence: 0.0,
    };
    conn.execute(
        "INSERT OR IGNORE INTO ocel_events \
         (id, case_id, timestamp, activity, capability, agent, conformant, scan_run_id) \
         VALUES (?1, ?2, ?3, 'capability_regression', ?4, 'human', 0, ?5)",
        (
            &event_id, scan_id, &ts, &cap.capability, scan_id,
        ),
    )?;
    Ok(())
}
