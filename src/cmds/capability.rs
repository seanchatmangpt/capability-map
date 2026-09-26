use clap::{Args, Subcommand};
use std::path::PathBuf;

#[derive(Args)]
pub struct CapabilityArgs {
    #[command(subcommand)]
    pub command: CapabilityCmd,
}

#[derive(Subcommand)]
pub enum CapabilityCmd {
    /// Find all occurrences of a named capability (graph-first, SQLite fallback)
    Find {
        name: String,
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Filter results to files of a specific language (e.g. rust, python, typescript)
        #[arg(long)]
        lang: Option<String>,
    },
    /// List all capabilities with agent/MCP routing hints (graph-first, SQLite fallback)
    List {
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
    },
    /// Print the routing manifest for alphastar/mustar/MCP/A2A callers
    RoutingManifest,
    /// DfLSS Cpk capability indices + Jidoka conformance violation report
    Stats {
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
    },
    /// Export ocel_events to OCEL 2.0 JSON (Van der Aalst evidence layer)
    ExportOcel {
        /// SQLite database produced by `computer discover`
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
        /// Output path for the OCEL 2.0 JSON file
        #[arg(long, default_value = ".cpmp/capability-events.jsonocel")]
        out: PathBuf,
        /// After export, run pm4py conformance replay and write fitness scores back
        #[arg(long)]
        replay: bool,
    },
    /// Export the capability graph to GraphViz DOT or JSON adjacency list
    GraphExport {
        /// Output format: dot | json
        #[arg(long, default_value = "dot")]
        format: String,
        /// Output file path
        #[arg(long, default_value = ".cpmp/capabilities.dot")]
        out: PathBuf,
    },
    /// Temporal trend analysis: daily hit counts per capability (Van der Aalst temporal conformance)
    Trends {
        /// SQLite database produced by `computer discover`
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
        /// ISO date lower-bound, e.g. "2026-05-01". Defaults to last 7 days.
        #[arg(long)]
        since: Option<String>,
    },
    /// ASCII sparkline of daily hit counts for a single capability
    Timeline {
        /// SQLite database produced by `computer discover`
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
        /// Capability name to plot (case-insensitive)
        #[arg(long)]
        capability: String,
    },
    /// Find symbols that implement a named capability (graph-first, SQLite fallback)
    Symbols {
        /// Capability name to look up (e.g. Receipt)
        capability: String,
        /// SQLite database produced by `computer discover`
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
    },
    /// Full deep-dive on a single capability: routing, files, symbols, conformance, temporal
    Explain {
        /// Capability name (case-insensitive)
        name: String,
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
    },
    /// Predict capability gaps: repos that should implement a capability but don't
    Gap {
        /// Only show gaps with confidence at or above threshold (high/medium/low)
        #[arg(long, default_value = "medium")]
        min_confidence: String,
        /// Filter to a specific repo
        #[arg(long)]
        repo: Option<String>,
    },
    /// Detect capability regressions between two scans (Van der Aalst non-deletion + Jidoka)
    Regression {
        /// SQLite database produced by `computer discover`
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
        /// Earlier scan ID to compare from (default: second-latest finished scan)
        #[arg(long)]
        scan_a: Option<String>,
        /// Later scan ID to compare to (default: latest finished scan)
        #[arg(long)]
        scan_b: Option<String>,
    },
    /// Health audit for all capabilities: routing completeness, evidence, symbols, fitness
    Audit,
}

pub fn run(args: CapabilityArgs) -> anyhow::Result<()> {
    match args.command {
        CapabilityCmd::Find { name, db, limit, lang } => find(name, db, limit, lang),
        CapabilityCmd::List { db } => list(db),
        CapabilityCmd::RoutingManifest => routing_manifest(),
        CapabilityCmd::Stats { db } => stats(db),
        CapabilityCmd::ExportOcel { db, out, replay } => export_ocel_cmd(db, out, replay),
        CapabilityCmd::GraphExport { format, out } => graph_export(format, out),
        CapabilityCmd::Trends { db, since } => trends(db, since),
        CapabilityCmd::Timeline { db, capability } => timeline(db, capability),
        CapabilityCmd::Symbols { capability, db } => symbols_cmd(capability, db),
        CapabilityCmd::Explain { name, db } => explain(name, db),
        CapabilityCmd::Gap { min_confidence, repo } => gap(min_confidence, repo),
        CapabilityCmd::Regression { db, scan_a, scan_b } => regression(db, scan_a, scan_b),
        CapabilityCmd::Audit => audit(),
    }
}

fn require_db(db: &PathBuf) -> anyhow::Result<rusqlite::Connection> {
    if !db.exists() {
        return Err(anyhow::anyhow!(
            "No catalog found at: {}\n\nNext:\n  cpmp computer discover <path> --out .cpmp",
            db.display()
        ));
    }
    crate::db::open(db).map_err(|e| anyhow::anyhow!("{}", e))
}

fn find(name: String, db: PathBuf, limit: usize, lang: Option<String>) -> anyhow::Result<()> {
    let query = crate::mem::q_find_capability(&name);
    let rows = crate::mem::sparql(&query, None).unwrap_or_default();

    if !rows.is_empty() {
        let stats = crate::mem::stats(None).unwrap_or_default();
        let n = stats["triples"].as_u64().unwrap_or(0);
        println!("# Capability: {}  ({} triples in graph store)\n", name, n);
        if let Some(ref l) = lang {
            println!("# Language filter: {} (graph store has no language data — showing all)\n", l);
        }
        println!("{:<20} {:<50} {:<12} {:<28} {:>6}",
            "CAPABILITY", "FILE", "AGENT", "MCP_TOOL", "CONF%");
        println!("{}", "─".repeat(120));
        for row in rows.iter().take(limit) {
            let file = row.get("file").map(|s| {
                s.trim_start_matches("file://")
                 .rsplit('/').next().unwrap_or(s).chars().take(48).collect::<String>()
            }).unwrap_or_default();
            let cap   = row.get("cap").cloned().unwrap_or_default();
            let agent = row.get("agent").cloned().unwrap_or_else(|| "—".into());
            let tool  = row.get("tool").cloned().unwrap_or_else(|| "—".into());
            let conf  = row.get("confidence").and_then(|v| v.parse::<f64>().ok())
                           .map(|v| format!("{:.0}%", v * 100.0))
                           .unwrap_or_else(|| "—".into());
            println!("{:<20} {:<50} {:<12} {:<28} {:>6}", cap, file, agent, tool, conf);
        }
        println!("\n{} results (graph store)", rows.len().min(limit));
        return Ok(());
    }

    // SQLite fallback — apply optional language filter via JOIN with files table
    let conn = require_db(&db)?;
    let hits: Vec<crate::models::DetectedCapability> = if let Some(ref lang_filter) = lang {
        let pattern = format!("%{}%", name.to_ascii_lowercase());
        let mut stmt = conn.prepare(
            "SELECT c.file_path, c.capability, c.matched_term, c.context, \
                    c.classification, c.evidence_type, c.confidence \
             FROM capabilities c \
             JOIN files f ON c.file_path = f.path \
             WHERE LOWER(c.capability) LIKE ?1 AND f.language = ?2 \
             ORDER BY c.file_path"
        )?;
        let x = stmt.query_map([&pattern, lang_filter], |r| {
            Ok(crate::models::DetectedCapability {
                file_path: r.get(0)?,
                capability: r.get(1)?,
                matched_term: r.get(2)?,
                snippet: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                classification: r.get::<_, Option<String>>(4)?.unwrap_or_else(|| "LIVE".to_string()),
                evidence_type: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                confidence: r.get::<_, Option<f64>>(6)?.unwrap_or(0.0),
            })
        })?.filter_map(|r| r.ok()).collect(); x
    } else {
        crate::db::query_capability(&conn, &name)?
    };

    if hits.is_empty() {
        if let Some(ref l) = lang {
            println!("No evidence found for capability '{}' in language '{}'.", name, l);
        } else {
            println!("No evidence found for capability '{}'.", name);
        }
        println!("Next: cpmp capability list --db {}", db.display());
        return Ok(());
    }
    let lang_note = lang.as_deref().map(|l| format!("  [lang={}]", l)).unwrap_or_default();
    println!("# Capability: {}{}  (SQLite)\n", name, lang_note);
    println!("{:<20} {:<60} {:<10}", "CAPABILITY", "FILE", "EVIDENCE");
    println!("{}", "─".repeat(95));
    for cap in hits.iter().take(limit) {
        let short = cap.file_path.rsplit('/').next().unwrap_or(&cap.file_path);
        println!("{:<20} {:<60} {:<10}", cap.capability, short, cap.classification);
    }
    println!("\n{} results (SQLite)", hits.len().min(limit));
    Ok(())
}

