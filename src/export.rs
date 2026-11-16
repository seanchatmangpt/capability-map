//! Export capability catalog to CSV, JSONL, or JSON for data pipelines.
//!
//! Three export modes:
//!   capabilities  — rows from capabilities JOIN files, one row per hit
//!   portfolio     — per-repo summary + global stats (JSON only)
//!   ocel          — OCEL-compatible JSONL from ocel_events table

use anyhow::Result;
use std::io::{self, Write};
use std::path::Path;

// ── repo extraction helper ────────────────────────────────────────────────────

/// Extract the repo name from a file_path string.
/// Handles:
///   - Absolute paths:  `/Users/sac/<repo>/...`
///   - file:// IRIs:    `file:///Users/sac/<repo>/...`
///   - Relative paths:  `fixtures/tiny-repo/src/lib.rs` → `tiny-repo`
///   - URN placeholders: `urn:cpmp:project:local`
fn repo_from_path(file_path: &str) -> String {
    // Absolute path under macOS/Linux home directory
    for prefix in &["/Users/sac/", "/home/"] {
        if let Some(rest) = file_path.strip_prefix(prefix) {
            // rest = "speckit-ralph/src/foo.rs"
            return rest.split('/').next().unwrap_or("unknown").to_string();
        }
    }
    // file:// IRI: file:///Users/sac/<repo>/...
    for prefix in &["file:///Users/sac/", "file:///home/"] {
        if let Some(rest) = file_path.strip_prefix(prefix) {
            return rest.split('/').next().unwrap_or("unknown").to_string();
        }
    }
    // IRI / URN fallback
    if file_path.contains("urn:cpmp:project:") {
        return file_path
            .trim_start_matches("urn:cpmp:project:")
            .to_string();
    }
    // Relative path: `fixtures/tiny-repo/src/lib.rs` → `tiny-repo`
    // Heuristic: scan path components for the first one that looks like a
    // project name (not a generic directory like src/lib/tests/fixtures).
    const GENERIC_DIRS: &[&str] = &[
        "src", "lib", "tests", "test", "fixtures", "vendor", "node_modules",
        "target", "build", "dist", "out", "bin", "pkg", "internal", "cmd",
    ];
    let parts: Vec<&str> = file_path
        .trim_start_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    // Walk components and return the first that is not a generic directory.
    // If all are generic, return the deepest directory component (not the file).
    for part in &parts {
        if !GENERIC_DIRS.contains(part) && !part.contains('.') {
            return part.to_string();
        }
    }
    // Fallback: deepest directory component (skip the filename at the end)
    if parts.len() >= 2 {
        return parts[parts.len() - 2].to_string();
    }
    "unknown".to_string()
}

// ── agent lookup (mirrors capability.rs taxonomy) ────────────────────────────

fn agent_for_evidence(evidence_type: &str) -> &'static str {
    match evidence_type {
        "groq_llm" => "groq",
        "keyword_regex" => "scanner",
        _ => "scanner",
    }
}

// ── output routing ────────────────────────────────────────────────────────────

enum Output {
    Stdout,
    File(std::fs::File),
}

impl Output {
    fn open(out: &str) -> Result<Self> {
        if out == "-" {
            Ok(Output::Stdout)
        } else {
            let f = std::fs::File::create(out)?;
            Ok(Output::File(f))
        }
    }
}

impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Output::Stdout => io::stdout().write(buf),
            Output::File(f) => f.write(buf),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Output::Stdout => io::stdout().flush(),
            Output::File(f) => f.flush(),
        }
    }
}

// ── export capabilities ───────────────────────────────────────────────────────

