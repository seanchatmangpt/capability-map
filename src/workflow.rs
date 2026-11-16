//! `cpmp workflow` — guided capability intelligence pipeline.
//!
//! Automates the common sequence:
//!   scan → graph-refresh → conformance replay → declared chain conformance
//!   → capability audit → obligation push
//!
//! Each step is called in-process (no subprocesses) and prints progress as it
//! goes.  Failed steps ask whether to continue; the pipeline is not aborted
//! unless the user says no.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;

// ── Public entry point ────────────────────────────────────────────────────────

/// Arguments passed in from `main.rs`.
pub struct WorkflowRunArgs {
    pub path: PathBuf,
    pub chain: Option<PathBuf>,
    pub yes: bool,
    pub no_push: bool,
}

pub struct WorkflowScanArgs {
    pub path: PathBuf,
}

pub struct WorkflowConformanceArgs {
    pub path: PathBuf,
}

// ── Helpers ───────────────────────────────────────────────────────────────────

/// Print a step header.
fn step(n: usize, total: usize, label: &str) {
    println!();
    println!("Step {}/{}: {}...", n, total, label);
}

/// Print a success line.
fn ok(msg: &str) {
    println!("  \u{2713} {}", msg); // ✓
}

/// Print an error line.
fn err(msg: &str) {
    println!("  \u{2717} {}", msg); // ✗
}

/// Ask the user "Continue? [Y/n]: " and return true unless they type "n" / "N".
/// When `yes` is true (non-interactive mode), always returns true.
fn ask_continue(yes: bool) -> bool {
    if yes {
        return true;
    }
    print!("  Continue? [Y/n]: ");
    let _ = io::stdout().flush();
    let mut buf = String::new();
    let _ = io::stdin().read_line(&mut buf);
    let ans = buf.trim().to_ascii_lowercase();
    ans.is_empty() || ans == "y" || ans == "yes"
}

/// Ask the user "Push? [y/N]: " and return true only when they type "y" / "yes".
/// When `yes` is true (non-interactive mode), always returns true.
fn ask_push(yes: bool) -> bool {
    if yes {
        println!("  --yes flag set; pushing automatically.");
        return true;
    }
    print!("  Push? [y/N]: ");
    let _ = io::stdout().flush();
    let mut buf = String::new();
    let _ = io::stdin().read_line(&mut buf);
    let ans = buf.trim().to_ascii_lowercase();
    ans == "y" || ans == "yes"
}

/// Detect the output directory for a repo path (mirrors `cpmp computer discover`).
fn out_dir_for(path: &Path) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "repo".to_string());
    PathBuf::from(home).join(".cpmp").join("portfolio").join(name)
}

/// Detect whether `path` is the speckit-ralph repo and return the canonical
/// chain.json path if so.
fn detect_chain(path: &Path, override_chain: Option<&PathBuf>) -> Option<PathBuf> {
    if let Some(c) = override_chain {
        if c.exists() {
            return Some(c.clone());
        }
    }
    // Auto-detect: if path contains "speckit-ralph" use the canonical location.
    let path_str = path.to_string_lossy();
    if path_str.contains("speckit-ralph") {
        let candidate = PathBuf::from("/Users/sac/speckit-ralph/.portfolio/chain.json");
        if candidate.exists() {
            return Some(candidate);
        }
    }
    // Also check for .portfolio/chain.json inside the repo itself.
    let local = path.join(".portfolio").join("chain.json");
    if local.exists() {
        return Some(local);
    }
    None
}

// ── Full pipeline ─────────────────────────────────────────────────────────────