fn list(db: PathBuf) -> anyhow::Result<()> {
    let rows = crate::mem::sparql(crate::mem::Q_LIST_CAPABILITIES, None).unwrap_or_default();
    if !rows.is_empty() {
        let stats = crate::mem::stats(None).unwrap_or_default();
        let n = stats["triples"].as_u64().unwrap_or(0);
        println!("{:<22} {:>8}  {}", "CAPABILITY", "FILES", "AGENT HINT");
        println!("{}", "─".repeat(60));
        for row in &rows {
            let cap   = row.get("cap").cloned().unwrap_or_default();
            let files = row.get("files").cloned().unwrap_or_else(|| "0".into());
            let hint  = crate::rdf::CAPABILITY_TAXONOMY.iter()
                .find(|t| t.name.eq_ignore_ascii_case(&cap))
                .map(|t| t.agent_hint)
                .unwrap_or("—");
            println!("{:<22} {:>8}  {}", cap, files, hint);
        }
        println!("\n{} capabilities  ({} triples in graph store)", rows.len(), n);

        // ── Cross-repo analysis ──────────────────────────────────────────────
        println!("\n{}", "═".repeat(60));
        println!("Cross-repo analysis");
        println!("{}", "═".repeat(60));

        // Query A — agent load distribution
        let agent_rows = crate::mem::sparql(crate::mem::Q_AGENT_LOAD, None).unwrap_or_default();
        if !agent_rows.is_empty() {
            println!("\nAgent load distribution:");
            println!("{:<16} {:>6}  {:>12}", "AGENT", "CAPS", "INVOCATIONS");
            println!("{}", "─".repeat(38));
            let total_inv: u64 = agent_rows.iter()
                .filter_map(|r| r.get("invocations").and_then(|v| v.parse::<u64>().ok()))
                .sum();
            for row in &agent_rows {
                let agent = row.get("agent").cloned().unwrap_or_else(|| "(unrouted)".into());
                let caps  = row.get("caps").cloned().unwrap_or_else(|| "0".into());
                let inv   = row.get("invocations").cloned().unwrap_or_else(|| "0".into());
                let inv_n = inv.parse::<u64>().unwrap_or(0);
                let pct   = if total_inv > 0 { inv_n * 100 / total_inv } else { 0 };
                println!("{:<16} {:>6}  {:>12}  ({}%)", agent, caps, inv, pct);
            }
        }

        // Query B — INFERRED vs LIVE ratio
        let class_rows = crate::mem::sparql(crate::mem::Q_CLASSIFICATION_RATIO, None)
            .unwrap_or_default();
        if !class_rows.is_empty() {
            println!("\nClassification ratio (INFERRED=Groq semantic, LIVE=keyword-confirmed):");
            println!("{:<14} {:>6}", "TYPE", "CAPS");
            println!("{}", "─".repeat(22));
            let total_caps: u64 = class_rows.iter()
                .filter_map(|r| r.get("n").and_then(|v| v.parse::<u64>().ok()))
                .sum();
            for row in &class_rows {
                let cls   = row.get("classification").cloned().unwrap_or_default();
                let n_val = row.get("n").cloned().unwrap_or_else(|| "0".into());
                let n_num = n_val.parse::<u64>().unwrap_or(0);
                let pct   = if total_caps > 0 { n_num * 100 / total_caps } else { 0 };
                println!("{:<14} {:>6}  ({}%)", cls, n_val, pct);
            }
        }

        // Query C — top 10 most connected files
        let file_rows = crate::mem::sparql(crate::mem::Q_TOP_FILES, None).unwrap_or_default();
        if !file_rows.is_empty() {
            println!("\nTop files by capability density (process hubs — refactoring risk per Van der Aalst):");
            println!("{:<55} {:>6}", "FILE", "CAPS");
            println!("{}", "─".repeat(63));
            for row in &file_rows {
                let file = row.get("file").map(|s| {
                    let stripped = s.trim_start_matches("file://");
                    let parts: Vec<&str> = stripped.rsplitn(3, '/').collect();
                    if parts.len() >= 2 {
                        format!("…/{}/{}", parts[1], parts[0])
                    } else {
                        stripped.chars().take(53).collect()
                    }
                }).unwrap_or_default();
                let caps = row.get("caps").cloned().unwrap_or_else(|| "0".into());
                println!("{:<55} {:>6}", file, caps);
            }
        }

        return Ok(());
    }

    // SQLite fallback
    let conn = require_db(&db)?;
    let mut stmt = conn.prepare(
        "SELECT capability, COUNT(DISTINCT file_path) as files \
         FROM capabilities GROUP BY capability ORDER BY files DESC"
    )?;
    let rows: Vec<(String, i64)> = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter_map(|r| r.ok()).collect();
    if rows.is_empty() {
        println!("No capabilities detected. Run: cpmp computer discover <path>");
        return Ok(());
    }
    println!("{:<22} {:>8}", "CAPABILITY", "FILES");
    println!("{}", "─".repeat(32));
    for (cap, files) in &rows {
        println!("{:<22} {:>8}", cap, files);
    }
    println!("\n{} capabilities (SQLite)", rows.len());
    Ok(())
}

fn routing_manifest() -> anyhow::Result<()> {
    let rows = crate::mem::sparql(crate::mem::Q_ROUTING_MANIFEST, None).unwrap_or_default();
    if !rows.is_empty() {
        let stats = crate::mem::stats(None).unwrap_or_default();
        let n = stats["triples"].as_u64().unwrap_or(0);
        println!("# cpmp Capability Routing Manifest  ({} triples in graph store)\n", n);
        println!("_alphastar/mustar/MCP/A2A: use this table to route by capability → agent + tool + verb_\n");
        println!("{:<22} {:<12} {:<28} {:<14} {}",
            "CAPABILITY", "AGENT", "MCP_TOOL", "A2A_VERB", "DESCRIPTION");
        println!("{}", "─".repeat(128));
        for row in &rows {
            let cap  = row.get("cap").cloned().unwrap_or_default();
            // Fill missing routing data from static taxonomy (graph may have older triples
            // that predate a taxonomy expansion — merge so callers always get a routable answer)
            let hint = crate::rdf::CAPABILITY_TAXONOMY.iter()
                .find(|t| t.name.eq_ignore_ascii_case(&cap));
            let ag   = row.get("agent").filter(|s| !s.is_empty()).cloned()
                .or_else(|| hint.map(|h| h.agent_hint.to_string()))
                .unwrap_or_else(|| "—".into());
            let tool = row.get("tool").filter(|s| !s.is_empty()).cloned()
                .or_else(|| hint.map(|h| h.mcp_tool.to_string()))
                .unwrap_or_else(|| "—".into());
            let verb = row.get("a2aVerb").filter(|s| !s.is_empty()).cloned()
                .or_else(|| hint.map(|h| h.a2a_verb.to_string()))
                .unwrap_or_else(|| "—".into());
            let desc: String = row.get("description").filter(|s| !s.is_empty()).cloned()
                .or_else(|| hint.map(|h| h.description.to_string()))
                .unwrap_or_default()
                .chars().take(58).collect();
            println!("{:<22} {:<12} {:<28} {:<14} {}", cap, ag, tool, verb, desc);
        }
        println!("\nStore: ~/.open-ontologies/oxigraph/");
        return Ok(());
    }

    // Static taxonomy fallback (no scan required)
    println!("# cpmp Capability Routing Manifest  (static — run `computer discover` to populate graph)\n");
    println!("{:<22} {:<12} {:<28} {:<14} {}",
        "CAPABILITY", "AGENT", "MCP_TOOL", "A2A_VERB", "DESCRIPTION");
    println!("{}", "─".repeat(128));
    for h in crate::rdf::CAPABILITY_TAXONOMY {
        let desc: String = h.description.chars().take(58).collect();
        println!("{:<22} {:<12} {:<28} {:<14} {}", h.name, h.agent_hint, h.mcp_tool, h.a2a_verb, desc);
    }
    Ok(())
}

// ─── DfLSS Cpk + Jidoka conformance ──────────────────────────────────────────

