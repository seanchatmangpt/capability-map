//! `cpmp recommend` — ranked action items from gap analysis, fitness scores, and scan freshness.
//!
//! Five rules, each producing zero or more recommendations:
//!   Rule 1 — Capability gaps (co-occurrence inference, same logic as `capability gap`)
//!   Rule 2 — Missing conformance replay (ocel_events with no fitness score)
//!   Rule 3 — Stale scans (last_scan > 6h ago)
//!   Rule 4 — Uncapped repos where actual file count == manifest max_files cap
//!   Rule 5 — Active T1/T2 registry cells with no portfolio directory

use anyhow::Result;
use serde::Deserialize;
use std::path::{Path, PathBuf};

// ── priority levels ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Priority {
    Low,
    Medium,
    High,
}

impl Priority {
    fn label(&self) -> &'static str {
        match self {
            Priority::High   => "HIGH",
            Priority::Medium => "MEDIUM",
            Priority::Low    => "LOW",
        }
    }
}

// ── impact levels (same tiers, separate semantic) ─────────────────────────────

#[derive(Debug, Clone)]
enum Impact {
    High,
    Medium,
    Low,
}

impl Impact {
    fn label(&self) -> &'static str {
        match self {
            Impact::High   => "HIGH",
            Impact::Medium => "MEDIUM",
            Impact::Low    => "LOW",
        }
    }
}

// ── a single recommendation ───────────────────────────────────────────────────

struct Rec {
    priority:  Priority,
    action:    String,
    impact:    Impact,
    why:       Vec<String>,     // multi-line "WHY" column
    command:   String,          // runnable command to copy-paste
}

// ── public recommendation type (for obligation.rs) ───────────────────────────

/// A public recommendation suitable for conversion to a portfolio obligation.
pub struct Recommendation {
    pub action:   String,
    pub why:      Vec<String>,
    pub command:  String,
}

/// Collect all HIGH-priority recommendations without printing them.
/// Used by `obligation.rs` to push findings into the speckit-ralph queue.
pub fn collect_high_priority() -> Vec<Recommendation> {
    let mut recs: Vec<Rec> = Vec::new();
    collect_gap_recs(&mut recs);
    collect_conformance_recs(&mut recs);
    collect_stale_recs(&mut recs);
    collect_uncapped_recs(&mut recs);
    collect_registry_recs(&mut recs);

    recs.into_iter()
        .filter(|r| r.priority == Priority::High)
        .map(|r| Recommendation {
            action:  r.action,
            why:     r.why,
            command: r.command,
        })
        .collect()
}

// ── entry point ───────────────────────────────────────────────────────────────

pub fn run(high_only: bool) -> Result<()> {
    let mut recs: Vec<Rec> = Vec::new();

    // Collect recommendations from all rules (errors are non-fatal per-rule)
    collect_gap_recs(&mut recs);
    collect_conformance_recs(&mut recs);
    collect_stale_recs(&mut recs);
    collect_uncapped_recs(&mut recs);
    collect_registry_recs(&mut recs);

    // Filter if --high-only
    if high_only {
        recs.retain(|r| r.priority == Priority::High);
    }

    // Sort: HIGH → MEDIUM → LOW, ties by action string
    recs.sort_by(|a, b| {
        b.priority.cmp(&a.priority).then(a.action.cmp(&b.action))
    });

    // ── render ────────────────────────────────────────────────────────────────
    let sep = "━".repeat(68);
    println!();
    println!("cpmp Recommendations  (ranked by impact × confidence)");
    println!("{}", sep);

    if recs.is_empty() {
        println!();
        println!("  No recommendations — portfolio looks healthy.");
        println!();
        println!("{}", sep);
        return Ok(());
    }

    println!("{:<3} {:<8} {:<40} {:<8}  WHY", "#", "PRIORITY", "ACTION", "IMPACT");
    println!("{}", sep);

    for (i, rec) in recs.iter().enumerate() {
        let num     = i + 1;
        let prio    = rec.priority.label();
        let impact  = rec.impact.label();

        // First why line on same row as action
        let first_why = rec.why.first().map(String::as_str).unwrap_or("");
        // Truncate action for column alignment
        let action_display: String = rec.action.chars().take(39).collect();

        println!("{:<3} {:<8} {:<40} {:<8}  {}",
            num, prio, action_display, impact, first_why);

        // Remaining why lines indented to align with WHY column
        for why_line in rec.why.iter().skip(1) {
            println!("{:<3} {:<8} {:<40} {:<8}  {}",
                "", "", "", "", why_line);
        }

        // Command sub-line
        println!("             → {}", rec.command);
        println!();
    }

    println!("{}", sep);
    println!("Run any recommendation: copy-paste the command shown above.");
    println!("{} recommendation(s) total{}", recs.len(),
        if high_only { " (--high-only filter applied)" } else { "" });

    Ok(())
}

