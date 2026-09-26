use clap::{Args, Subcommand};
use std::path::PathBuf;

#[derive(Args)]
pub struct ReportArgs {
    #[command(subcommand)]
    pub command: ReportCmd,
}

#[derive(Subcommand)]
pub enum ReportCmd {
    /// Emit all Markdown reports from catalog
    Emit {
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
        #[arg(long, default_value = ".cpmp/reports")]
        out: PathBuf,
    },
    /// Generate Van der Aalst DMADV + TPS process capability intelligence report
    VanDerAalst {
        /// SQLite catalog produced by `computer discover`
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: PathBuf,
        /// Output Markdown file
        #[arg(long, default_value = ".cpmp/reports/PROCESS_CAPABILITY_INTELLIGENCE.md")]
        out: PathBuf,
    },
}

pub fn run(args: ReportArgs) -> anyhow::Result<()> {
    match args.command {
        ReportCmd::Emit { db, out } => emit(db, out),
        ReportCmd::VanDerAalst { db, out } => van_der_aalst(db, out),
    }
}

fn emit(db: PathBuf, out: PathBuf) -> anyhow::Result<()> {
    if !db.exists() {
        return Err(anyhow::anyhow!(
            "No catalog found at: {}\n\nNext:\n  cpmp computer discover <path> --out .cpmp",
            db.display()
        ));
    }
    let conn = crate::db::open(&db).map_err(|e| anyhow::anyhow!("{}", e))?;
    let paths = crate::report::emit_all(&conn, &out).map_err(|e| anyhow::anyhow!("{}", e))?;
    println!("Reports emitted:");
    for p in &paths {
        println!("  {}", p.display());
    }
    Ok(())
}

// ─── Van der Aalst DMADV + TPS report ────────────────────────────────────────