fn stats(db: PathBuf) -> anyhow::Result<()> {
    let conn = require_db(&db)?;

    // ── 1. Collect confidence scores grouped by capability name ───────────────
    let mut stmt = conn.prepare(
        "SELECT capability, confidence FROM capabilities ORDER BY capability"
    )?;
    let rows: Vec<(String, f64)> = stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
    })?.filter_map(|r| r.ok()).collect();

    if rows.is_empty() {
        println!("No capabilities detected. Run: cpmp computer discover <path>");
        return Ok(());
    }

    // Group by capability name
    let mut by_name: std::collections::BTreeMap<String, Vec<f64>> = std::collections::BTreeMap::new();
    for (name, conf) in rows {
        by_name.entry(name).or_default().push(conf);
    }

    // ── 2. Compute Cpk for each capability ────────────────────────────────────
    const USL: f64 = 1.0;
    const LSL: f64 = 0.5;
    let stats_list: Vec<crate::cpk::CapabilityStats> = by_name
        .iter()
        .map(|(name, confs)| crate::cpk::compute_cpk(name, confs, USL, LSL))
        .collect();

    // ── 3. Print Cpk table ────────────────────────────────────────────────────
    println!("# DfLSS Capability Process Indices  (USL={USL:.1}, LSL={LSL:.1})\n");
    println!("{:<22} {:>6} {:>7} {:>7} {:>7} {:>7} {:>7}  STATUS",
        "CAPABILITY", "COUNT", "MEAN", "σ", "Cp", "Cpk", "SIGMA");
    println!("{}", "─".repeat(90));

    for s in &stats_list {
        use crate::cpk::fmt_f64;
        let status = if s.std_dev < 1e-12 {
            if s.capable {
                "✓ capable (uniform)".to_string()
            } else {
                "✗ not capable (uniform, out-of-spec)".to_string()
            }
        } else if s.capable {
            "✓ capable".to_string()
        } else {
            "✗ not capable".to_string()
        };
        println!("{:<22} {:>6} {:>7} {:>7} {:>7} {:>7} {:>7}  {}",
            s.name, s.count,
            format!("{:.3}", s.mean_confidence),
            fmt_f64(s.std_dev),
            fmt_f64(s.cp),
            fmt_f64(s.cpk),
            fmt_f64(s.sigma_level),
            status,
        );
    }

    let capable_count = stats_list.iter().filter(|s| s.capable).count();
    println!("\n{}/{} capabilities meet Cpk ≥ 1.33 (Six Sigma capable)", capable_count, stats_list.len());

    // ── 4. Jidoka violation detection ─────────────────────────────────────────
    // Query OCEL events for agent field, compare against declared agent_hint.
    let mut jidoka_stmt = conn.prepare(
        "SELECT capability, agent FROM ocel_events \
         WHERE activity = 'capability_detected' \
         ORDER BY capability"
    )?;
    let ocel_rows: Vec<(String, Option<String>)> = jidoka_stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })?.filter_map(|r| r.ok()).collect();

    let mut violations: Vec<(String, String, String)> = Vec::new();
    for (cap_name, actual_agent_opt) in &ocel_rows {
        let declared = crate::rdf::CAPABILITY_TAXONOMY.iter()
            .find(|t| t.name.eq_ignore_ascii_case(cap_name))
            .map(|t| t.agent_hint);
        if let (Some(declared_agent), Some(actual_agent)) = (declared, actual_agent_opt) {
            if !actual_agent.eq_ignore_ascii_case(declared_agent) {
                violations.push((cap_name.clone(), actual_agent.clone(), declared_agent.to_string()));
            }
        }
    }

    if violations.is_empty() {
        println!("\n[jidoka] No routing violations detected — all agents conform to manifest.");
    } else {
        println!("\n[jidoka] ROUTING VIOLATIONS DETECTED ({}):", violations.len());
        println!("{:<22} {:<14} {:<14}", "CAPABILITY", "ACTUAL_AGENT", "DECLARED_AGENT");
        println!("{}", "─".repeat(52));
        for (cap, actual, declared) in &violations {
            eprintln!("[jidoka] VIOLATION: capability {} routed to {} but manifest declares {}",
                cap, actual, declared);
            println!("{:<22} {:<14} {:<14}  ← JIDOKA VIOLATION", cap, actual, declared);
        }
    }

    // ── 5. Language breakdown ─────────────────────────────────────────────────
    let mut lang_stmt = conn.prepare(
        "SELECT f.language, COUNT(DISTINCT c.capability) as caps, COUNT(c.capability) as hits \
         FROM capabilities c \
         JOIN files f ON c.file_path = f.path \
         GROUP BY f.language \
         ORDER BY hits DESC"
    )?;
    let lang_rows: Vec<(String, i64, i64)> = lang_stmt.query_map([], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?))
    })?.filter_map(|r| r.ok()).collect();

    if !lang_rows.is_empty() {
        println!("\n# Language Breakdown\n");
        println!("{:<16} {:>14} {:>8}", "LANGUAGE", "CAPABILITIES", "HITS");
        println!("{}", "─".repeat(42));
        for (lang, caps, hits) in &lang_rows {
            println!("{:<16} {:>14} {:>8}", lang, caps, hits);
        }
    }

    Ok(())
}

// ─── OCEL export + conformance replay ────────────────────────────────────────

fn export_ocel_cmd(db: PathBuf, out: PathBuf, replay: bool) -> anyhow::Result<()> {
    crate::conformance::export_ocel(&db, &out)?;

    if replay {
        let result = crate::conformance::replay_fitness(&out, &db)?;
        println!();
        println!("Fitness:   {:.4}", result.fitness);
        println!("Precision: {:.4}", result.precision);
        if !result.capability_fitness.is_empty() {
            println!("\nPer-capability fitness:");
            let mut items: Vec<_> = result.capability_fitness.iter().collect();
            items.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));
            for (cap, f) in items {
                println!("  {:<24} {:.4}", cap, f);
            }
        }
    } else {
        println!("\nNext: cpmp capability export-ocel --db {} --out {} --replay",
            db.display(), out.display());
    }

    Ok(())
}

// ─── Graph export (DOT / JSON) ────────────────────────────────────────────────

/// Return the DOT fill-color for an agent string.
fn agent_color(agent: &str) -> &'static str {
    match agent {
        "alphastar" => "lightblue",
        "mustar"    => "lightgreen",
        "groq"      => "orange",
        "human"     => "red",
        _           => "lightgray",
    }
}

/// Make a string safe for use as a DOT identifier (replaces non-alnum with `_`).
fn sanitize_dot_id(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' })
        .collect()
}