pub fn run(args: WorkflowRunArgs) -> Result<()> {
    let total_steps: usize = if args.no_push { 5 } else { 6 };
    let sep = "\u{2501}".repeat(51); // ━━━…

    println!();
    println!("cpmp Workflow: capability intelligence pipeline");
    println!("{}", sep);

    let pipeline_start = Instant::now();

    // ── Step 1: Incremental scan ──────────────────────────────────────────────
    let step1_start = Instant::now();
    step(1, total_steps, "Incremental scan");

    let out_dir = out_dir_for(&args.path);
    println!(
        "  cpmp computer discover {} --out {} --incremental",
        args.path.display(),
        out_dir.display()
    );

    match crate::scanner::scan_with_opts(&[args.path.clone()], &out_dir, false, true, None) {
        Ok(receipt) => {
            ok(&format!(
                "{} files scanned",
                receipt.file_count,
            ));
        }
        Err(e) => {
            err(&format!("Scan failed: {}", e));
            if !ask_continue(args.yes) {
                return Ok(());
            }
        }
    }
    let step1_ms = step1_start.elapsed().as_millis();

    // ── Step 2: Graph refresh ─────────────────────────────────────────────────
    let step2_start = Instant::now();
    step(2, total_steps, "Graph refresh (routing triples)");
    println!("  cpmp graph-refresh");

    match run_graph_refresh() {
        Ok((entries, triples)) => {
            ok(&format!("{} taxonomy entries → {} triples", entries, triples));
        }
        Err(e) => {
            err(&format!("Graph refresh failed: {}", e));
            if !ask_continue(args.yes) {
                return Ok(());
            }
        }
    }
    let step2_ms = step2_start.elapsed().as_millis();

    // ── Step 3: Conformance replay ────────────────────────────────────────────
    let step3_start = Instant::now();
    step(3, total_steps, "Conformance replay");

    let db_path = out_dir.join("workspace.sqlite");
    let ocel_path = out_dir.join("capability-events.jsonocel");
    println!(
        "  cpmp capability export-ocel --db {} --replay",
        db_path.display()
    );

    let mut replay_fitness = None;
    let mut replay_precision = None;

    if db_path.exists() {
        match crate::conformance::export_ocel(&db_path, &ocel_path) {
            Ok(()) => {
                // Attempt replay only if pm4py is available.
                match crate::conformance::replay_fitness(&ocel_path, &db_path) {
                    Ok(result) => {
                        replay_fitness = Some(result.fitness);
                        replay_precision = Some(result.precision);
                        ok(&format!(
                            "fitness={:.4} precision={:.4}",
                            result.fitness, result.precision
                        ));
                    }
                    Err(e) => {
                        err(&format!("Replay failed (pm4py unavailable?): {}", e));
                        if !ask_continue(args.yes) {
                            return Ok(());
                        }
                    }
                }
            }
            Err(e) => {
                err(&format!("OCEL export failed: {}", e));
                if !ask_continue(args.yes) {
                    return Ok(());
                }
            }
        }
    } else {
        err(&format!(
            "No database at {} — run scan first",
            db_path.display()
        ));
        if !ask_continue(args.yes) {
            return Ok(());
        }
    }
    let step3_ms = step3_start.elapsed().as_millis();

    // ── Step 4: Declared chain conformance ───────────────────────────────────
    let step4_start = Instant::now();
    step(4, total_steps, "Declared chain conformance");

    let chain_path = detect_chain(&args.path, args.chain.as_ref());
    let mut declared_fitness = None;
    let mut declared_violations = 0usize;

    if let Some(ref cp) = chain_path {
        println!(
            "  cpmp chain-mine {} --check-declared",
            cp.display()
        );
        match crate::chain_mine::load_chain_events(cp) {
            Ok(events) => {
                let result = crate::chain_mine::check_declared_conformance(&events);
                let fitness_pct = (result.fitness * 100.0).round() as u64;
                declared_violations = result.total_checks - result.passed;
                declared_fitness = Some(result.fitness);
                ok(&format!(
                    "declared fitness={}% ({} violations)",
                    fitness_pct, declared_violations
                ));
            }
            Err(e) => {
                err(&format!("Chain conformance failed: {}", e));
                if !ask_continue(args.yes) {
                    return Ok(());
                }
            }
        }
    } else {
        println!("  (no chain.json found — skipping)");
        ok("chain conformance skipped (no chain.json detected)");
    }
    let step4_ms = step4_start.elapsed().as_millis();

    // ── Step 5: Capability audit ──────────────────────────────────────────────
    let step5_start = Instant::now();
    step(5, total_steps, "Capability audit");

    let (a_count, b_count, c_count, d_count) = run_audit_summary();
    let total_caps = a_count + b_count + c_count + d_count;
    ok(&format!(
        "{}A / {}B / {}C / {}D ({} capabilities)",
        a_count, b_count, c_count, d_count, total_caps
    ));
    let step5_ms = step5_start.elapsed().as_millis();

    // ── Step 6: Push obligations ──────────────────────────────────────────────
    let step6_ms;
    if !args.no_push {
        let step6_start = Instant::now();
        step(6, total_steps, "Push obligations (conformance findings)");

        let queue_dir = PathBuf::from("/Users/sac/speckit-ralph/.portfolio/queue/pending");
        println!("  cpmp obligation-push conformance --dry-run");

        let obligations = crate::obligation::obligations_from_conformance();
        let total = obligations.len();
        let already: usize = obligations
            .iter()
            .filter(|o| queue_dir.join(format!("{}.json", o.id)).exists())
            .count();
        let new_count = total.saturating_sub(already);

        println!(
            "  \u{2192} {} obligations would be pushed ({} already exist, {} new)",
            new_count, already, new_count
        );

        if new_count == 0 {
            ok("0 new obligations — queue is up to date");
        } else if ask_push(args.yes) {
            let mut written = 0usize;
            for obl in &obligations {
                match crate::obligation::push_obligation(obl, &queue_dir) {
                    Ok(_) => written += 1,
                    Err(e) => eprintln!("  warn: {}", e),
                }
            }
            // written includes pre-existing (push_obligation is idempotent)
            let actually_new = written.saturating_sub(already);
            ok(&format!(
                "{} new obligations added to speckit-ralph queue",
                actually_new
            ));
        } else {
            println!("  Skipped obligation push.");
        }
        step6_ms = step6_start.elapsed().as_millis();
    } else {
        step6_ms = 0;
    }

    // ── Summary ───────────────────────────────────────────────────────────────
    let total_ms = pipeline_start.elapsed().as_millis();
    let total_s = total_ms / 1000;

    println!();
    println!("{}", sep);

    // Brief metrics recap
    if let (Some(f), Some(p)) = (replay_fitness, replay_precision) {
        println!(
            "Conformance replay:    fitness={:.4} precision={:.4}",
            f, p
        );
    }
    if let Some(df) = declared_fitness {
        println!(
            "Declared conformance:  fitness={:.0}% ({} violations)",
            df * 100.0,
            declared_violations
        );
    }
    println!(
        "Capability audit:      {}A / {}B / {}C / {}D",
        a_count, b_count, c_count, d_count
    );
    println!();

    // Step timing
    println!(
        "Step timings (ms): scan={} refresh={} replay={} chain={} audit={}{}",
        step1_ms,
        step2_ms,
        step3_ms,
        step4_ms,
        step5_ms,
        if args.no_push {
            String::new()
        } else {
            format!(" push={}", step6_ms)
        }
    );
    println!("Workflow complete in {}s.", total_s);
    println!();
    println!("Run: cpmp dashboard  |  cpmp portfolio health");

    Ok(())
}

