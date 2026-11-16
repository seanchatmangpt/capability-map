//! `cpmp dashboard` — portfolio intelligence overview.
//!
//! Collects data from the graph store (open-ontologies), per-repo SQLite
//! databases, and the speckit-ralph chain.json, then renders a compact
//! ~35-line terminal summary in under 5 seconds.

use anyhow::Result;
use std::collections::HashMap;

// ── SPARQL queries ────────────────────────────────────────────────────────────

/// Top capabilities by file count, with agent hint.
const Q_TOP_CAPS: &str = r#"
SELECT ?cap (COUNT(DISTINCT ?file) AS ?files)
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
}
GROUP BY ?cap
ORDER BY DESC(?files)
LIMIT 8
"#;

/// Co-occurrence top pairs (for architectural invariants section).
const Q_COOCCURRENCE: &str = r#"
SELECT ?cap1 ?cap2 (COUNT(DISTINCT ?file) AS ?co)
WHERE {
    ?file <urn:cpmp:implementsCapability> ?n1 .
    ?file <urn:cpmp:implementsCapability> ?n2 .
    ?n1 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap1 .
    ?n2 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap2 .
    FILTER(?cap1 < ?cap2)
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}
GROUP BY ?cap1 ?cap2
ORDER BY DESC(?co)
LIMIT 5
"#;

/// Repo reach per capability: count how many distinct repos (path segments) implement it.
const Q_REPO_REACH: &str = r#"
SELECT ?cap ?file
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}
"#;

// ── public entry point ────────────────────────────────────────────────────────