fn graph_export(format: String, out: PathBuf) -> anyhow::Result<()> {
    use std::collections::HashMap;

    // Pull capability→agent/mcp_tool from routing manifest (graph store first)
    let manifest_rows = crate::mem::sparql(crate::mem::Q_ROUTING_MANIFEST, None)
        .unwrap_or_default();

    // Pull file→capability detail edges via broad capability find
    let detail_rows = crate::mem::sparql(
        &crate::mem::q_find_capability(""),
        None,
    ).unwrap_or_default();

    // cap → (agent, mcp_tool, files[])
    let mut cap_map: HashMap<String, (String, String, Vec<String>)> = HashMap::new();

    for row in &manifest_rows {
        let cap  = row.get("cap").cloned().unwrap_or_default();
        let ag   = row.get("agent").cloned().unwrap_or_else(|| "unknown".into());
        let tool = row.get("tool").cloned().unwrap_or_default();
        if !cap.is_empty() {
            cap_map.entry(cap).or_insert((ag, tool, vec![]));
        }
    }

    for row in &detail_rows {
        let cap  = row.get("cap").cloned().unwrap_or_default();
        let file = row.get("file").map(|s| {
            s.trim_start_matches("file://")
             .rsplit('/').next().unwrap_or(s).to_string()
        }).unwrap_or_default();
        let ag   = row.get("agent").cloned().unwrap_or_else(|| "unknown".into());
        let tool = row.get("tool").cloned().unwrap_or_default();
        if !cap.is_empty() && !file.is_empty() {
            let entry = cap_map.entry(cap).or_insert((ag, tool, vec![]));
            if !entry.2.contains(&file) {
                entry.2.push(file);
            }
        }
    }

    // SQLite fallback when graph store has no data
    if cap_map.is_empty() {
        let db = PathBuf::from(".cpmp/workspace.sqlite");
        if db.exists() {
            if let Ok(conn) = crate::db::open(&db) {
                let mut stmt = conn.prepare(
                    "SELECT capability, file_path FROM capabilities ORDER BY capability"
                )?;
                let db_rows: Vec<(String, String)> = stmt.query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?.filter_map(|r| r.ok()).collect();
                for (cap, file) in &db_rows {
                    let hint = crate::rdf::CAPABILITY_TAXONOMY.iter()
                        .find(|t| t.name.eq_ignore_ascii_case(cap));
                    let ag   = hint.map(|h| h.agent_hint).unwrap_or("unknown").to_string();
                    let tool = hint.map(|h| h.mcp_tool).unwrap_or("").to_string();
                    let short = file.rsplit('/').next().unwrap_or(file).to_string();
                    let entry = cap_map.entry(cap.clone()).or_insert((ag, tool, vec![]));
                    if !entry.2.contains(&short) {
                        entry.2.push(short);
                    }
                }
            }
        }
    }

    // Static taxonomy fallback so the command always produces meaningful output
    if cap_map.is_empty() {
        for h in crate::rdf::CAPABILITY_TAXONOMY {
            cap_map.insert(
                h.name.to_string(),
                (h.agent_hint.to_string(), h.mcp_tool.to_string(), vec![]),
            );
        }
    }

    // Create output directory if needed
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let mut keys: Vec<_> = cap_map.keys().cloned().collect();
    keys.sort();

    match format.as_str() {
        "json" => {
            let mut json_map: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
            for cap in &keys {
                let (agent, mcp_tool, files) = &cap_map[cap];
                json_map.insert(cap.clone(), serde_json::json!({
                    "agent": agent,
                    "mcp_tool": mcp_tool,
                    "files": files,
                }));
            }
            let json = serde_json::to_string_pretty(&serde_json::Value::Object(json_map))?;
            std::fs::write(&out, &json)?;
            println!("JSON adjacency list written to: {}", out.display());
        }
        _ /* default: dot */ => {
            let mut dot = String::new();
            dot.push_str("digraph capabilities {\n");
            dot.push_str("    rankdir=LR;\n");
            dot.push_str("    node [shape=box, style=filled];\n\n");
            dot.push_str("    // Legend\n");
            dot.push_str("    subgraph cluster_legend {\n");
            dot.push_str("        label=\"Agent legend\";\n");
            dot.push_str("        style=dotted;\n");
            dot.push_str("        \"_alphastar\" [label=\"alphastar\", fillcolor=lightblue, shape=diamond];\n");
            dot.push_str("        \"_mustar\"    [label=\"mustar\",    fillcolor=lightgreen, shape=diamond];\n");
            dot.push_str("        \"_groq\"      [label=\"groq\",      fillcolor=orange,     shape=diamond];\n");
            dot.push_str("        \"_human\"     [label=\"human\",     fillcolor=red,        shape=diamond];\n");
            dot.push_str("        \"_unknown\"   [label=\"unknown\",   fillcolor=lightgray,  shape=diamond];\n");
            dot.push_str("    }\n\n");

            // Unique agent nodes
            let mut agents_used: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();
            for (_, (agent, _, _)) in &cap_map {
                agents_used.insert(agent.clone());
            }
            for agent in &agents_used {
                let color = agent_color(agent);
                dot.push_str(&format!(
                    "    \"agent_{agent}\" [label=\"{agent}\", fillcolor=\"{color}\", shape=diamond];\n"
                ));
            }
            dot.push('\n');

            // Capability nodes + agent→cap + cap→file edges
            let mut file_nodes_emitted: std::collections::BTreeSet<String> =
                std::collections::BTreeSet::new();

            for cap in &keys {
                let (agent, _mcp_tool, files) = &cap_map[cap];
                let color    = agent_color(agent);
                let safe_cap = sanitize_dot_id(cap);
                dot.push_str(&format!(
                    "    \"cap_{safe_cap}\" [label=\"{cap}\", fillcolor=\"{color}\", shape=ellipse];\n"
                ));
                dot.push_str(&format!(
                    "    \"agent_{agent}\" -> \"cap_{safe_cap}\" [label=\"routes\"];\n"
                ));
                for file in files.iter().take(5) {
                    let safe_file = sanitize_dot_id(file);
                    if !file_nodes_emitted.contains(&safe_file) {
                        dot.push_str(&format!(
                            "    \"file_{safe_file}\" [label=\"{file}\", fillcolor=lightyellow, shape=note];\n"
                        ));
                        file_nodes_emitted.insert(safe_file.clone());
                    }
                    dot.push_str(&format!(
                        "    \"cap_{safe_cap}\" -> \"file_{safe_file}\" [label=\"implementsCapability\"];\n"
                    ));
                }
            }

            dot.push_str("}\n");
            std::fs::write(&out, &dot)?;
            println!("GraphViz DOT written to: {}", out.display());
        }
    }

    Ok(())
}

// ─── Temporal trend analysis (Van der Aalst temporal conformance dimension) ───

/// Row from the trends query: (day, capability, agent, hits)
struct TrendRow {
    day: String,
    capability: String,
    agent: String,
    hits: i64,
}

fn trends(db: PathBuf, since: Option<String>) -> anyhow::Result<()> {
    let conn = require_db(&db)?;

    // Always apply the 7-day window; optional `since` adds a further lower-bound.
    let sql = "SELECT date(timestamp) AS day, capability, \
                      COALESCE(agent, '—') AS agent, COUNT(*) AS hits \
               FROM ocel_events \
               WHERE date(timestamp) >= date('now', '-7 days') \
                 AND (?1 IS NULL OR date(timestamp) >= ?1) \
               GROUP BY day, capability \
               ORDER BY day DESC, hits DESC";

    let mut stmt = conn.prepare(sql)?;
    let rows: Vec<TrendRow> = {
        let x: Vec<TrendRow> = stmt.query_map(
            rusqlite::params![since],
            |r| {
                Ok(TrendRow {
                    day:        r.get(0)?,
                    capability: r.get(1)?,
                    agent:      r.get(2)?,
                    hits:       r.get(3)?,
                })
            },
        )?.filter_map(|r| r.ok()).collect(); x
    };

    if rows.is_empty() {
        println!("No ocel_events with timestamps found in the last 7 days.");
        println!("Next: cpmp computer discover <path> --out <dir> [--groq]");
        return Ok(());
    }

    // ── 1. Daily hit table ────────────────────────────────────────────────────
    println!("DAILY HIT COUNTS  (ocel_events, last 7 days)\n");
    let mut last_day = String::new();
    for row in &rows {
        let day_col = if row.day != last_day {
            last_day = row.day.clone();
            row.day.clone()
        } else {
            " ".repeat(10)
        };
        println!("{}  {:<22}  {:<14}  {:>5}", day_col, row.capability, row.agent, row.hits);
    }

    // ── 2. Trend indicators ───────────────────────────────────────────────────
    // Collect distinct days (newest first) and split into recent / earlier halves.
    let mut all_days: Vec<String> = rows.iter().map(|r| r.day.clone()).collect();
    all_days.dedup();
    let half = (all_days.len() + 1) / 2;
    let recent_days:  std::collections::BTreeSet<String> = all_days[..half].iter().cloned().collect();
    let earlier_days: std::collections::BTreeSet<String> = all_days[half..].iter().cloned().collect();

    let mut recent_hits:  std::collections::BTreeMap<(String, String), i64> = std::collections::BTreeMap::new();
    let mut earlier_hits: std::collections::BTreeMap<(String, String), i64> = std::collections::BTreeMap::new();
    for row in &rows {
        let key = (row.capability.clone(), row.agent.clone());
        if recent_days.contains(&row.day) {
            *recent_hits.entry(key).or_insert(0) += row.hits;
        } else if earlier_days.contains(&row.day) {
            *earlier_hits.entry(key).or_insert(0) += row.hits;
        }
    }

    let mut all_keys: std::collections::BTreeSet<(String, String)> = std::collections::BTreeSet::new();
    all_keys.extend(recent_hits.keys().cloned());
    all_keys.extend(earlier_hits.keys().cloned());

    println!("\nTREND SUMMARY\n");
    println!("{:<22}  TREND  {:>7}  {:>7}  AGENT", "CAPABILITY", "RECENT", "EARLIER");
    println!("{}", "─".repeat(60));

    for (cap, agent) in &all_keys {
        let key = (cap.clone(), agent.clone());
        let r = *recent_hits.get(&key).unwrap_or(&0);
        let e = *earlier_hits.get(&key).unwrap_or(&0);
        let trend = if e == 0 && r > 0 {
            "↑"
        } else if r == 0 && e > 0 {
            "↓"
        } else if e > 0 && r as f64 > e as f64 * 1.2 {
            "↑"
        } else if e > 0 && (e as f64) > r as f64 * 1.2 {
            "↓"
        } else {
            "→"
        };
        println!("{:<22}    {:<5}  {:>7}  {:>7}  {}", cap, trend, r, e, agent);
    }

    Ok(())
}

