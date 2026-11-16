//! `cpmp ci` — CI/pre-commit gate.
//!
//! Runs five checks and exits 0 (all pass/warn) or 1 (any hard failure):
//!
//!   1. Scan freshness   — workspace.sqlite must have a scan finished < 24h ago
//!   2. Capability regression — no "regression" or "lost" between the two latest scans
//!   3. Declared conformance — chain.json fitness ≥ min_conformance%
//!   4. Capability gaps (MEDIUM+) — HIGH → FAIL, MEDIUM → WARN (or FAIL if --strict)
//!   5. No lost capabilities — explicit check for status == "lost"

use std::path::{Path, PathBuf};

use anyhow::Result;

// ── Check status ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Pass,
    Warn,
    Fail,
    Skip,
}

impl Status {
    fn label(&self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Warn => "WARN",
            Status::Fail => "FAIL",
            Status::Skip => "SKIP",
        }
    }
}

struct CheckResult {
    name:   String,
    status: Status,
    detail: String,
}

// ── Entry point ───────────────────────────────────────────────────────────────

pub fn run(
    path: &Path,
    min_conformance: u8,
    strict: bool,
    chain: Option<&PathBuf>,
) -> Result<()> {
    let repo_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());

    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let db_path = PathBuf::from(&home)
        .join(".cpmp")
        .join("portfolio")
        .join(&repo_name)
        .join("workspace.sqlite");

    let default_chain = PathBuf::from("/Users/sac/speckit-ralph/.portfolio/chain.json");
    let chain_path = chain.unwrap_or(&default_chain);

    let mut results: Vec<CheckResult> = Vec::new();

    // Check 1: Scan freshness
    results.push(check_freshness(&db_path));

    // Check 2: Capability regression (latest two scans)
    results.push(check_regression(&db_path));

    // Check 3: Declared conformance
    results.push(check_declared_conformance(chain_path, min_conformance));

    // Check 4+5: Gaps and lost capabilities (both use the same DB comparison)
    let (gaps_check, lost_check) = check_gaps_and_lost(&db_path, strict);
    results.push(gaps_check);
    results.push(lost_check);

    // ── Render ────────────────────────────────────────────────────────────────
    let header = format!("cpmp CI Gate  ·  {}", path.display());
    let line   = "━".repeat(53);

    println!();
    println!("{}", header);
    println!("{}", line);
    println!("{:<31} {:<8} {}", "CHECK", "STATUS", "DETAIL");
    println!("{}", "─".repeat(53));

    let mut hard_failures = 0usize;
    let mut warnings      = 0usize;

    for r in &results {
        println!("{:<31} {:<8} {}", r.name, r.status.label(), r.detail);
        match r.status {
            Status::Fail => hard_failures += 1,
            Status::Warn => warnings += 1,
            _ => {}
        }
    }

    println!("{}", line);

    let result_label = if hard_failures > 0 { "FAIL" } else { "PASS" };
    let detail_parts: Vec<String> = {
        let mut v = Vec::new();
        if hard_failures > 0 {
            v.push(format!("{} hard failure{}", hard_failures,
                if hard_failures == 1 { "" } else { "s" }));
        }
        if warnings > 0 {
            v.push(format!("{} warning{}", warnings,
                if warnings == 1 { "" } else { "s" }));
        }
        v
    };

    if detail_parts.is_empty() {
        println!("RESULT: {} (all checks passed)", result_label);
    } else {
        println!("RESULT: {} ({})", result_label, detail_parts.join(", "));
    }

    if hard_failures > 0 {
        std::process::exit(1);
    }
    Ok(())
}

// ── Check 1: Scan freshness (<24h) ────────────────────────────────────────────