pub fn run() -> Result<()> {
    let now = chrono::Utc::now();
    let ts  = now.format("%Y-%m-%d %H:%M UTC").to_string();

    let sep = "━".repeat(67);
    println!("{}", sep);
    println!("  cpmp Portfolio Intelligence Dashboard  ·  {}", ts);
    println!("{}", sep);
    println!();

    // ── 1. Graph stats ────────────────────────────────────────────────────────
    let graph_stats = crate::mem::stats(None).unwrap_or_default();
    let triples     = graph_stats["triples"].as_u64().unwrap_or(0);
    let individuals = graph_stats["individuals"].as_u64().unwrap_or(0);

    // Count distinct capabilities in graph
    let cap_count_rows = crate::mem::sparql(
        "SELECT (COUNT(DISTINCT ?cap) AS ?n) WHERE { ?capNode a <urn:cpmp:Capability> ; <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap }",
        None,
    ).unwrap_or_default();
    let cap_count = cap_count_rows.first()
        .and_then(|r| r.get("n"))
        .and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok())
        .unwrap_or(0);

    // ── 2. Scan quality (SQLite per-repo) ─────────────────────────────────────
    let sq = collect_scan_quality();

    // ── 3. Top capabilities with repo reach + agent hint ──────────────────────
    let top_caps = collect_top_caps();

    // ── 4. Agent load ────────────────────────────────────────────────────────
    let agent_load = collect_agent_load();

    // ── 5. Capability gaps (top 2 only) ──────────────────────────────────────
    let gaps = collect_top_gaps();

    // ── 6. Chain conformance ─────────────────────────────────────────────────
    let chain = collect_chain_stats();

    // ── 7. Co-occurrence top 3 ────────────────────────────────────────────────
    let cooc = collect_cooccurrence();

    // ─── Render ───────────────────────────────────────────────────────────────

    // Build the bar for triples (out of ~1.5M as 100%)
    let bar_max = 1_500_000u64.max(triples);
    let bar_fill = (triples * 8 / bar_max).max(if triples > 0 { 1 } else { 0 }) as usize;
    let bar: String = "█".repeat(bar_fill) + &"░".repeat(8usize.saturating_sub(bar_fill));

    // Agent load compact: "mustar 33% groq 38%"
    let agent_str = if agent_load.is_empty() {
        "—".to_string()
    } else {
        agent_load.iter().take(3)
            .map(|(a, p)| format!("{} {}%", a, p))
            .collect::<Vec<_>>()
            .join(" ")
    };

    // Scan quality: repos scanned / total, freshness grade
    let (repos_scanned, repos_total, total_files, total_symbols, oldest_age_str, grade) = sq;

    // Left/right panel aligned
    println!("{:<38} {}", "Graph Store", "Scan Quality");
    println!("  {:<18} {:>9}   {}    {:<28}",
        "Triples:", fmt_num(triples), bar,
        format!("Repos: {:>4} / {:<4} Freshness: {}", repos_scanned, repos_total, grade)
    );
    println!("  {:<18} {:>9}            {:<28}",
        "Capabilities:", cap_count,
        format!("Files:    {:>10}", fmt_num(total_files))
    );
    println!("  {:<18} {:>9}            {:<28}",
        "Individuals:", individuals,
        format!("Symbols:  {:>10}", fmt_num(total_symbols))
    );
    println!("  {:<18} {:<20}  {:<28}",
        "Agent load:", agent_str,
        format!("Oldest scan: {}", oldest_age_str)
    );
    println!();

    // Top capabilities
    println!("Top Capabilities (by portfolio reach)");
    if top_caps.is_empty() {
        println!("  (no graph store data — run: cpmp portfolio scan)");
    } else {
        for tc in top_caps.iter().take(5) {
            println!("  {:<14}  {}/{} repos  {:>6} files   {}",
                tc.name,
                tc.repo_count, repos_total,
                fmt_num(tc.files),
                tc.routing,
            );
        }
    }
    println!();

    // Capability gaps
    println!("Capability Gaps (predicted)");
    if gaps.is_empty() {
        println!("  (no gap data — run: cpmp portfolio scan, then cpmp capability gap)");
    } else {
        for g in &gaps {
            println!("  {:<14} missing: {:<14} ({} — {} files at risk)",
                g.repo, g.missing, g.confidence, fmt_num(g.files_at_risk));
        }
    }
    println!();

    // Chain conformance
    println!("Chain Conformance (speckit-ralph)");
    let (receipt_count, fitness_str, precision_str, top_activity, top_act_count, last_tick) = chain;
    println!("  Receipts: {}  Fitness: {}  Precision: {}",
        receipt_count, fitness_str, precision_str);
    println!("  Top activity: {} ({}×)  Last tick: {}",
        top_activity, top_act_count, last_tick);
    println!();

    // Co-occurrence
    println!("Architectural Invariants (strong co-occurrence)");
    if cooc.is_empty() {
        println!("  (no co-occurrence data in graph store)");
    } else {
        for (c1, c2, count, strength) in &cooc {
            println!("  {:<14} ↔ {:<14}  {:>6} files  {}",
                c1, c2, fmt_num(*count), strength);
        }
    }
    println!();

    println!("{}", sep);
    println!("Next: cpmp recommend  |  cpmp capability gap  |  cpmp portfolio scan --incremental");
    println!("{}", sep);

    // Store a last-dashboard-run triple in the graph store (best-effort, non-fatal).
    let _ = store_dashboard_run_triple(&now.to_rfc3339());

    Ok(())
}

// ── data collectors ───────────────────────────────────────────────────────────

struct CapRow {
    name:       String,
    files:      u64,
    repo_count: usize,
    routing:    String,   // "agent/tool"
}

fn collect_top_caps() -> Vec<CapRow> {
    // Query top caps by file count
    let rows = crate::mem::sparql(Q_TOP_CAPS, None).unwrap_or_default();
    if rows.is_empty() { return vec![]; }

    // Query repo reach in one go: cap → set of repos
    let reach_rows = crate::mem::sparql(Q_REPO_REACH, None).unwrap_or_default();
    let mut reach: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
    for r in &reach_rows {
        let cap  = r.get("cap").cloned().unwrap_or_default();
        let file = r.get("file").cloned().unwrap_or_default();
        let path = file
            .trim_start_matches("file:///Users/sac/")
            .trim_start_matches("file://");
        let repo = path.split('/').next().unwrap_or("").to_string();
        if !cap.is_empty() && !repo.is_empty() {
            reach.entry(cap).or_default().insert(repo);
        }
    }

    rows.into_iter().filter_map(|r| {
        let name  = r.get("cap")?.clone();
        let files = r.get("files")
            .and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok())
            .unwrap_or(0);
        let repo_count = reach.get(&name).map(|s| s.len()).unwrap_or(0);
        let hint = crate::rdf::CAPABILITY_TAXONOMY.iter()
            .find(|t| t.name.eq_ignore_ascii_case(&name));
        let routing = hint.map(|h| format!("{}/{}", h.agent_hint, h.mcp_tool))
            .unwrap_or_else(|| "—".into());
        Some(CapRow { name, files, repo_count, routing })
    }).collect()
}