// ── Rule 1: Capability gaps ───────────────────────────────────────────────────
//
// Reuses the same graph-store SPARQL as `capability gap`.  Each HIGH/MEDIUM gap
// becomes a HIGH recommendation to cold-scan the repo that is missing the cap.

fn collect_gap_recs(out: &mut Vec<Rec>) {
    if !crate::mem::is_available() {
        return;
    }

    // Co-occurrence rules: (cap1, cap2, co_count)
    let rules = get_co_occurrence_rules();
    if rules.is_empty() { return; }

    let rules: Vec<(String, String, u64)> = rules
        .into_iter()
        .filter(|(_, _, count)| *count >= 200)
        .collect();
    if rules.is_empty() { return; }

    // Coverage: repo → set of capabilities
    let coverage = get_coverage_by_repo();
    if coverage.is_empty() { return; }

    // key: (repo, missing_cap) → max_co_count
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

    // Partners per (repo, missing_cap): collect from rules
    let mut gap_partners: std::collections::HashMap<(String, String), Vec<String>> =
        std::collections::HashMap::new();
    for (repo, caps) in &coverage {
        for (cap1, cap2, count) in &rules {
            if *count < 200 { continue; }
            let has1 = caps.contains(cap1);
            let has2 = caps.contains(cap2);
            if has1 && !has2 {
                gap_partners.entry((repo.clone(), cap2.clone())).or_default().push(cap1.clone());
            }
            if has2 && !has1 {
                gap_partners.entry((repo.clone(), cap1.clone())).or_default().push(cap2.clone());
            }
        }
    }

    for ((repo, missing_cap), max_count) in &gap_map {
        let priority = if *max_count >= 500 { Priority::High } else { Priority::Medium };
        let partners = gap_partners.get(&(repo.clone(), missing_cap.clone()))
            .map(|v| {
                let mut s = v.clone();
                s.sort();
                s.dedup();
                s.join("+")
            })
            .unwrap_or_default();

        let why1 = format!("Co-occurrence: {} has {} but not {}", repo, partners, missing_cap);
        let why2 = format!("({} files at risk)", max_count);

        let repo_path = format!("/Users/sac/{}", repo);

        out.push(Rec {
            priority,
            action:  format!("Add {} to {}", missing_cap, repo),
            impact:  Impact::High,
            why:     vec![why1, why2],
            command: format!("cpmp computer discover {} --groq", repo_path),
        });
    }
}

// ── Rule 2: Missing conformance replay ───────────────────────────────────────
//
// For each portfolio SQLite that exists, check if ocel_events has any rows
// with fitness IS NOT NULL.  If none → recommend running export-ocel --replay.