fn van_der_aalst(db: PathBuf, out: PathBuf) -> anyhow::Result<()> {
    let timestamp = chrono::Utc::now().to_rfc3339();

    // ── Section 1: Portfolio Capability Surface ───────────────────────────────
    // Prefer graph store; fall back to SQLite.
    let graph_rows = crate::mem::sparql(crate::mem::Q_ROUTING_MANIFEST, None).unwrap_or_default();
    let detail_rows = crate::mem::sparql(
        &crate::mem::q_find_capability(""),
        None,
    ).unwrap_or_default();

    // Build cap → (agent, mcp_tool, files, evidence_type)
    use std::collections::HashMap;
    let mut cap_info: HashMap<String, (String, String, Vec<String>, String)> = HashMap::new();

    for row in &graph_rows {
        let cap  = row.get("cap").cloned().unwrap_or_default();
        let ag   = row.get("agent").cloned().unwrap_or_else(|| "unknown".into());
        let tool = row.get("tool").cloned().unwrap_or_default();
        if !cap.is_empty() {
            cap_info.entry(cap).or_insert((ag, tool, vec![], String::new()));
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
            let entry = cap_info.entry(cap).or_insert((ag, tool, vec![], String::new()));
            if !entry.2.contains(&file) {
                entry.2.push(file);
            }
        }
    }

    // SQLite fallback
    let mut sqlite_caps: Vec<(String, String, String, String, f64)> = vec![];
    let mut ocel_gaps: Vec<(String, String, String, i64)> = vec![];
    let conn_opt = if db.exists() {
        crate::db::open(&db).ok()
    } else {
        None
    };

    if let Some(ref conn) = conn_opt {
        let mut stmt = conn.prepare(
            "SELECT capability, file_path, classification, evidence_type, confidence \
             FROM capabilities ORDER BY capability"
        )?;
        sqlite_caps = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                r.get::<_, Option<f64>>(4)?.unwrap_or(0.0),
            ))
        })?.filter_map(|r| r.ok()).collect();

        // Populate cap_info from SQLite if graph store returned nothing
        if cap_info.is_empty() {
            for (cap, file, classification, ev_type, _conf) in &sqlite_caps {
                let hint = crate::rdf::CAPABILITY_TAXONOMY.iter()
                    .find(|t| t.name.eq_ignore_ascii_case(cap));
                let ag   = hint.map(|h| h.agent_hint).unwrap_or("unknown").to_string();
                let tool = hint.map(|h| h.mcp_tool).unwrap_or("").to_string();
                let short = file.rsplit('/').next().unwrap_or(file).to_string();
                let entry = cap_info.entry(cap.clone())
                    .or_insert((ag, tool, vec![], classification.clone()));
                if !entry.2.contains(&short) {
                    entry.2.push(short);
                }
                entry.3 = classification.clone();
                // evidence_type
                if entry.3.is_empty() { entry.3 = ev_type.clone(); }
            }
        }

        // OCEL conformance gaps (Section 5)
        let mut stmt2 = conn.prepare(
            "SELECT capability, activity, agent, conformant \
             FROM ocel_events WHERE conformant = 0 ORDER BY capability LIMIT 100"
        )?;
        ocel_gaps = stmt2.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?.unwrap_or_else(|| "—".into()),
                r.get::<_, i64>(3)?,
            ))
        })?.filter_map(|r| r.ok()).collect();
    }

    // Ensure static taxonomy entries are represented
    if cap_info.is_empty() {
        for h in crate::rdf::CAPABILITY_TAXONOMY {
            cap_info.insert(
                h.name.to_string(),
                (h.agent_hint.to_string(), h.mcp_tool.to_string(), vec![], "LIVE".to_string()),
            );
        }
    }

    // ── Section 2: Agent Load (graph store queries A) ────────────────────────
    let agent_rows = crate::mem::sparql(crate::mem::Q_AGENT_LOAD, None).unwrap_or_default();

    // ── Section 3: INFERRED vs LIVE (graph store query B) ────────────────────
    let class_rows = crate::mem::sparql(crate::mem::Q_CLASSIFICATION_RATIO, None)
        .unwrap_or_default();

    // ── Section 4: Top files (graph store query C) ───────────────────────────
    let file_rows = crate::mem::sparql(crate::mem::Q_TOP_FILES, None).unwrap_or_default();

    // ── Build the Markdown ────────────────────────────────────────────────────
    let mut md = String::new();

    md.push_str("# Process Capability Intelligence Report\n");
    md.push_str(&format!("_Generated {timestamp}. Van der Aalst DMADV + TPS framework._\n\n"));

    // Section 1
    md.push_str("## 1. Portfolio Capability Surface\n\n");
    md.push_str("| capability | agent | files | evidence_type | mcp_tool |\n");
    md.push_str("| ---------- | ----- | ----: | ------------- | -------- |\n");

    let mut cap_keys: Vec<_> = cap_info.keys().cloned().collect();
    cap_keys.sort();
    for cap in &cap_keys {
        let (agent, mcp_tool, files, ev_type) = &cap_info[cap];
        // Resolve evidence_type from static taxonomy if missing
        let ev = if ev_type.is_empty() {
            let hint = crate::rdf::CAPABILITY_TAXONOMY.iter()
                .find(|t| t.name.eq_ignore_ascii_case(cap));
            hint.map(|_| "LIVE").unwrap_or("INFERRED")
        } else {
            ev_type.as_str()
        };
        md.push_str(&format!(
            "| {} | {} | {} | {} | {} |\n",
            cap, agent, files.len(), ev, mcp_tool
        ));
    }

    // Section 2
    md.push_str("\n## 2. Agent Load Distribution\n\n");
    if !agent_rows.is_empty() {
        let total_inv: u64 = agent_rows.iter()
            .filter_map(|r| r.get("invocations").and_then(|v| v.parse::<u64>().ok()))
            .sum();
        md.push_str("| agent | capabilities | invocations | % of total |\n");
        md.push_str("| ----- | -----------: | ----------: | ---------: |\n");
        for row in &agent_rows {
            let agent = row.get("agent").cloned().unwrap_or_else(|| "(unrouted)".into());
            let caps  = row.get("caps").cloned().unwrap_or_else(|| "0".into());
            let inv   = row.get("invocations").cloned().unwrap_or_else(|| "0".into());
            let inv_n = inv.parse::<u64>().unwrap_or(0);
            let pct   = if total_inv > 0 { inv_n * 100 / total_inv } else { 0 };
            md.push_str(&format!("| {} | {} | {} | {}% |\n", agent, caps, inv, pct));
        }
    } else {
        // Synthesise from static taxonomy
        let mut agent_cap_count: HashMap<&str, usize> = HashMap::new();
        for h in crate::rdf::CAPABILITY_TAXONOMY {
            *agent_cap_count.entry(h.agent_hint).or_insert(0) += 1;
        }
        let total: usize = crate::rdf::CAPABILITY_TAXONOMY.len();
        md.push_str("| agent | capabilities | invocations | % of total |\n");
        md.push_str("| ----- | -----------: | ----------: | ---------: |\n");
        let mut ac_vec: Vec<_> = agent_cap_count.into_iter().collect();
        ac_vec.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (agent, n) in &ac_vec {
            let pct = n * 100 / total;
            md.push_str(&format!("| {} | {} | — | {}% |\n", agent, n, pct));
        }
        md.push_str("\n_Source: static taxonomy (no graph store data yet)._\n");
    }

    // Section 3
    md.push_str("\n## 3. INFERRED vs DECLARED Ratio\n\n");
    md.push_str("_INFERRED caps are Groq semantic inference. LIVE caps are keyword-confirmed._\n\n");
    if !class_rows.is_empty() {
        let total_caps: u64 = class_rows.iter()
            .filter_map(|r| r.get("n").and_then(|v| v.parse::<u64>().ok()))
            .sum();
        md.push_str("| classification | count | % |\n");
        md.push_str("| -------------- | ----: | -: |\n");
        for row in &class_rows {
            let cls   = row.get("classification").cloned().unwrap_or_default();
            let n_val = row.get("n").cloned().unwrap_or_else(|| "0".into());
            let n_num = n_val.parse::<u64>().unwrap_or(0);
            let pct   = if total_caps > 0 { n_num * 100 / total_caps } else { 0 };
            md.push_str(&format!("| {} | {} | {}% |\n", cls, n_val, pct));
        }
    } else if !sqlite_caps.is_empty() {
        // Compute from SQLite
        let mut counts: HashMap<String, usize> = HashMap::new();
        for (_, _, classification, _, _) in &sqlite_caps {
            *counts.entry(classification.clone()).or_insert(0) += 1;
        }
        let total = sqlite_caps.len() as u64;
        md.push_str("| classification | count | % |\n");
        md.push_str("| -------------- | ----: | -: |\n");
        let mut cv: Vec<_> = counts.into_iter().collect();
        cv.sort_by_key(|(k, _)| k.clone());
        for (cls, n) in &cv {
            let pct = (*n as u64) * 100 / total;
            md.push_str(&format!("| {} | {} | {}% |\n", cls, n, pct));
        }
    } else {
        md.push_str("_No classification data. Run `cpmp computer discover <path>` first._\n");
    }

    // Section 4
    md.push_str("\n## 4. Top Files by Capability Density\n\n");
    md.push_str("_High-density files are process hubs — refactoring risk per Van der Aalst._\n\n");
    if !file_rows.is_empty() {
        md.push_str("| file | capabilities_implemented |\n");
        md.push_str("| ---- | -----------------------: |\n");
        for row in &file_rows {
            let file = row.get("file").map(|s| {
                s.trim_start_matches("file://").to_string()
            }).unwrap_or_default();
            let caps = row.get("caps").cloned().unwrap_or_else(|| "0".into());
            md.push_str(&format!("| {} | {} |\n", file, caps));
        }
    } else if !sqlite_caps.is_empty() {
        // Compute from SQLite
        let mut file_cap_counts: HashMap<String, usize> = HashMap::new();
        for (_, file, _, _, _) in &sqlite_caps {
            *file_cap_counts.entry(file.clone()).or_insert(0) += 1;
        }
        let mut fc_vec: Vec<_> = file_cap_counts.into_iter().collect();
        fc_vec.sort_by(|a, b| b.1.cmp(&a.1));
        md.push_str("| file | capabilities_implemented |\n");
        md.push_str("| ---- | -----------------------: |\n");
        for (file, n) in fc_vec.iter().take(10) {
            md.push_str(&format!("| {} | {} |\n", file, n));
        }
    } else {
        md.push_str("_No file data available._\n");
    }

    // Section 5: Conformance Gaps
    md.push_str("\n## 5. Conformance Gaps (Jidoka Signals)\n\n");
    if ocel_gaps.is_empty() {
        md.push_str("_No conformance violations detected in ocel_events (conformant=0 rows)._\n");
        md.push_str("\nThis may mean:\n");
        md.push_str("- No OCEL events recorded yet (run `cpmp capability export-ocel --replay`)\n");
        md.push_str("- All invocations conform to the declared POWL model (ideal)\n");
    } else {
        md.push_str("| capability | activity | agent | conformant |\n");
        md.push_str("| ---------- | -------- | ----- | ---------: |\n");
        for (cap, activity, agent, conformant) in &ocel_gaps {
            md.push_str(&format!("| {} | {} | {} | {} |\n", cap, activity, agent, conformant));
        }
    }

    // Section 6: DfLSS Recommendations
    md.push_str("\n## 6. Recommendations (DfLSS)\n\n");

    // Define: capabilities with no known agent (human or unknown)
    let ctq_caps: Vec<_> = cap_keys.iter()
        .filter(|cap| {
            cap_info.get(*cap)
                .map(|(ag, _, _, _)| ag == "unknown" || ag == "human")
                .unwrap_or(false)
        })
        .collect();
    md.push_str("### Define (CTQ-critical capabilities needing agent assignment)\n\n");
    if ctq_caps.is_empty() {
        md.push_str("_All capabilities have agent assignments. No CTQ gaps._\n");
    } else {
        for cap in &ctq_caps {
            let (ag, _, _, _) = &cap_info[*cap];
            md.push_str(&format!("- **{}** (agent={})\n", cap, ag));
        }
    }

    // Measure: capabilities with fitness=NULL
    md.push_str("\n### Measure (capabilities with fitness=NULL — need conformance replay)\n\n");
    // We reopen the DB to avoid borrow conflicts with the existing conn_opt borrows above.
    let null_fitness_measure: Vec<String> = if db.exists() {
        match crate::db::open(&db) {
            Ok(c2) => {
                match c2.prepare(
                    "SELECT DISTINCT capability FROM ocel_events WHERE fitness IS NULL ORDER BY capability"
                ) {
                    Ok(mut stmt) => stmt.query_map([], |r| r.get(0))
                        .map(|rows| rows.filter_map(|r| r.ok()).collect::<Vec<String>>())
                        .unwrap_or_default(),
                    Err(_) => vec![],
                }
            }
            Err(_) => vec![],
        }
    } else {
        vec![]
    };
    if !db.exists() {
        md.push_str("_No SQLite catalog — run `cpmp computer discover <path>` first._\n");
    } else if null_fitness_measure.is_empty() {
        md.push_str("_No ocel_events with fitness=NULL (run export-ocel --replay to populate)._\n");
    } else {
        for cap in &null_fitness_measure {
            md.push_str(&format!("- **{}** (fitness=NULL)\n", cap));
        }
    }

    // Analyze: capabilities with confidence < 0.75
    md.push_str("\n### Analyze (capabilities with confidence < 0.75 — detection uncertain)\n\n");
    if !sqlite_caps.is_empty() {
        let low_conf: Vec<_> = sqlite_caps.iter()
            .filter(|(_, _, _, _, conf)| *conf > 0.0 && *conf < 0.75)
            .map(|(cap, file, _, _, conf)| (cap.as_str(), file.as_str(), *conf))
            .collect();
        if low_conf.is_empty() {
            md.push_str("_No capabilities with confidence < 0.75._\n");
        } else {
            // Deduplicate by capability
            let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
            for (cap, _file, conf) in &low_conf {
                if seen.insert(cap.to_string()) {
                    md.push_str(&format!("- **{}** (confidence={:.2})\n", cap, conf));
                }
            }
        }
    } else {
        md.push_str("_No confidence data available — run `cpmp computer discover` with `--groq`._\n");
    }

    md.push('\n');

    // Write output
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(&out, &md)?;
    println!("Van der Aalst report written to: {}", out.display());
    Ok(())
}