pub fn export_capabilities(db: &Path, format: &str, out: &str) -> Result<()> {
    let conn = crate::db::open(db)?;
    let mut output = Output::open(out)?;

    let mut stmt = conn.prepare(
        "SELECT c.capability, c.file_path, c.matched_term, c.classification,
                c.evidence_type, c.confidence, COALESCE(f.language, 'unknown')
         FROM capabilities c
         LEFT JOIN files f ON f.path = c.file_path
         ORDER BY c.capability, c.file_path",
    )?;

    match format {
        "csv" => {
            writeln!(
                output,
                "capability,file_path,matched_term,classification,evidence_type,confidence,language,repo"
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?.unwrap_or_else(|| "LIVE".into()),
                    r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    r.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                    r.get::<_, String>(6)?,
                ))
            })?;
            for row in rows.flatten() {
                let (cap, file, term, cls, ev, conf, lang) = row;
                let repo = repo_from_path(&file);
                // Quote fields that may contain commas
                writeln!(
                    output,
                    "{},{},{},{},{},{:.4},{},{}",
                    csv_field(&cap),
                    csv_field(&file),
                    csv_field(&term),
                    csv_field(&cls),
                    csv_field(&ev),
                    conf,
                    csv_field(&lang),
                    csv_field(&repo),
                )?;
            }
        }
        "jsonl" => {
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(3)?.unwrap_or_else(|| "LIVE".into()),
                    r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    r.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                    r.get::<_, String>(6)?,
                ))
            })?;
            for row in rows.flatten() {
                let (cap, file, cls, ev, conf, lang) = row;
                let repo = repo_from_path(&file);
                let agent = agent_for_evidence(&ev);
                let obj = serde_json::json!({
                    "capability": cap,
                    "file": file,
                    "lang": lang,
                    "repo": repo,
                    "agent": agent,
                    "confidence": conf,
                    "classification": cls,
                });
                writeln!(output, "{}", obj)?;
            }
        }
        "json" => {
            // Collect all rows then emit a JSON array
            let rows: Vec<serde_json::Value> = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?.unwrap_or_else(|| "LIVE".into()),
                        r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                        r.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
                        r.get::<_, String>(6)?,
                    ))
                })?
                .flatten()
                .map(|(cap, file, term, cls, ev, conf, lang)| {
                    let repo = repo_from_path(&file);
                    let agent = agent_for_evidence(&ev);
                    serde_json::json!({
                        "capability": cap,
                        "file_path": file,
                        "matched_term": term,
                        "classification": cls,
                        "evidence_type": ev,
                        "confidence": conf,
                        "language": lang,
                        "repo": repo,
                        "agent": agent,
                    })
                })
                .collect();
            writeln!(output, "{}", serde_json::to_string_pretty(&rows)?)?;
        }
        other => {
            anyhow::bail!("unsupported format '{}'; use csv | jsonl | json", other);
        }
    }

    output.flush()?;
    Ok(())
}

// ── export portfolio ──────────────────────────────────────────────────────────