fn collect_conformance_recs(out: &mut Vec<Rec>) {
    let portfolio_dir = match home_portfolio_dir() {
        Ok(d) => d,
        Err(_) => return,
    };
    if !portfolio_dir.exists() { return; }

    let entries = match std::fs::read_dir(&portfolio_dir) {
        Ok(e) => e,
        Err(_) => return,
    };

    for entry in entries.flatten() {
        let db_path = entry.path().join("workspace.sqlite");
        if !db_path.exists() { continue; }
        let repo_name = entry.file_name().to_string_lossy().to_string();

        let conn = match crate::db::open(&db_path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        // Check if ocel_events table exists and has rows with fitness IS NOT NULL
        let has_fitness: bool = conn
            .query_row(
                "SELECT COUNT(*) FROM ocel_events WHERE fitness IS NOT NULL",
                [],
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n > 0)
            .unwrap_or(false);

        if !has_fitness {
            // Check if ocel_events even has any rows at all
            let has_events: bool = conn
                .query_row(
                    "SELECT COUNT(*) FROM ocel_events",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .map(|n| n > 0)
                .unwrap_or(false);

            if !has_events {
                // No events at all — suggest running the scan first, not just replay
                continue;
            }

            out.push(Rec {
                priority: Priority::High,
                action:   format!("Run conformance replay on {}", repo_name),
                impact:   Impact::High,
                why:      vec![
                    "OCEL fitness score is NULL (conformance never run)".to_string(),
                ],
                command:  format!(
                    "cpmp capability export-ocel --replay --db ~/.cpmp/portfolio/{}/workspace.sqlite",
                    repo_name
                ),
            });
        }
    }
}

// ── Rule 3: Stale scans ───────────────────────────────────────────────────────
//
// For each portfolio SQLite, check last_scan; if > 6h ago → MEDIUM.

fn collect_stale_recs(out: &mut Vec<Rec>) {
    let portfolio_dir = match home_portfolio_dir() {
        Ok(d) => d,
        Err(_) => return,
    };
    if !portfolio_dir.exists() { return; }

    let now = chrono::Utc::now();
    let stale_threshold_hours = 6.0_f64;

    let entries = match std::fs::read_dir(&portfolio_dir) {
        Ok(e) => e,
        Err(_) => return,
    };

    for entry in entries.flatten() {
        let db_path = entry.path().join("workspace.sqlite");
        if !db_path.exists() { continue; }
        let repo_name = entry.file_name().to_string_lossy().to_string();

        let conn = match crate::db::open(&db_path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let last_ts: String = conn
            .query_row(
                "SELECT COALESCE(MAX(finished_at), MAX(timestamp), '') FROM scan_runs",
                [],
                |r| r.get(0),
            )
            .unwrap_or_default();

        if last_ts.is_empty() { continue; }

        let age_hours = chrono::DateTime::parse_from_rfc3339(&last_ts)
            .ok()
            .map(|dt| {
                let dur = now.signed_duration_since(dt.with_timezone(&chrono::Utc));
                dur.num_seconds() as f64 / 3600.0
            });

        if let Some(age) = age_hours {
            if age > stale_threshold_hours {
                let age_desc = if age > 48.0 {
                    format!("{:.0}d old", age / 24.0)
                } else {
                    format!("{:.0}h old", age)
                };

                // Find the repo path for this portfolio entry
                let repo_path = format!("/Users/sac/{}", repo_name);

                out.push(Rec {
                    priority: Priority::Medium,
                    action:   format!("Re-scan {} (stale)", repo_name),
                    impact:   Impact::Medium,
                    why:      vec![
                        format!("Last scan is {} — capabilities may be outdated", age_desc),
                    ],
                    command:  format!(
                        "cpmp computer discover {} --incremental --out ~/.cpmp/portfolio/{}",
                        repo_path, repo_name
                    ),
                });
            }
        }
    }
}

// ── Rule 4: Uncapped repos (max_files hit) ────────────────────────────────────
//
// Parse portfolio.toml for repos with max_files set; check if their actual
// file count in SQLite equals that cap → recommend a full cold scan.

fn collect_uncapped_recs(out: &mut Vec<Rec>) {
    let manifest_path = home_manifest_path();
    if !manifest_path.exists() { return; }

    let repos = match load_manifest(&manifest_path) {
        Ok(r) => r,
        Err(_) => return,
    };

    let portfolio_dir = match home_portfolio_dir() {
        Ok(d) => d,
        Err(_) => return,
    };

    for repo in &repos {
        let cap = match repo.max_files {
            Some(c) => c,
            None => continue,
        };

        let db_path = portfolio_dir.join(&repo.name).join("workspace.sqlite");
        if !db_path.exists() { continue; }

        let conn = match crate::db::open(&db_path) {
            Ok(c) => c,
            Err(_) => continue,
        };

        let actual_files: i64 = conn
            .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
            .unwrap_or(0);

        // If actual == cap, the scan was truncated
        if actual_files as usize >= cap {
            out.push(Rec {
                priority: Priority::Medium,
                action:   format!("Cold-scan {} fully (was capped)", repo.name),
                impact:   Impact::Medium,
                why:      vec![
                    format!(
                        "Capped at {}/{} files — scan was truncated, may miss capabilities",
                        actual_files, cap
                    ),
                ],
                command:  format!(
                    "cpmp computer discover {} --out ~/.cpmp/portfolio/{}",
                    repo.path, repo.name
                ),
            });
        }
    }
}

// ── Rule 5: Registry cells not in portfolio ───────────────────────────────────
//
// Parse .portfolio/registry.yaml for T1+T2 active cells; compare to portfolio
// catalog dirs.  Any active cell with no portfolio dir → HIGH recommendation.

fn collect_registry_recs(out: &mut Vec<Rec>) {
    let registry_path = PathBuf::from("/Users/sac/speckit-ralph/.portfolio/registry.yaml");
    if !registry_path.exists() { return; }

    let cells = match parse_registry_yaml(&registry_path) {
        Ok(c) => c,
        Err(_) => return,
    };

    let portfolio_dir = match home_portfolio_dir() {
        Ok(d) => d,
        Err(_) => return,
    };

    for cell in &cells {
        // Only T1 and T2 active cells
        if cell.tier > 2 { continue; }

        let cell_portfolio = portfolio_dir.join(&cell.id);
        if !cell_portfolio.exists() {
            let cell_path = cell.path.as_deref()
                .unwrap_or(&format!("/Users/sac/{}", cell.id))
                .to_string();

            out.push(Rec {
                priority: Priority::High,
                action:   format!("Scan T{} cell {} (not in catalog)", cell.tier, cell.id),
                impact:   Impact::High,
                why:      vec![
                    format!(
                        "T{} cell has no portfolio dir — capabilities unknown",
                        cell.tier
                    ),
                ],
                command:  format!(
                    "cpmp computer discover {} --out ~/.cpmp/portfolio/{}",
                    cell_path, cell.id
                ),
            });
        }
    }
}

// ── shared helpers (mirrors capability.rs internals) ──────────────────────────

fn get_co_occurrence_rules() -> Vec<(String, String, u64)> {
    let query = r#"SELECT ?cap1 ?cap2 (COUNT(DISTINCT ?file) AS ?co_count)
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

    crate::mem::sparql(query, None)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| {
            let cap1  = row.get("cap1")?.clone();
            let cap2  = row.get("cap2")?.clone();
            let count = row.get("co_count")
                .and_then(|v| {
                    let s = v.split("^^").next().unwrap_or(v).trim_matches('"');
                    s.parse::<u64>().ok()
                })
                .unwrap_or(0);
            if cap1.is_empty() || cap2.is_empty() { return None; }
            Some((cap1, cap2, count))
        })
        .collect()
}

fn get_coverage_by_repo() -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    let query = r#"SELECT DISTINCT ?file ?cap
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}
ORDER BY ?file ?cap"#;

    let rows = crate::mem::sparql(query, None).unwrap_or_default();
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

    coverage
}