// ── Scan + graph refresh only ─────────────────────────────────────────────────

pub fn run_scan(args: WorkflowScanArgs) -> Result<()> {
    let total_steps = 2usize;
    let sep = "\u{2501}".repeat(51);

    println!();
    println!("cpmp Workflow (scan): scan + graph refresh");
    println!("{}", sep);

    let pipeline_start = Instant::now();

    step(1, total_steps, "Incremental scan");
    let out_dir = out_dir_for(&args.path);
    println!(
        "  cpmp computer discover {} --out {} --incremental",
        args.path.display(),
        out_dir.display()
    );

    match crate::scanner::scan_with_opts(&[args.path.clone()], &out_dir, false, true, None) {
        Ok(receipt) => {
            ok(&format!(
                "{} files scanned",
                receipt.file_count,
            ));
        }
        Err(e) => {
            err(&format!("Scan failed: {}", e));
            return Err(e);
        }
    }

    step(2, total_steps, "Graph refresh (routing triples)");
    println!("  cpmp graph-refresh");
    match run_graph_refresh() {
        Ok((entries, triples)) => {
            ok(&format!("{} taxonomy entries → {} triples", entries, triples));
        }
        Err(e) => {
            err(&format!("Graph refresh failed: {}", e));
            return Err(e);
        }
    }

    let total_s = pipeline_start.elapsed().as_millis() / 1000;
    println!();
    println!("{}", sep);
    println!("Workflow (scan) complete in {}s.", total_s);

    Ok(())
}

// ── Conformance only ──────────────────────────────────────────────────────────