fn collect_agent_load() -> Vec<(String, u64)> {
    let rows = crate::mem::sparql(crate::mem::Q_AGENT_LOAD, None).unwrap_or_default();
    if rows.is_empty() { return vec![]; }

    let total_inv: u64 = rows.iter()
        .filter_map(|r| r.get("invocations").and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok()))
        .sum();

    rows.into_iter().filter_map(|r| {
        let agent = r.get("agent")?.clone();
        if agent.is_empty() { return None; }
        let inv = r.get("invocations")
            .and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok())
            .unwrap_or(0);
        let pct = if total_inv > 0 { inv * 100 / total_inv } else { 0 };
        Some((agent, pct))
    }).collect()
}

struct GapRow {
    repo:         String,
    missing:      String,
    confidence:   String,
    files_at_risk: u64,
}

fn collect_top_gaps() -> Vec<GapRow> {
    // Re-use the same co-occurrence gap algorithm from capability.rs, but capped to top 2.
    let co_query = r#"SELECT ?cap1 ?cap2 (COUNT(DISTINCT ?file) AS ?co_count)
WHERE {
    ?file <urn:cpmp:implementsCapability> ?n1 .
    ?file <urn:cpmp:implementsCapability> ?n2 .
    ?n1 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap1 .
    ?n2 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap2 .
    FILTER(?cap1 < ?cap2)
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}
GROUP BY ?cap1 ?cap2
ORDER BY DESC(?co_count)
LIMIT 50"#;

    let rules: Vec<(String, String, u64)> = crate::mem::sparql(co_query, None)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            let cap1  = r.get("cap1")?.clone();
            let cap2  = r.get("cap2")?.clone();
            let count = r.get("co_count")
                .and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok())
                .unwrap_or(0);
            if cap1.is_empty() || cap2.is_empty() || count < 100 { return None; }
            Some((cap1, cap2, count))
        })
        .collect();

    if rules.is_empty() { return vec![]; }

    // Load coverage by repo
    let coverage_q = r#"SELECT DISTINCT ?file ?cap
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}"#;
    let cov_rows = crate::mem::sparql(coverage_q, None).unwrap_or_default();
    let mut coverage: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
    for r in cov_rows {
        let file = r.get("file").cloned().unwrap_or_default();
        let cap  = r.get("cap").cloned().unwrap_or_default();
        if cap.is_empty() { continue; }
        let path = file.trim_start_matches("file:///Users/sac/").trim_start_matches("file://");
        let repo = path.split('/').next().unwrap_or("").to_string();
        if repo.is_empty() { continue; }
        coverage.entry(repo).or_default().insert(cap);
    }

    // Apply gap rules
    let mut gap_map: HashMap<(String, String), u64> = HashMap::new();
    for (repo, caps) in &coverage {
        for (cap1, cap2, count) in &rules {
            if caps.contains(cap1) && !caps.contains(cap2) {
                let e = gap_map.entry((repo.clone(), cap2.clone())).or_insert(0);
                if *count > *e { *e = *count; }
            }
            if caps.contains(cap2) && !caps.contains(cap1) {
                let e = gap_map.entry((repo.clone(), cap1.clone())).or_insert(0);
                if *count > *e { *e = *count; }
            }
        }
    }

    let mut result: Vec<GapRow> = gap_map.into_iter()
        .filter(|(_, c)| *c >= 200)
        .map(|((repo, missing), count)| {
            let confidence = if count >= 500 { "HIGH".to_string() }
                else if count >= 200 { "MEDIUM".to_string() }
                else { "LOW".to_string() };
            GapRow { repo, missing, confidence, files_at_risk: count }
        })
        .collect();

    result.sort_by(|a, b| b.files_at_risk.cmp(&a.files_at_risk));
    result.truncate(2);
    result
}