fn check_freshness(db_path: &Path) -> CheckResult {
    let name = "Scan freshness (<24h)".to_string();

    if !db_path.exists() {
        return CheckResult {
            name,
            status: Status::Fail,
            detail: format!("no scan found at {}", db_path.display()),
        };
    }

    let conn = match crate::db::open(db_path) {
        Ok(c) => c,
        Err(e) => {
            return CheckResult {
                name,
                status: Status::Fail,
                detail: format!("cannot open db: {}", e),
            };
        }
    };

    let last_ts: String = conn
        .query_row(
            "SELECT COALESCE(MAX(finished_at), MAX(timestamp), '') FROM scan_runs",
            [],
            |r| r.get(0),
        )
        .unwrap_or_default();

    if last_ts.is_empty() {
        return CheckResult {
            name,
            status: Status::Fail,
            detail: "no finished scan in database".to_string(),
        };
    }

    let now = chrono::Utc::now();
    match chrono::DateTime::parse_from_rfc3339(&last_ts) {
        Ok(dt) => {
            let dur = now.signed_duration_since(dt.with_timezone(&chrono::Utc));
            let hours = dur.num_seconds() as f64 / 3600.0;

            if hours > 24.0 {
                CheckResult {
                    name,
                    status: Status::Fail,
                    detail: format!("last: {:.0}h ago (> 24h threshold)", hours),
                }
            } else {
                let age_display = if hours < 1.0 {
                    format!("{:.0}m ago", hours * 60.0)
                } else {
                    format!("{:.1}h ago", hours)
                };
                CheckResult {
                    name,
                    status: Status::Pass,
                    detail: format!("last: {}", age_display),
                }
            }
        }
        Err(_) => CheckResult {
            name,
            status: Status::Fail,
            detail: format!("cannot parse timestamp: {}", last_ts),
        },
    }
}

// ── Check 2: Capability regression ───────────────────────────────────────────

fn check_regression(db_path: &Path) -> CheckResult {
    let name = "Capability regression".to_string();

    if !db_path.exists() {
        return CheckResult {
            name,
            status: Status::Skip,
            detail: "no scan database found".to_string(),
        };
    }

    let conn = match crate::db::open(db_path) {
        Ok(c) => c,
        Err(e) => {
            return CheckResult {
                name,
                status: Status::Fail,
                detail: format!("cannot open db: {}", e),
            };
        }
    };

    let scan_ids = match crate::db::latest_scan_ids(&conn) {
        Ok(ids) => ids,
        Err(e) => {
            return CheckResult {
                name,
                status: Status::Fail,
                detail: format!("cannot read scan runs: {}", e),
            };
        }
    };

    if scan_ids.len() < 2 {
        return CheckResult {
            name,
            status: Status::Pass,
            detail: format!(
                "only {} scan(s) — no comparison possible",
                scan_ids.len()
            ),
        };
    }

    let deltas = match crate::db::compare_scans(&conn, "", "") {
        Ok(d) => d,
        Err(e) => {
            return CheckResult {
                name,
                status: Status::Fail,
                detail: format!("comparison failed: {}", e),
            };
        }
    };

    let regressions: Vec<&crate::db::CapabilityDelta> = deltas
        .iter()
        .filter(|d| d.status == "regression" || d.status == "lost")
        .collect();

    if regressions.is_empty() {
        CheckResult {
            name,
            status: Status::Pass,
            detail: format!("no regressions ({} scans)", scan_ids.len()),
        }
    } else {
        let examples: Vec<String> = regressions
            .iter()
            .take(3)
            .map(|d| format!("{} ({})", d.capability, d.status))
            .collect();
        CheckResult {
            name,
            status: Status::Fail,
            detail: format!(
                "{} regression(s): {}{}",
                regressions.len(),
                examples.join(", "),
                if regressions.len() > 3 { ", …" } else { "" }
            ),
        }
    }
}

// ── Check 3: Declared conformance ─────────────────────────────────────────────