pub fn run_conformance(args: WorkflowConformanceArgs) -> Result<()> {
    let total_steps = 2usize;
    let sep = "\u{2501}".repeat(51);

    println!();
    println!("cpmp Workflow (conformance): conformance checks");
    println!("{}", sep);

    let pipeline_start = Instant::now();

    // Conformance replay
    step(1, total_steps, "Conformance replay");
    let out_dir = out_dir_for(&args.path);
    let db_path = out_dir.join("workspace.sqlite");
    let ocel_path = out_dir.join("capability-events.jsonocel");

    if db_path.exists() {
        match crate::conformance::export_ocel(&db_path, &ocel_path) {
            Ok(()) => match crate::conformance::replay_fitness(&ocel_path, &db_path) {
                Ok(result) => {
                    ok(&format!(
                        "fitness={:.4} precision={:.4}",
                        result.fitness, result.precision
                    ));
                }
                Err(e) => {
                    err(&format!("Replay failed: {}", e));
                }
            },
            Err(e) => {
                err(&format!("OCEL export failed: {}", e));
            }
        }
    } else {
        err(&format!("No database at {}", db_path.display()));
    }

    // Declared chain conformance
    step(2, total_steps, "Declared chain conformance");
    let chain_path = detect_chain(&args.path, None);

    if let Some(ref cp) = chain_path {
        println!(
            "  cpmp chain-mine {} --check-declared",
            cp.display()
        );
        match crate::chain_mine::load_chain_events(cp) {
            Ok(events) => {
                let result = crate::chain_mine::check_declared_conformance(&events);
                let fitness_pct = (result.fitness * 100.0).round() as u64;
                let violations = result.total_checks - result.passed;
                ok(&format!(
                    "declared fitness={}% ({} violations)",
                    fitness_pct, violations
                ));
            }
            Err(e) => {
                err(&format!("Chain conformance failed: {}", e));
            }
        }
    } else {
        ok("chain conformance skipped (no chain.json detected)");
    }

    let total_s = pipeline_start.elapsed().as_millis() / 1000;
    println!();
    println!("{}", sep);
    println!("Workflow (conformance) complete in {}s.", total_s);

    Ok(())
}

// ── Internal helpers ──────────────────────────────────────────────────────────

/// Run graph-refresh inline (mirrors `graph_refresh()` in main.rs).
/// Returns (entries_written, triples_added).
fn run_graph_refresh() -> Result<(usize, usize)> {
    use crate::rdf::CAPABILITY_TAXONOMY;

    if !crate::mem::is_available() {
        // Graph store not available — skip silently; this is non-fatal.
        return Ok((0, 0));
    }

    let ts = chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let mut triples_added = 0usize;
    let mut entries_written = 0usize;

    for h in CAPABILITY_TAXONOMY {
        let slug = crate::rdf::slug(h.name);
        let cap_iri = format!("urn:cpmp:capability:{}", slug);

        let name = h.name.replace('"', "'");
        let desc = h.description.replace('"', "'");
        let agent = h.agent_hint.replace('"', "'");
        let mcp = h.mcp_tool.replace('"', "'");
        let verb = h.a2a_verb.replace('"', "'");
        let input = h.required_input.replace('"', "'");
        let output = h.produced_output.replace('"', "'");

        let ttl = format!(
            r#"@prefix skos:    <http://www.w3.org/2004/02/skos/core#> .
@prefix cpmp:    <urn:cpmp:> .
@prefix dcterms: <http://purl.org/dc/terms/> .
@prefix prov:    <http://www.w3.org/ns/prov#> .
@prefix xsd:     <http://www.w3.org/2001/XMLSchema#> .

<{cap_iri}> a <urn:cpmp:Capability> ;
    a <http://www.w3.org/2004/02/skos/core#Concept> ;
    skos:prefLabel "{name}" ;
    skos:notation "LIVE" ;
    <urn:cpmp:agentHint> "{agent}" ;
    <urn:cpmp:mcpTool> "{mcp}" ;
    <urn:cpmp:a2aVerb> "{verb}" ;
    <urn:cpmp:requiredInput> "{input}" ;
    <urn:cpmp:producedOutput> "{output}" ;
    dcterms:description "{desc}" ;
    prov:generatedAtTime "{ts}"^^xsd:dateTime .
"#
        );

        let tmp_path =
            std::env::temp_dir().join(format!("cpmp-workflow-refresh-{}.ttl", slug));
        std::fs::write(&tmp_path, &ttl)
            .map_err(|e| anyhow::anyhow!("write temp file {}: {}", tmp_path.display(), e))?;

        match crate::mem::load_ttl(&tmp_path, None) {
            Ok(n) => {
                triples_added += n;
                entries_written += 1;
            }
            Err(e) => {
                eprintln!("  warn: failed to load triples for '{}': {}", h.name, e);
            }
        }

        let _ = std::fs::remove_file(&tmp_path);
    }

    Ok((entries_written, triples_added))
}