type ChainStats = (u64, String, String, String, u64, String);

fn collect_chain_stats() -> ChainStats {
    // Try loading stored conformance from graph store first
    let fitness_from_graph: Option<(f64, f64)> = {
        let q = r#"SELECT ?fitness ?precision WHERE {
            <urn:cpmp:chainConformance> <urn:cpmp:fitness> ?fitness ;
                                        <urn:cpmp:precision> ?precision .
        }"#;
        let rows = crate::mem::sparql(q, None).unwrap_or_default();
        rows.first().and_then(|r| {
            let f = r.get("fitness").and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<f64>().ok())?;
            let p = r.get("precision").and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<f64>().ok())?;
            Some((f, p))
        })
    };

    let chain_path = std::path::Path::new("/Users/sac/speckit-ralph/.portfolio/chain.json");
    let (receipt_count, top_activity, top_act_count, last_tick) = if chain_path.exists() {
        match std::fs::read_to_string(chain_path)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        {
            Some(data) => {
                let entries = data["entries"].as_array();
                let count   = entries.map(|e| e.len() as u64).unwrap_or(0);
                let last_id = entries
                    .and_then(|e| e.last())
                    .and_then(|e| {
                        // prefer tick_id
                        e.get("tick_id").and_then(|v| v.as_str())
                            .or_else(|| e.get("obligation_id").and_then(|v| v.as_str()))
                    })
                    .unwrap_or("—")
                    .to_string();

                // Count activities
                let mut act_counts: HashMap<String, u64> = HashMap::new();
                if let Some(arr) = entries {
                    for e in arr {
                        let phase = e
                            .get("evidence")
                            .and_then(|ev| ev.get("payload"))
                            .and_then(|p| p.get("phase"))
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty() && *s != "?");
                        let act = phase
                            .or_else(|| e.get("dflss_phase").and_then(|v| v.as_str()))
                            .unwrap_or("unknown");
                        *act_counts.entry(act.to_string()).or_insert(0) += 1;
                    }
                }
                let (top_act, top_n) = act_counts.into_iter()
                    .max_by_key(|(_, n)| *n)
                    .unwrap_or_else(|| ("—".into(), 0));

                (count, top_act, top_n, last_id)
            }
            None => (0, "—".into(), 0, "—".into()),
        }
    } else {
        (0, "—".into(), 0, "—".into())
    };

    let (fitness_str, precision_str) = match fitness_from_graph {
        Some((f, p)) => (format!("{:.4}", f), format!("{:.4}", p)),
        None => {
            // Try chain-replay-summary.json as a fallback for the receipt count at least
            let replay_path = std::path::Path::new(
                "/Users/sac/speckit-ralph/.portfolio/chain-replay-summary.json",
            );
            if replay_path.exists() {
                ("run: cpmp chain-mine --replay".to_string(), "—".into())
            } else {
                ("run: cpmp chain-mine --replay".to_string(), "—".into())
            }
        }
    };

    (receipt_count, fitness_str, precision_str, top_activity, top_act_count, last_tick)
}

type CoocRow = (String, String, u64, String);

fn collect_cooccurrence() -> Vec<CoocRow> {
    let rows = crate::mem::sparql(Q_COOCCURRENCE, None).unwrap_or_default();
    rows.into_iter().take(3).filter_map(|r| {
        let c1    = r.get("cap1")?.clone();
        let c2    = r.get("cap2")?.clone();
        let count = r.get("co")
            .and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok())
            .unwrap_or(0);
        let strength = if count >= 1000 { "strong" } else if count >= 500 { "moderate" } else { "weak" };
        Some((c1, c2, count, strength.to_string()))
    }).collect()
}