fn check_declared_conformance(chain: &Path, min_conformance: u8) -> CheckResult {
    let name = format!("Declared conformance (≥{}%)", min_conformance);

    if !chain.exists() {
        return CheckResult {
            name,
            status: Status::Skip,
            detail: format!("chain not found: {}", chain.display()),
        };
    }

    let events = match crate::chain_mine::load_chain_events(chain) {
        Ok(ev) => ev,
        Err(e) => {
            return CheckResult {
                name,
                status: Status::Fail,
                detail: format!("cannot load chain: {}", e),
            };
        }
    };

    if events.is_empty() {
        return CheckResult {
            name,
            status: Status::Skip,
            detail: "chain has zero events".to_string(),
        };
    }

    let result = crate::chain_mine::check_declared_conformance(&events);

    if result.total_checks == 0 {
        return CheckResult {
            name,
            status: Status::Skip,
            detail: "no conformance checks applicable".to_string(),
        };
    }

    let fitness_pct = (result.fitness * 100.0).round() as u8;
    let threshold   = min_conformance;

    if fitness_pct < threshold {
        CheckResult {
            name,
            status: Status::Fail,
            detail: format!("{}% (threshold: {}%)", fitness_pct, threshold),
        }
    } else {
        CheckResult {
            name,
            status: Status::Pass,
            detail: format!(
                "{}% ({}/{} checks passed)",
                fitness_pct, result.passed, result.total_checks
            ),
        }
    }
}

// ── Checks 4+5: Gaps and lost capabilities ────────────────────────────────────
//
// Both derive from `db::compare_scans`.  We separate them for display clarity:
//   Check 4 — MEDIUM+ gaps (co-occurrence analysis via graph store)
//   Check 5 — No lost capabilities (status == "lost")
//
// If the graph store is not available, check 4 degrades to SKIP gracefully.

fn check_gaps_and_lost(db_path: &Path, strict: bool) -> (CheckResult, CheckResult) {
    let gaps_name = "Capability gaps (MEDIUM+)".to_string();
    let lost_name = "No lost capabilities".to_string();

    if !db_path.exists() {
        return (
            CheckResult { name: gaps_name, status: Status::Skip,
                detail: "no scan database found".to_string() },
            CheckResult { name: lost_name, status: Status::Skip,
                detail: "no scan database found".to_string() },
        );
    }

    let conn = match crate::db::open(db_path) {
        Ok(c) => c,
        Err(e) => {
            let msg = format!("cannot open db: {}", e);
            return (
                CheckResult { name: gaps_name, status: Status::Fail, detail: msg.clone() },
                CheckResult { name: lost_name, status: Status::Fail, detail: msg },
            );
        }
    };

    // ── Lost capabilities (check 5) uses compare_scans ────────────────────────
    let lost_check = {
        let scan_ids = crate::db::latest_scan_ids(&conn).unwrap_or_default();
        if scan_ids.len() < 2 {
            CheckResult {
                name: lost_name.clone(),
                status: Status::Pass,
                detail: "only 1 scan — no lost capabilities possible".to_string(),
            }
        } else {
            match crate::db::compare_scans(&conn, "", "") {
                Err(e) => CheckResult {
                    name: lost_name.clone(),
                    status: Status::Fail,
                    detail: format!("comparison failed: {}", e),
                },
                Ok(deltas) => {
                    let lost: Vec<&crate::db::CapabilityDelta> = deltas
                        .iter()
                        .filter(|d| d.status == "lost")
                        .collect();
                    if lost.is_empty() {
                        CheckResult {
                            name: lost_name.clone(),
                            status: Status::Pass,
                            detail: "all capabilities stable".to_string(),
                        }
                    } else {
                        let examples: Vec<String> = lost.iter()
                            .take(3)
                            .map(|d| d.capability.clone())
                            .collect();
                        CheckResult {
                            name: lost_name.clone(),
                            status: Status::Fail,
                            detail: format!(
                                "{} lost: {}{}",
                                lost.len(),
                                examples.join(", "),
                                if lost.len() > 3 { ", …" } else { "" }
                            ),
                        }
                    }
                }
            }
        }
    };

    // ── Gaps (check 4) via graph-store co-occurrence ───────────────────────────
    //
    // We reuse the same SPARQL approach as `recommend::collect_gap_recs`.
    // If the graph store is unavailable → SKIP (don't fail CI for missing store).

    let gaps_check = if !crate::mem::is_available() {
        CheckResult {
            name: gaps_name,
            status: Status::Skip,
            detail: "graph store not available — gap analysis skipped".to_string(),
        }
    } else {
        let (high_gaps, medium_gaps) = count_gaps_by_severity();

        if high_gaps > 0 {
            CheckResult {
                name: gaps_name,
                status: Status::Fail,
                detail: format!(
                    "{} HIGH gap{}, {} MEDIUM gap{}",
                    high_gaps,
                    if high_gaps == 1 { "" } else { "s" },
                    medium_gaps,
                    if medium_gaps == 1 { "" } else { "s" },
                ),
            }
        } else if medium_gaps > 0 {
            let status = if strict { Status::Fail } else { Status::Warn };
            CheckResult {
                name: gaps_name,
                status,
                detail: format!("{} gap{} detected", medium_gaps,
                    if medium_gaps == 1 { "" } else { "s" }),
            }
        } else {
            CheckResult {
                name: gaps_name,
                status: Status::Pass,
                detail: "no significant gaps detected".to_string(),
            }
        }
    };

    (gaps_check, lost_check)
}