/// Compute capability audit grade counts (A/B/C/D) without printing the full
/// table.  Mirrors the logic in `cmds/capability.rs::audit()`.
fn run_audit_summary() -> (u32, u32, u32, u32) {
    use crate::rdf::CAPABILITY_TAXONOMY;

    let graph_available = crate::mem::is_available();
    let mut grade_counts = [0u32; 4]; // A, B, C, D

    for hint in CAPABILITY_TAXONOMY {
        let agent_ok = !hint.agent_hint.is_empty() && hint.agent_hint != "—";

        let routing_ok = if graph_available {
            let q = format!(
                "ASK {{ <urn:cpmp:capability:{slug}> <urn:cpmp:agentHint> ?a ; <urn:cpmp:mcpTool> ?t }}",
                slug = crate::rdf::slug(hint.name)
            );
            sparql_ask_quiet(&q)
        } else {
            false
        };

        let evidence_ok = if graph_available {
            let q = format!(
                "SELECT (COUNT(DISTINCT ?f) AS ?n) WHERE {{ ?f <urn:cpmp:implementsCapability> <urn:cpmp:capability:{slug}> . }}",
                slug = crate::rdf::slug(hint.name)
            );
            sparql_count_quiet(&q) >= 2
        } else {
            false
        };

        let symbols_ok = if graph_available {
            let q = format!(
                "ASK {{ ?sym <urn:cpmp:relatesTo> <urn:cpmp:capability:{slug}> }}",
                slug = crate::rdf::slug(hint.name)
            );
            sparql_ask_quiet(&q)
        } else {
            false
        };

        let fitness_ok: Option<bool> = if graph_available {
            let q = format!(
                "ASK {{ <urn:cpmp:capability:{slug}> <urn:cpmp:fitnessScore> ?s }}",
                slug = crate::rdf::slug(hint.name)
            );
            Some(sparql_ask_quiet(&q))
        } else {
            None
        };

        let mut passing: u8 = 0;
        let mut total_criteria: u8 = 0;

        total_criteria += 1;
        if agent_ok {
            passing += 1;
        }
        total_criteria += 1;
        if routing_ok {
            passing += 1;
        }
        total_criteria += 1;
        if evidence_ok {
            passing += 1;
        }
        total_criteria += 1;
        if symbols_ok {
            passing += 1;
        }
        match fitness_ok {
            Some(true) => {
                total_criteria += 1;
                passing += 1;
            }
            Some(false) => {
                total_criteria += 1;
            }
            None => {}
        }

        let g = audit_grade_local(passing, total_criteria);
        grade_counts[match g {
            'A' => 0,
            'B' => 1,
            'C' => 2,
            _ => 3,
        }] += 1;
    }

    (
        grade_counts[0],
        grade_counts[1],
        grade_counts[2],
        grade_counts[3],
    )
}

fn audit_grade_local(pass: u8, total: u8) -> char {
    if total == 0 {
        return 'D';
    }
    match total - pass {
        0 => 'A',
        1 => 'B',
        2 => 'C',
        _ => 'D',
    }
}

/// Run a SPARQL ASK query and return the boolean result (false on error).
///
/// Mirrors the private `sparql_ask()` in `cmds/capability.rs`.
fn sparql_ask_quiet(query: &str) -> bool {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let dir = format!("{}/.open-ontologies", home);
    let out = std::process::Command::new("open-ontologies")
        .args(["ontology", "sparql", "--sparql_query", query, "--data_dir", &dir])
        .output();
    let bytes = match out {
        Ok(o) if o.status.success() => o.stdout,
        _ => return false,
    };
    let v: serde_json::Value =
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    if let Some(b) = v.get("result").and_then(|x| x.as_bool()) {
        return b;
    }
    if let Some(b) = v.get("boolean").and_then(|x| x.as_bool()) {
        return b;
    }
    if let Some(arr) = v.get("results").and_then(|x| x.as_array()) {
        return !arr.is_empty();
    }
    false
}

/// Run a SPARQL SELECT COUNT query and return the integer result (0 on error).
///
/// Mirrors the private `sparql_count()` in `cmds/capability.rs`.
fn sparql_count_quiet(query: &str) -> u64 {
    let rows = crate::mem::sparql(query, None).unwrap_or_default();
    rows.first()
        .and_then(|row| row.values().next())
        .and_then(|v| {
            let s = v.split("^^").next().unwrap_or(v).trim_matches('"');
            s.parse::<u64>().ok()
        })
        .unwrap_or(0)
}