fn timeline(db: PathBuf, capability: String) -> anyhow::Result<()> {
    let conn = require_db(&db)?;

    let sql = "SELECT date(timestamp) AS day, COUNT(*) AS hits \
               FROM ocel_events \
               WHERE LOWER(capability) = LOWER(?1) \
               GROUP BY day \
               ORDER BY day DESC \
               LIMIT 30";

    let mut stmt = conn.prepare(sql)?;
    let rows: Vec<(String, i64)> = {
        let x: Vec<(String, i64)> = stmt.query_map(
            rusqlite::params![capability],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?.filter_map(|r| r.ok()).collect(); x
    };

    if rows.is_empty() {
        println!("No events found for capability '{}'.", capability);
        println!("Next: cpmp computer discover <path> --out <dir>");
        return Ok(());
    }

    let max_hits = rows.iter().map(|(_, h)| *h).max().unwrap_or(1).max(1);
    const BAR_WIDTH: i64 = 40;
    let label_width = capability.len().max(10);

    println!("TIMELINE: {}\n", capability);
    for (i, (day, hits)) in rows.iter().enumerate() {
        let bar_len = (hits * BAR_WIDTH / max_hits).max(1) as usize;
        let bar: String = "█".repeat(bar_len);
        let label = if i == 0 {
            format!("{:<width$}", capability, width = label_width)
        } else {
            " ".repeat(label_width)
        };
        println!("{}  |{:<40}  {:>4}  ({})", label, bar, hits, day);
    }

    Ok(())
}

// ─── Full explain for a single capability ────────────────────────────────────

fn explain(name: String, db: PathBuf) -> anyhow::Result<()> {
    let lc = name.to_ascii_lowercase();

    // ── 1. Static taxonomy lookup ────────────────────────────────────────────
    let hint = crate::rdf::CAPABILITY_TAXONOMY.iter()
        .find(|t| t.name.to_ascii_lowercase() == lc || t.name.eq_ignore_ascii_case(&name));

    let (description, agent, mcp_tool, a2a_verb, required_input, produced_output) = match hint {
        Some(h) => (h.description, h.agent_hint, h.mcp_tool, h.a2a_verb, h.required_input, h.produced_output),
        None    => ("—", "—", "—", "—", "—", "—"),
    };

    // ── 2. Graph store: file count + scan count ──────────────────────────────
    let file_count_query = format!(
        r#"SELECT (COUNT(DISTINCT ?file) AS ?n) (COUNT(DISTINCT ?ts) AS ?scans)
WHERE {{
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    OPTIONAL {{ ?capNode <http://www.w3.org/ns/prov#generatedAtTime> ?ts }}
    FILTER(LCASE(STR(?cap)) = "{lc}")
}}"#
    );
    let file_count_rows = crate::mem::sparql(&file_count_query, None).unwrap_or_default();
    let (graph_file_count, graph_scan_count) = file_count_rows.first().map(|r| {
        let n = r.get("n").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let s = r.get("scans").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        (n, s)
    }).unwrap_or((0, 0));

    // ── 3. Top repos (group by repo prefix) ──────────────────────────────────
    let top_repos_query = format!(
        r#"SELECT ?file
WHERE {{
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(LCASE(STR(?cap)) = "{lc}")
}}"#
    );
    let top_repo_rows = crate::mem::sparql(&top_repos_query, None).unwrap_or_default();
    // Aggregate by repo (second path component after file://)
    let mut repo_counts: std::collections::BTreeMap<String, u64> = std::collections::BTreeMap::new();
    for row in &top_repo_rows {
        if let Some(file_uri) = row.get("file") {
            let path = file_uri.trim_start_matches("file://");
            // Extract repo name: /Users/sac/<repo>/... → <repo>
            let parts: Vec<&str> = path.splitn(5, '/').collect();
            let repo = if parts.len() >= 4 { parts[3] } else { path };
            *repo_counts.entry(repo.to_string()).or_insert(0) += 1;
        }
    }
    let mut top_repos: Vec<(String, u64)> = repo_counts.into_iter().collect();
    top_repos.sort_by(|a, b| b.1.cmp(&a.1));
    let top_repos = &top_repos[..top_repos.len().min(5)];

    // ── 4. Graph store temporal ──────────────────────────────────────────────
    let temporal_query = format!(
        r#"SELECT (MIN(?ts) AS ?first) (MAX(?ts) AS ?last)
WHERE {{
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap ;
             <http://www.w3.org/ns/prov#generatedAtTime> ?ts .
    FILTER(LCASE(STR(?cap)) = "{lc}")
}}"#
    );
    let temporal_rows = crate::mem::sparql(&temporal_query, None).unwrap_or_default();
    let (first_seen, last_seen) = temporal_rows.first().map(|r| {
        (
            r.get("first").cloned().unwrap_or_else(|| "—".into()),
            r.get("last").cloned().unwrap_or_else(|| "—".into()),
        )
    }).unwrap_or_else(|| ("—".into(), "—".into()));

    // ── 5. SQLite: symbols ───────────────────────────────────────────────────
    struct SymRow { name: String, kind: String, path: String }
    let sym_rows: Vec<SymRow> = if db.exists() {
        if let Ok(conn) = require_db(&db) {
            let pattern = format!("%{}%", lc);
            let mut stmt = conn.prepare(
                "SELECT s.name, s.kind, s.file_path \
                 FROM symbols s \
                 JOIN capabilities c ON s.file_path = c.file_path \
                 WHERE LOWER(c.capability) LIKE ?1 \
                 ORDER BY s.kind, s.name \
                 LIMIT 10"
            ).ok();
            if let Some(ref mut st) = stmt {
                st.query_map(rusqlite::params![pattern], |r| {
                    Ok(SymRow { name: r.get(0)?, kind: r.get(1)?, path: r.get(2)? })
                }).ok()
                  .map(|it| it.filter_map(|r| r.ok()).collect())
                  .unwrap_or_default()
            } else { vec![] }
        } else { vec![] }
    } else { vec![] };

    // ── 6. SQLite: OCEL conformance ───────────────────────────────────────────
    // avg_fitness is Option<f64>: None means fitness was never written (replay
    // not yet run), which is distinct from 0.0 (replay ran, score is zero).
    struct OcelStats { count: i64, avg_fitness: Option<f64>, violations: i64 }
    let ocel: Option<OcelStats> = if db.exists() {
        if let Ok(conn) = require_db(&db) {
            conn.query_row(
                "SELECT COUNT(*), \
                        AVG(fitness), \
                        SUM(CASE WHEN conformant=0 THEN 1 ELSE 0 END) \
                 FROM ocel_events \
                 WHERE LOWER(capability) = LOWER(?1)",
                rusqlite::params![name],
                |r| Ok(OcelStats {
                    count: r.get(0)?,
                    avg_fitness: r.get::<_, Option<f64>>(1)?,
                    violations: r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                }),
            ).ok()
        } else { None }
    } else { None };

    // ── 7. SQLite: total file count (fallback) ────────────────────────────────
    let sqlite_file_count: u64 = if db.exists() && graph_file_count == 0 {
        if let Ok(conn) = require_db(&db) {
            conn.query_row(
                "SELECT COUNT(DISTINCT file_path) FROM capabilities WHERE LOWER(capability) = LOWER(?1)",
                rusqlite::params![name],
                |r| r.get::<_, i64>(0),
            ).unwrap_or(0) as u64
        } else { 0 }
    } else { 0 };
    let total_files = if graph_file_count > 0 { graph_file_count } else { sqlite_file_count };

    // ── Render ────────────────────────────────────────────────────────────────
    let sep = "━".repeat(64);
    println!("{}", sep);
    println!("  {}  ·  {}  ·  {}  ·  verb: {}", name, agent, mcp_tool, a2a_verb);
    println!("{}", sep);
    println!();

    // Description — wrap at ~60 chars
    let words: Vec<&str> = description.split_whitespace().collect();
    let mut line = String::from("Description:  ");
    let indent    = "              ";
    let max_width = 60usize;
    let mut first_word = true;
    for word in &words {
        if first_word {
            line.push_str(word);
            first_word = false;
        } else if line.len() - line.rfind('\n').map(|p| p + 1).unwrap_or(0) + word.len() + 1 > max_width + indent.len() {
            println!("{}", line);
            line = format!("{}{}", indent, word);
        } else {
            line.push(' ');
            line.push_str(word);
        }
    }
    if !line.trim().is_empty() { println!("{}", line); }
    println!();

    println!("Input:   {}", required_input);
    println!("Output:  {}", produced_output);
    println!();

    // Portfolio presence
    if total_files > 0 || !top_repos.is_empty() {
        let source = if graph_file_count > 0 { "graph store" } else { "SQLite" };
        let repo_count = top_repos.len();
        println!("Portfolio presence:  {} files across {} repos  ({})",
            total_files, repo_count, source);
        if !top_repos.is_empty() {
            let top_str: Vec<String> = top_repos.iter()
                .map(|(r, n)| format!("{} ({})", r, n))
                .collect();
            println!("  Top repos:  {}", top_str.join("  "));
        }
        println!();
    } else {
        println!("Portfolio presence:  no scan data (run: cpmp computer discover <path>)");
        println!();
    }

    // Symbols
    if !sym_rows.is_empty() {
        println!("Symbols implementing this capability:");
        for s in &sym_rows {
            let short_path = s.path.rsplit('/').next().unwrap_or(&s.path);
            println!("  {:<6} {:<36} {}", s.kind, s.name, short_path);
        }
        println!();
    }

    // OCEL conformance
    if let Some(ref o) = ocel {
        if o.count > 0 {
            println!("Conformance:");
            let fitness_str = match o.avg_fitness {
                Some(f) => format!("{:.4}", f),
                None    => "— (run: cpmp capability export-ocel --replay)".to_string(),
            };
            println!("  OCEL events: {}   fitness: {}   Jidoka violations: {}",
                o.count, fitness_str, o.violations);
            println!();
        }
    }

    // Agent routing
    println!("Agent routing:");
    println!("  MCP tool:   {}", mcp_tool);
    println!("  A2A verb:   {}", a2a_verb);
    println!("  Required:   {}", required_input);
    println!("  Produces:   {}", produced_output);
    println!();

    // Temporal
    println!("Temporal:");
    if first_seen != "—" {
        println!("  First seen: {}", first_seen);
        println!("  Last seen:  {}", last_seen);
        println!("  Scans:      {}", graph_scan_count);
    } else {
        println!("  No temporal data (graph store empty — run: cpmp computer discover <path>)");
    }
    println!("{}", sep);

    Ok(())
}

// ─── Symbol lookup for a named capability ────────────────────────────────────

fn symbols_cmd(capability: String, db: PathBuf) -> anyhow::Result<()> {
    // Slugify capability name the same way rdf.rs does, to match stored IRIs.
    let slug: String = capability.chars().map(|c| {
        if c.is_ascii_alphanumeric() || c == '_' { c.to_ascii_lowercase() } else { '_' }
    }).collect();

    // ── 1. Graph store (primary) ─────────────────────────────────────────────
    let query = crate::mem::q_capability_symbols(&slug);
    let rows  = crate::mem::sparql(&query, None).unwrap_or_default();

    if !rows.is_empty() {
        println!("# Symbols for capability: {}  (graph store)\n", capability);
        println!("{:<12} {:<40} {}", "KIND", "SYMBOL_NAME", "FILE");
        println!("{}", "─".repeat(100));
        for row in &rows {
            let kind = row.get("kind").cloned().unwrap_or_else(|| "—".into());
            let name = row.get("name").cloned().unwrap_or_else(|| "—".into());
            let file = row.get("file").map(|s| {
                s.trim_start_matches("file://")
                 .rsplit('/').next().unwrap_or(s).to_string()
            }).unwrap_or_default();
            println!("{:<12} {:<40} {}", kind, name, file);
        }
        println!("\n{} symbols (graph store)", rows.len());
        return Ok(());
    }

    // ── 2. SQLite fallback ───────────────────────────────────────────────────
    if !db.exists() {
        println!("No capability symbols found for '{}' (graph store empty).", capability);
        println!("Next: cpmp computer discover <path> --out <dir>");
        return Ok(());
    }
    let conn = require_db(&db)?;
    let pattern = format!("%{}%", capability.to_ascii_lowercase());
    let mut stmt = conn.prepare(
        "SELECT s.name, s.kind, s.file_path \
         FROM symbols s \
         JOIN capabilities c ON s.file_path = c.file_path \
         WHERE LOWER(c.capability) LIKE ?1 \
         ORDER BY s.kind, s.name"
    )?;
    let sym_rows: Vec<(String, String, String)> = stmt.query_map(
        rusqlite::params![pattern],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?.filter_map(|r| r.ok()).collect();

    if sym_rows.is_empty() {
        println!("No symbols found for capability '{}'.", capability);
        println!("Next: cpmp computer discover <path> --out <dir> [--groq]");
        return Ok(());
    }

    println!("# Symbols for capability: {}  (SQLite)\n", capability);
    println!("{:<12} {:<40} {}", "KIND", "SYMBOL_NAME", "FILE");
    println!("{}", "─".repeat(100));
    for (name, kind, path) in &sym_rows {
        let short = path.rsplit('/').next().unwrap_or(path);
        println!("{:<12} {:<40} {}", kind, name, short);
    }
    println!("\n{} symbols (SQLite)", sym_rows.len());
    Ok(())
}

// ─── Capability gap prediction (Van der Aalst co-occurrence inference) ────────

/// Confidence tier derived from co-occurrence count.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Confidence {
    Low,
    Medium,
    High,
}

impl Confidence {
    fn from_count(count: u64) -> Self {
        if count >= 500 {
            Confidence::High
        } else if count >= 200 {
            Confidence::Medium
        } else {
            Confidence::Low
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Confidence::High   => "HIGH",
            Confidence::Medium => "MEDIUM",
            Confidence::Low    => "LOW",
        }
    }

    /// Parse a CLI threshold string into the minimum Confidence level.
    fn from_str(s: &str) -> Confidence {
        match s.to_ascii_lowercase().as_str() {
            "high"         => Confidence::High,
            "low"          => Confidence::Low,
            _              => Confidence::Medium, // default / "medium"
        }
    }
}

/// A predicted capability gap: a repo that has the co-partners but not the
/// missing capability.
struct GapRow {
    repo:        String,
    missing_cap: String,
    /// Sorted, comma-joined partner capability names.
    co_partners: String,
    /// The max co_count across all partners pointing to this gap — used as
    /// FILES_AT_RISK and to derive confidence.
    files_at_risk: u64,
    confidence:  Confidence,
}

/// Query the graph store for all capability co-occurrence pairs with
/// co_count ≥ 100 (we filter to ≥200 in Rust after merging partners).
/// Returns Vec<(cap1, cap2, co_count)>.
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
                    // strip xsd type annotation if present
                    let s = v.split("^^").next().unwrap_or(v).trim_matches('"');
                    s.parse::<u64>().ok()
                })
                .unwrap_or(0);
            if cap1.is_empty() || cap2.is_empty() { return None; }
            Some((cap1, cap2, count))
        })
        .collect()
}