pub fn export_portfolio(db: &Path, format: &str, out: &str) -> Result<()> {
    if format != "json" {
        anyhow::bail!("portfolio export only supports --format json (got '{}')", format);
    }

    let conn = crate::db::open(db)?;
    let mut output = Output::open(out)?;

    // Global stats
    let total_files: i64 = conn
        .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
        .unwrap_or(0);
    let total_cap_hits: i64 = conn
        .query_row("SELECT COUNT(*) FROM capabilities", [], |r| r.get(0))
        .unwrap_or(0);

    // Per-repo stats: group by the first path component after /Users/sac/
    // SQLite doesn't have great string functions, so we pull and aggregate in Rust
    let mut repo_map: std::collections::HashMap<String, (i64, i64)> = Default::default();

    // Files per repo
    {
        let mut stmt = conn.prepare("SELECT path FROM files")?;
        let paths: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .flatten()
            .collect();
        for p in paths {
            let repo = repo_from_path(&p);
            repo_map.entry(repo).or_default().0 += 1;
        }
    }

    // Capability hits per repo
    {
        let mut stmt = conn.prepare("SELECT file_path FROM capabilities")?;
        let paths: Vec<String> = stmt
            .query_map([], |r| r.get(0))?
            .flatten()
            .collect();
        for p in paths {
            let repo = repo_from_path(&p);
            repo_map.entry(repo).or_default().1 += 1;
        }
    }

    // Capability-level aggregation: distinct caps + how many repos each appears in
    let mut cap_map: std::collections::HashMap<String, (std::collections::HashSet<String>, String)> =
        Default::default();
    {
        let mut stmt = conn.prepare(
            "SELECT capability, file_path, evidence_type FROM capabilities",
        )?;
        let rows: Vec<(String, String, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                ))
            })?
            .flatten()
            .collect();
        for (cap, file, ev) in rows {
            let repo = repo_from_path(&file);
            let entry = cap_map.entry(cap).or_insert_with(|| (Default::default(), ev.clone()));
            entry.0.insert(repo);
            // Keep the most informative evidence_type
            if ev == "groq_llm" {
                entry.1 = ev;
            }
        }
    }

    // Total distinct capabilities
    let distinct_caps: i64 = conn
        .query_row("SELECT COUNT(DISTINCT capability) FROM capabilities", [], |r| r.get(0))
        .unwrap_or(0);

    let generated = chrono::Utc::now().to_rfc3339();

    let mut repos_arr: Vec<serde_json::Value> = repo_map
        .iter()
        .map(|(name, (files, caps))| {
            serde_json::json!({
                "name": name,
                "files": files,
                "capabilities": caps,
            })
        })
        .collect();
    repos_arr.sort_by(|a, b| {
        b["capabilities"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&a["capabilities"].as_i64().unwrap_or(0))
    });

    let mut caps_arr: Vec<serde_json::Value> = cap_map
        .iter()
        .map(|(name, (repos, ev))| {
            let agent = agent_for_evidence(ev);
            serde_json::json!({
                "name": name,
                "repos": repos.len(),
                "agent": agent,
            })
        })
        .collect();
    caps_arr.sort_by(|a, b| {
        b["repos"]
            .as_i64()
            .unwrap_or(0)
            .cmp(&a["repos"].as_i64().unwrap_or(0))
    });

    let summary = serde_json::json!({
        "generated": generated,
        "total_files": total_files,
        "total_capability_hits": total_cap_hits,
        "distinct_capabilities": distinct_caps,
        "repos": repos_arr,
        "capabilities": caps_arr,
    });

    writeln!(output, "{}", serde_json::to_string_pretty(&summary)?)?;
    output.flush()?;
    Ok(())
}

// ── export ocel ───────────────────────────────────────────────────────────────

pub fn export_ocel(db: &Path, format: &str, out: &str) -> Result<()> {
    if format != "jsonl" {
        anyhow::bail!("ocel export only supports --format jsonl (got '{}')", format);
    }

    let conn = crate::db::open(db)?;
    let mut output = Output::open(out)?;

    let mut stmt = conn.prepare(
        "SELECT id, case_id, timestamp, activity, capability,
                COALESCE(agent, 'scanner'), COALESCE(mcp_tool, ''),
                COALESCE(file_path, ''), COALESCE(confidence, 0.0),
                COALESCE(conformant, 1)
         FROM ocel_events
         ORDER BY timestamp",
    )?;

    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, String>(7)?,
            r.get::<_, f64>(8)?,
            r.get::<_, i64>(9)?,
        ))
    })?;

    let mut count = 0i64;
    for row in rows.flatten() {
        let (id, case_id, ts, activity, cap, agent, mcp_tool, file, conf, conformant) = row;
        let obj = serde_json::json!({
            "id": id,
            "case_id": case_id,
            "timestamp": ts,
            "activity": activity,
            "capability": cap,
            "agent": agent,
            "mcp_tool": if mcp_tool.is_empty() { serde_json::Value::Null } else { mcp_tool.into() },
            "file": file,
            "confidence": conf,
            "conformant": conformant == 1,
        });
        writeln!(output, "{}", obj)?;
        count += 1;
    }

    if count == 0 {
        // No OCEL events yet — emit a note to stderr so stdout stays clean
        eprintln!(
            "ocel_events table is empty. Run `cpmp computer discover <path>` to populate."
        );
    }

    output.flush()?;
    Ok(())
}

// ── CSV quoting helper ────────────────────────────────────────────────────────

fn csv_field(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}