// ── manifest loading (mirrors scan_quality in main.rs) ───────────────────────

#[derive(Deserialize)]
struct ManifestFile {
    #[serde(default)]
    repos: Vec<RepoEntry>,
}

#[derive(Deserialize)]
struct RepoEntry {
    path: String,
    name: String,
    #[serde(default)]
    max_files: Option<usize>,
}

fn load_manifest(path: &Path) -> Result<Vec<RepoEntry>> {
    let raw = std::fs::read_to_string(path)?;
    let m: ManifestFile = toml::from_str(&raw)?;
    Ok(m.repos)
}

fn home_portfolio_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    Ok(PathBuf::from(home).join(".cpmp").join("portfolio"))
}

fn home_manifest_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".cpmp").join("portfolio.toml")
}

// ── registry YAML parsing (mirrors portfolio.rs) ─────────────────────────────

struct RegistryCell {
    id:   String,
    tier: u8,
    path: Option<String>,
}

fn parse_registry_yaml(path: &Path) -> Result<Vec<RegistryCell>> {
    let yaml_str = std::fs::read_to_string(path)
        .map_err(|e| anyhow::anyhow!("read registry {}: {}", path.display(), e))?;

    let mut child = std::process::Command::new("python3")
        .args(["-c", "import yaml,json,sys; d=yaml.safe_load(sys.stdin); print(json.dumps(d))"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| anyhow::anyhow!("spawn python3: {}", e))?;

    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(yaml_str.as_bytes());
    }

    let output = child.wait_with_output()
        .map_err(|e| anyhow::anyhow!("wait python3: {}", e))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("python3 YAML conversion failed: {}", stderr.trim());
    }

    let json: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| anyhow::anyhow!("parse JSON from python3: {}", e))?;

    let mut cells: Vec<RegistryCell> = Vec::new();

    let mut extract = |arr: &serde_json::Value| {
        if let Some(list) = arr.as_array() {
            for item in list {
                let id = item["id"].as_str().unwrap_or("").to_string();
                if id.is_empty() { continue; }
                let tier = item["tier"].as_u64().unwrap_or(3) as u8;
                let path = item["path"].as_str().map(|s| s.to_string());
                cells.push(RegistryCell { id, tier, path });
            }
        }
    };

    extract(&json["cells"]);
    // cells_frozen are all T3, but parse anyway so the tier filter handles it
    extract(&json["cells_frozen"]);

    Ok(cells)
}