/// Query the graph store for all (repo, capability) pairs.
/// Returns HashMap<repo_name, HashSet<capability_name>>.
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

        // Extract repo name: file:///Users/sac/<repo>/... → <repo>
        let path = file_uri
            .trim_start_matches("file:///Users/sac/")
            .trim_start_matches("file://");
        let repo = path.split('/').next().unwrap_or("").to_string();
        if repo.is_empty() { continue; }

        coverage.entry(repo).or_default().insert(cap);
    }

    coverage
}

fn gap(min_confidence: String, repo_filter: Option<String>) -> anyhow::Result<()> {
    // ── 1. Check graph store availability ────────────────────────────────────
    if !crate::mem::is_available() {
        anyhow::bail!(
            "open-ontologies graph store is unavailable.\n\
             Run: cpmp computer discover <path> --out .cpmp\n\
             to populate the graph store, then retry."
        );
    }

    let min_conf = Confidence::from_str(&min_confidence);

    // ── 2. Load co-occurrence rules from graph store ──────────────────────────
    let rules = get_co_occurrence_rules();
    if rules.is_empty() {
        println!("No co-occurrence data found in graph store.");
        println!("Next: cpmp portfolio scan  (or: cpmp computer discover <path>)");
        return Ok(());
    }

    // Filter to rules with co_count ≥ 100 (Low threshold — we filter by confidence later)
    let rules: Vec<(String, String, u64)> = rules
        .into_iter()
        .filter(|(_, _, count)| *count >= 100)
        .collect();

    // ── 3. Load coverage matrix: repo → set of capabilities ──────────────────
    let coverage = get_coverage_by_repo();
    if coverage.is_empty() {
        println!("No capability coverage data found in graph store.");
        println!("Next: cpmp portfolio scan");
        return Ok(());
    }

    // Apply repo filter early to limit work
    let repos_to_check: Vec<(&String, &std::collections::HashSet<String>)> = coverage
        .iter()
        .filter(|(repo, _)| {
            repo_filter.as_ref().map(|f| *repo == f).unwrap_or(true)
        })
        .collect();

    // ── 4. Apply gap rules ────────────────────────────────────────────────────
    // For each (cap1, cap2, co_count) rule:
    //   - If repo has cap1 but NOT cap2 → gap for cap2 (partner = cap1)
    //   - If repo has cap2 but NOT cap1 → gap for cap1 (partner = cap2)
    //
    // key: (repo, missing_cap) → Vec<(partner_cap, co_count)>
    let mut gap_map: std::collections::HashMap<
        (String, String),
        Vec<(String, u64)>,
    > = std::collections::HashMap::new();

    for (repo, caps) in &repos_to_check {
        for (cap1, cap2, count) in &rules {
            let has1 = caps.contains(cap1);
            let has2 = caps.contains(cap2);
            if has1 && !has2 {
                gap_map
                    .entry((repo.to_string(), cap2.clone()))
                    .or_default()
                    .push((cap1.clone(), *count));
            }
            if has2 && !has1 {
                gap_map
                    .entry((repo.to_string(), cap1.clone()))
                    .or_default()
                    .push((cap2.clone(), *count));
            }
        }
    }

    // ── 5. Build output rows, aggregate partners, compute confidence ──────────
    let mut rows: Vec<GapRow> = gap_map
        .into_iter()
        .filter_map(|((repo, missing_cap), partners)| {
            // Use the maximum co_count as files_at_risk and confidence driver
            let max_count = partners.iter().map(|(_, c)| *c).max().unwrap_or(0);
            let confidence = Confidence::from_count(max_count);

            // Apply min_confidence threshold
            if confidence < min_conf { return None; }

            // Aggregate partner names (sorted, deduplicated)
            let mut partner_names: Vec<String> = partners.into_iter().map(|(p, _)| p).collect();
            partner_names.sort();
            partner_names.dedup();
            let co_partners = partner_names.join(",");

            Some(GapRow {
                repo,
                missing_cap,
                co_partners,
                files_at_risk: max_count,
                confidence,
            })
        })
        .collect();

    if rows.is_empty() {
        println!("No capability gaps found at confidence >= {}.", min_confidence.to_uppercase());
        println!("(Try --min-confidence low to see weaker signals.)");
        return Ok(());
    }

    // Sort: HIGH first, then by files_at_risk descending, then by repo + cap
    rows.sort_by(|a, b| {
        b.confidence.cmp(&a.confidence)
            .then(b.files_at_risk.cmp(&a.files_at_risk))
            .then(a.repo.cmp(&b.repo))
            .then(a.missing_cap.cmp(&b.missing_cap))
    });

    // ── 6. Render table ───────────────────────────────────────────────────────
    let title = match &repo_filter {
        Some(r) => format!("Predicted Capability Gaps for {}  (co-occurrence ≥ 100 files)", r),
        None    => "Predicted Capability Gaps  (based on co-occurrence rules)".to_string(),
    };
    println!("{}", title);
    let sep = "─".repeat(84);
    println!("{}", sep);
    println!("{:<18} {:<18} {:<26} {:>14}  {}", "REPO", "MISSING_CAP", "CO_PARTNERS", "FILES_AT_RISK", "CONFIDENCE");
    println!("{}", sep);

    for row in &rows {
        // Truncate long fields for display
        let repo_d:    String = row.repo.chars().take(17).collect();
        let cap_d:     String = row.missing_cap.chars().take(17).collect();
        let partners_d: String = row.co_partners.chars().take(25).collect();
        println!("{:<18} {:<18} {:<26} {:>14}  {}",
            repo_d, cap_d, partners_d, row.files_at_risk, row.confidence.label());
    }

    println!("{}", sep);
    println!();
    println!("Rule basis: if a repo has ALL of {{co_partners}} but NOT {{missing_cap}},");
    println!("and the co-occurrence of those partners with missing_cap is ≥ 100 files");
    println!("in the rest of the portfolio, flag as a gap.");
    println!();
    println!("{} gaps shown  (min confidence: {})", rows.len(), min_confidence.to_uppercase());
    Ok(())
}