/// Return (high_gap_count, medium_gap_count) using the same co-occurrence rules
/// as `recommend::collect_gap_recs`, but without allocating full Rec structs.
fn count_gaps_by_severity() -> (usize, usize) {
    let query_rules = r#"SELECT ?cap1 ?cap2 (COUNT(DISTINCT ?file) AS ?co_count)
WHERE {
    ?file <urn:cpmp:implementsCapability> ?node1 .
    ?file <urn:cpmp:implementsCapability> ?node2 .
    ?node1 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap1 .
    ?node2 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap2 .
    FILTER(?cap1 < ?cap2)
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}
GROUP BY ?cap1 ?cap2
ORDER BY DESC(?co_count)
LIMIT 200"#;

    let rules: Vec<(String, String, u64)> = crate::mem::sparql(query_rules, None)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| {
            let cap1  = row.get("cap1")?.clone();
            let cap2  = row.get("cap2")?.clone();
            let count = row
                .get("co_count")
                .and_then(|v| {
                    let s = v.split("^^").next().unwrap_or(v).trim_matches('"');
                    s.parse::<u64>().ok()
                })
                .unwrap_or(0);
            if cap1.is_empty() || cap2.is_empty() || count < 200 {
                return None;
            }
            Some((cap1, cap2, count))
        })
        .collect();

    if rules.is_empty() {
        return (0, 0);
    }

    let query_coverage = r#"SELECT DISTINCT ?file ?cap
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}
ORDER BY ?file ?cap"#;

    let rows = crate::mem::sparql(query_coverage, None).unwrap_or_default();
    let mut coverage: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();

    for row in rows {
        let file_uri = match row.get("file") { Some(f) => f.clone(), None => continue };
        let cap      = match row.get("cap")  { Some(c) => c.clone(), None => continue };
        if cap.is_empty() { continue; }
        let path = file_uri
            .trim_start_matches("file:///Users/sac/")
            .trim_start_matches("file://");
        let repo = path.split('/').next().unwrap_or("").to_string();
        if repo.is_empty() { continue; }
        coverage.entry(repo).or_default().insert(cap);
    }

    if coverage.is_empty() {
        return (0, 0);
    }

    // Accumulate (repo, missing_cap) → max co_count
    let mut gap_map: std::collections::HashMap<(String, String), u64> =
        std::collections::HashMap::new();

    for (repo, caps) in &coverage {
        for (cap1, cap2, count) in &rules {
            let has1 = caps.contains(cap1);
            let has2 = caps.contains(cap2);
            if has1 && !has2 {
                let e = gap_map.entry((repo.clone(), cap2.clone())).or_insert(0);
                if *count > *e { *e = *count; }
            }
            if has2 && !has1 {
                let e = gap_map.entry((repo.clone(), cap1.clone())).or_insert(0);
                if *count > *e { *e = *count; }
            }
        }
    }

    let high   = gap_map.values().filter(|&&c| c >= 500).count();
    let medium = gap_map.values().filter(|&&c| c >= 200 && c < 500).count();

    (high, medium)
}