/// Collect scan quality metrics from per-repo SQLite databases.
/// Returns: (repos_scanned, repos_total, total_files, total_symbols, oldest_age_str, grade)
fn collect_scan_quality() -> (usize, usize, u64, u64, String, char) {
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Manifest { #[serde(default)] repos: Vec<RepoEntry> }
    #[derive(Deserialize)]
    struct RepoEntry { name: String, #[serde(default)] priority: u32 }

    let manifest_path = std::path::Path::new(".cpmp/portfolio.toml");
    let manifest: Manifest = std::fs::read_to_string(manifest_path)
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or(Manifest { repos: vec![] });

    let mut repos = manifest.repos;
    repos.sort_by_key(|r| r.priority);
    let repos_total = repos.len();

    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let portfolio_dir = std::path::PathBuf::from(&home).join(".cpmp/portfolio");
    let now = chrono::Utc::now();

    let mut total_files   = 0u64;
    let mut total_symbols = 0u64;
    let mut repos_scanned = 0usize;
    let mut oldest_age: f64 = 0.0;
    let mut any_unscanned = false;
    let mut any_stale_day = false;
    let mut all_fresh_hour = true;

    for repo in &repos {
        let db_path = portfolio_dir.join(&repo.name).join("workspace.sqlite");
        if !db_path.exists() {
            any_unscanned = true;
            continue;
        }
        let conn = match crate::db::open(&db_path) {
            Ok(c) => c,
            Err(_) => { any_unscanned = true; continue; }
        };

        let files: i64 = conn.query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0)).unwrap_or(0);
        let symbols: i64 = conn.query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get(0)).unwrap_or(0);
        let last_ts: String = conn.query_row(
            "SELECT COALESCE(MAX(finished_at), MAX(timestamp), '') FROM scan_runs", [], |r| r.get(0),
        ).unwrap_or_default();

        total_files   += files as u64;
        total_symbols += symbols as u64;
        repos_scanned += 1;

        if !last_ts.is_empty() {
            let age = chrono::DateTime::parse_from_rfc3339(&last_ts)
                .ok()
                .map(|dt| {
                    let dur = now.signed_duration_since(dt.with_timezone(&chrono::Utc));
                    dur.num_seconds() as f64 / 3600.0
                })
                .unwrap_or(f64::MAX);
            if age > oldest_age { oldest_age = age; }
            if age > 24.0 { any_stale_day = true; }
            if age > 1.0  { all_fresh_hour = false; }
        } else {
            any_unscanned = true;
        }
    }

    let oldest_age_str = if oldest_age == 0.0 && any_unscanned {
        "—".to_string()
    } else if oldest_age < 1.0 {
        format!("{:.0}m ago", oldest_age * 60.0)
    } else {
        format!("{:.1}h ago", oldest_age)
    };

    let grade = if any_unscanned   { 'D' }
        else if any_stale_day      { 'C' }
        else if all_fresh_hour     { 'A' }
        else                       { 'B' };

    (repos_scanned, repos_total, total_files, total_symbols, oldest_age_str, grade)
}

// ── helpers ───────────────────────────────────────────────────────────────────

/// Format a u64 with thousands separators (e.g. 1_083_535 → "1,083,535").
fn fmt_num(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 { out.push(','); }
        out.push(c);
    }
    out.chars().rev().collect()
}

/// Write a cpmp:lastDashboardRun triple to the graph store (best-effort).
fn store_dashboard_run_triple(ts: &str) -> Result<()> {
    let ttl = format!(
        r#"@prefix cpmp: <urn:cpmp:> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .

cpmp:dashboardMeta cpmp:lastDashboardRun "{}"^^xsd:dateTime .
"#,
        ts
    );
    // Write to a stable temp path (we overwrite each time, no cleanup needed)
    let path = std::path::PathBuf::from(
        std::env::var("TMPDIR").unwrap_or_else(|_| "/tmp".into())
    ).join("cpmp-dashboard-meta.ttl");
    std::fs::write(&path, &ttl)?;
    let _ = crate::mem::load_ttl(&path, None);
    Ok(())
}