// ─── Regression detection (Van der Aalst non-deletion + Jidoka) ───────────────

fn regression(db: PathBuf, scan_a: Option<String>, scan_b: Option<String>) -> anyhow::Result<()> {
    let conn = require_db(&db)?;

    // Resolve scan IDs.
    let sid_a = scan_a.as_deref().unwrap_or("");
    let sid_b = scan_b.as_deref().unwrap_or("");

    let deltas = crate::db::compare_scans(&conn, sid_a, sid_b)?;

    if deltas.is_empty() {
        println!("No scan data found. Run: cpmp computer discover <path> --out <dir>");
        println!("(Two finished scans are required to compute a regression report.)");
        return Ok(());
    }

    // Fetch resolved scan ids for display header.
    let scan_ids = crate::db::latest_scan_ids(&conn)?;
    let display_a = scan_a.as_deref().unwrap_or(scan_ids.get(1).map(|s| s.as_str()).unwrap_or("(none)"));
    let display_b = scan_b.as_deref().unwrap_or(scan_ids.first().map(|s| s.as_str()).unwrap_or("(none)"));
    let short_a: String = display_a.chars().take(7).collect();
    let short_b: String = display_b.chars().take(7).collect();

    // Fetch timestamps for each scan run.
    let ts_for = |sid: &str| -> String {
        if sid.is_empty() { return "—".into(); }
        conn.query_row(
            "SELECT COALESCE(finished_at, timestamp, '') FROM scan_runs WHERE id = ?1",
            [sid],
            |r| r.get::<_, String>(0),
        ).unwrap_or_default()
          .chars().take(19).collect::<String>()
          .replace('T', " ")
    };
    let ts_a = ts_for(display_a);
    let ts_b = ts_for(display_b);

    println!("Capability Regression Report");
    println!("Comparing scan {} ({}) → scan {} ({})", short_a, ts_a, short_b, ts_b);
    println!();
    println!("{:<12} {:<24} {:>7} {:>7} {:>6}", "STATUS", "CAPABILITY", "BEFORE", "AFTER", "DELTA");
    println!("{}", "─".repeat(60));

    let mut regression_count = 0usize;
    let mut lost_count = 0usize;

    for d in &deltas {
        let (status_label, marker) = match d.status.as_str() {
            "regression" => { regression_count += 1; ("REGRESSION", " ⚠") }
            "lost"       => { regression_count += 1; lost_count += 1; ("LOST", " ✗ LOST ENTIRELY") }
            "growth"     => ("GROWTH", " ✓"),
            "new"        => ("NEW", " ✓"),
            _            => ("STABLE", ""),
        };
        let delta_str = if d.delta > 0 {
            format!("+{}", d.delta)
        } else {
            format!("{}", d.delta)
        };
        println!(
            "{:<12} {:<24} {:>7} {:>7} {:>6}{}",
            status_label, d.capability, d.count_a, d.count_b, delta_str, marker
        );

        // Jidoka: emit a warning to stderr for lost capabilities.
        if d.status == "lost" {
            eprintln!(
                "[jidoka] LOST: capability '{}' had {} files in scan {} but 0 in scan {}",
                d.capability, d.count_a, short_a, short_b
            );
        }
    }

    println!("{}", "─".repeat(60));
    println!();

    if regression_count == 0 && lost_count == 0 {
        println!("[jidoka] No regressions detected — capability counts are stable or growing.");
    } else {
        let msg = match (regression_count, lost_count) {
            (r, 0) => format!("[jidoka] {} regression(s) detected — raise andon? (y/n)", r),
            (r, l) => format!(
                "[jidoka] {} regression(s), {} capability/capabilities lost entirely — raise andon? (y/n)",
                r, l
            ),
        };
        eprintln!("{}", msg);
        println!("{}", msg);
    }

    Ok(())
}

// ─── Capability health audit ──────────────────────────────────────────────────

/// Run a SPARQL ASK query and return true/false (false on any error).
fn sparql_ask(query: &str) -> bool {
    let dir = {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        format!("{}/.open-ontologies", home)
    };
    let out = std::process::Command::new("open-ontologies")
        .args(["ontology", "sparql",
               "--sparql_query", query,
               "--data_dir", &dir])
        .output();

    let bytes = match out {
        Ok(o) if o.status.success() => o.stdout,
        _ => return false,
    };
    // open-ontologies returns {"result": true} or {"result": false} for ASK queries.
    // It may also return SPARQL 1.1 JSON {"boolean": true}.
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    if let Some(b) = v.get("result").and_then(|x| x.as_bool()) {
        return b;
    }
    if let Some(b) = v.get("boolean").and_then(|x| x.as_bool()) {
        return b;
    }
    // Fallback: treat non-empty results array as true
    if let Some(arr) = v.get("results").and_then(|x| x.as_array()) {
        return !arr.is_empty();
    }
    false
}

/// Run a SPARQL SELECT and return the integer value of the first variable in
/// the first row.  Returns 0 on any error.
fn sparql_count(query: &str) -> u64 {
    let rows = crate::mem::sparql(query, None).unwrap_or_default();
    rows.first()
        .and_then(|row| row.values().next())
        .and_then(|v| {
            // strip xsd type annotation if present
            let s = v.split("^^").next().unwrap_or(v).trim_matches('"');
            s.parse::<u64>().ok()
        })
        .unwrap_or(0)
}

/// Count distinct repos (by /Users/sac/<repo>/ prefix) implementing a capability.
fn coverage_repo_count(cap_name: &str) -> u64 {
    let query = format!(
        r#"SELECT DISTINCT ?file
WHERE {{
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?label .
    FILTER(LCASE(STR(?label)) = "{}")
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}}"#,
        cap_name.to_ascii_lowercase()
    );
    let rows = crate::mem::sparql(&query, None).unwrap_or_default();
    let mut repos = std::collections::HashSet::new();
    for row in &rows {
        if let Some(uri) = row.get("file") {
            let path = uri
                .trim_start_matches("file:///Users/sac/")
                .trim_start_matches("file://");
            let repo = path.split('/').next().unwrap_or("").to_string();
            if !repo.is_empty() {
                repos.insert(repo);
            }
        }
    }
    repos.len() as u64
}

/// Compute grade letter from passing / total criteria counts.
fn audit_grade(pass: u8, total: u8) -> char {
    if total == 0 { return 'D'; }
    match total - pass {
        0 => 'A',
        1 => 'B',
        2 => 'C',
        _ => 'D',
    }
}

fn audit() -> anyhow::Result<()> {
    let graph_available = crate::mem::is_available();

    // ── Header ────────────────────────────────────────────────────────────────
    println!("Capability Health Audit  ({} taxonomy entries × 5 criteria)",
        crate::rdf::CAPABILITY_TAXONOMY.len());
    let sep = "━".repeat(98);
    println!("{}", sep);
    println!();

    println!("{:<22} {:<8} {:<9} {:<10} {:<9} {:<9} {:<10} {}",
        "CAPABILITY", "AGENT", "ROUTING", "EVIDENCE", "SYMBOLS", "FITNESS", "COVERAGE", "SCORE");
    let row_sep = "─".repeat(98);
    println!("{}", row_sep);

    struct AuditRow {
        name:          String,
        agent:         String,
        agent_ok:      bool,
        routing_ok:    bool,
        evidence_ok:   bool,
        symbols_ok:    bool,
        fitness_ok:    Option<bool>, // None = N/A (graph unavailable)
        coverage:      u64,
        grade:         char,
    }

    let mut rows: Vec<AuditRow> = Vec::new();
    let mut grade_counts = [0u32; 4]; // A, B, C, D

    for hint in crate::rdf::CAPABILITY_TAXONOMY {
        // ── AGENT criterion ─────────────────────────────────────────────────
        let agent_ok = !hint.agent_hint.is_empty() && hint.agent_hint != "—";

        // ── ROUTING criterion ────────────────────────────────────────────────
        let routing_ok = if graph_available {
            let q = format!(
                "ASK {{ <urn:cpmp:capability:{slug}> <urn:cpmp:agentHint> ?a ; <urn:cpmp:mcpTool> ?t }}",
                slug = crate::rdf::slug(hint.name)
            );
            sparql_ask(&q)
        } else {
            false
        };

        // ── EVIDENCE criterion ───────────────────────────────────────────────
        let evidence_ok = if graph_available {
            let q = format!(
                "SELECT (COUNT(DISTINCT ?f) AS ?n) WHERE {{ ?f <urn:cpmp:implementsCapability> <urn:cpmp:capability:{slug}> . }}",
                slug = crate::rdf::slug(hint.name)
            );
            sparql_count(&q) >= 2
        } else {
            false
        };

        // ── SYMBOLS criterion ────────────────────────────────────────────────
        let symbols_ok = if graph_available {
            let q = format!(
                "ASK {{ ?sym <urn:cpmp:relatesTo> <urn:cpmp:capability:{slug}> }}",
                slug = crate::rdf::slug(hint.name)
            );
            sparql_ask(&q)
        } else {
            false
        };

        // ── FITNESS criterion ────────────────────────────────────────────────
        let fitness_ok: Option<bool> = if graph_available {
            let q = format!(
                "ASK {{ <urn:cpmp:capability:{slug}> <urn:cpmp:fitnessScore> ?s }}",
                slug = crate::rdf::slug(hint.name)
            );
            Some(sparql_ask(&q))
        } else {
            None
        };

        // ── COVERAGE ─────────────────────────────────────────────────────────
        let coverage = if graph_available {
            coverage_repo_count(hint.name)
        } else {
            0
        };

        // ── Grade ─────────────────────────────────────────────────────────────
        let mut passing: u8 = 0;
        let mut total_criteria: u8 = 0;

        total_criteria += 1; if agent_ok    { passing += 1; }
        total_criteria += 1; if routing_ok  { passing += 1; }
        total_criteria += 1; if evidence_ok { passing += 1; }
        total_criteria += 1; if symbols_ok  { passing += 1; }
        // Fitness: Some(true) → pass; Some(false) → fail; None → N/A (skip)
        match fitness_ok {
            Some(true)  => { total_criteria += 1; passing += 1; }
            Some(false) => { total_criteria += 1; }
            None        => {}
        }

        let g = audit_grade(passing, total_criteria);
        grade_counts[match g { 'A' => 0, 'B' => 1, 'C' => 2, _ => 3 }] += 1;

        rows.push(AuditRow {
            name:        hint.name.to_string(),
            agent:       hint.agent_hint.to_string(),
            agent_ok,
            routing_ok,
            evidence_ok,
            symbols_ok,
            fitness_ok,
            coverage,
            grade:       g,
        });
    }

    // Sort: D first (worst first — shows what needs fixing), then C, B, A
    rows.sort_by(|a, b| {
        let grade_order = |g: char| match g { 'D' => 0, 'C' => 1, 'B' => 2, 'A' => 3, _ => 4 };
        grade_order(a.grade).cmp(&grade_order(b.grade))
            .then(a.name.cmp(&b.name))
    });

    for row in &rows {
        let fitness_col = match row.fitness_ok {
            Some(true)  => "✓".to_string(),
            Some(false) => "✗".to_string(),
            None        => "N/A".to_string(),
        };
        let coverage_col = format!("{}/9", row.coverage.min(9));
        println!(
            "{:<22} {:<8} {:<9} {:<10} {:<9} {:<9} {:<10} {}",
            row.name,
            row.agent,
            if row.routing_ok  { "✓" } else { "✗" },
            if row.evidence_ok { "✓" } else { "✗" },
            if row.symbols_ok  { "✓" } else { "✗" },
            fitness_col,
            coverage_col,
            row.grade,
        );
    }

    println!("{}", row_sep);
    println!();
    println!("A: {}   B: {}   C: {}   D: {}   ({} total)",
        grade_counts[0], grade_counts[1], grade_counts[2], grade_counts[3],
        crate::rdf::CAPABILITY_TAXONOMY.len());
    println!();
    println!("Criteria:");
    println!("  AGENT:    Has a non-unknown agent_hint in CAPABILITY_TAXONOMY");
    println!("  ROUTING:  Has agentHint + mcpTool triples in graph store");
    println!("  EVIDENCE: Has ≥2 files implementing it in graph store");
    println!("  SYMBOLS:  Has ≥1 symbol linked via cpmp:relatesTo in graph store");
    println!("  FITNESS:  Has a fitnessScore triple in graph store (from conformance replay)");
    println!("  COVERAGE: Present in N/9 repos (from graph store)");

    if !graph_available {
        println!();
        println!("NOTE: Graph store unavailable — ROUTING/EVIDENCE/SYMBOLS/FITNESS all show ✗.");
        println!("      Run: cpmp computer discover <path> --out .cpmp  to populate the graph.");
    }

    // ── Groq-inferred capabilities not in taxonomy ─────────────────────────────
    if graph_available {
        let inferred_q = r#"SELECT DISTINCT ?cap
WHERE {
    ?capNode a <urn:cpmp:Capability> ;
             <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap ;
             <http://www.w3.org/2004/02/skos/core#notation> "INFERRED" .
}"#;
        let inferred_rows = crate::mem::sparql(inferred_q, None).unwrap_or_default();
        let taxonomy_names: std::collections::HashSet<String> = crate::rdf::CAPABILITY_TAXONOMY
            .iter()
            .map(|h| h.name.to_ascii_lowercase())
            .collect();

        let orphans: Vec<String> = inferred_rows
            .into_iter()
            .filter_map(|row| row.get("cap").cloned())
            .filter(|cap| !taxonomy_names.contains(&cap.to_ascii_lowercase()))
            .collect();

        if !orphans.is_empty() {
            println!();
            println!("Groq-inferred capabilities NOT in CAPABILITY_TAXONOMY ({}):", orphans.len());
            println!("These all fail ROUTING and SYMBOLS criteria — add taxonomy entries to fix.");
            println!("{}", "─".repeat(60));
            for cap in &orphans {
                println!("  [INFERRED]  {}  →  needs taxonomy entry", cap);
            }
        }
    }

    println!();
    Ok(())
}
