use clap::{Parser, Subcommand};
use anyhow::{Context, Result};
use cpmp::cmds::{
    receipt::ReceiptArgs,
    graph::GraphArgs,
    capability::CapabilityArgs,
    summary::SummaryArgs,
    report::ReportArgs,
    enterprise::EnterpriseArgs,
    portfolio::PortfolioArgs,
};


#[derive(Parser)]
#[command(name = "cpmp", about = "Computer Project Mapping Protocol — local project/capability surveyor")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Scan a filesystem path and build the capability catalog
    #[command(subcommand)]
    Computer(ComputerCommands),
    /// Receipt operations (list, verify-no-deletion)
    Receipt(ReceiptArgs),
    /// RDF graph projection and validation
    Graph(GraphArgs),
    /// Capability detection and search
    Capability(CapabilityArgs),
    /// Catalog summary statistics
    Summary(SummaryArgs),
    /// Markdown report generation
    Report(ReportArgs),
    /// Enterprise-grade catalog health checks
    Enterprise(EnterpriseArgs),
    /// Portfolio-wide operations across multiple repos
    Portfolio(PortfolioArgs),
    /// Start the MCP server (JSON-RPC 2.0 on stdin/stdout by default, or HTTP with --http)
    Serve {
        /// Start an HTTP server instead of using stdio (for non-Claude-Code callers)
        #[arg(long)]
        http: bool,
        /// HTTP port when --http is set
        #[arg(long, default_value_t = 3456)]
        port: u16,
    },
    /// Natural language semantic search over the capability graph (powered by Groq)
    Search {
        /// Natural language query, e.g. "cryptographic integrity"
        query: String,
        /// Max results to return
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Show matching files, not just capability names
        #[arg(long)]
        files: bool,
    },
    /// Watch a directory for changes and auto-rescan incrementally
    Watch {
        /// Path to watch
        path: std::path::PathBuf,
        /// Output catalog directory
        #[arg(long, default_value = ".cpmp")]
        out: std::path::PathBuf,
        /// Poll interval in seconds
        #[arg(long, default_value_t = 15)]
        interval: u64,
        /// Augment with Groq on each rescan (requires GROQ_API_KEY)
        #[arg(long)]
        groq: bool,
    },
    /// Export capability catalog to CSV, JSONL, or JSON for data pipelines
    Export {
        /// What to export: capabilities | portfolio | ocel
        what: String,
        /// Output format: csv | jsonl | json
        #[arg(long, default_value = "jsonl")]
        format: String,
        /// Output file (default: stdout)
        #[arg(long, default_value = "-")]
        out: String,
        /// SQLite database path
        #[arg(long, default_value = ".cpmp/workspace.sqlite")]
        db: std::path::PathBuf,
    },
    /// Rebuild cpmp from source (release) and install to ~/.local/bin/cpmp
    SelfUpdate,
    /// Show scan quality metrics: coverage, freshness, and symbol extraction rate
    ScanQuality {
        /// TOML manifest listing repos to scan
        #[arg(long, default_value = ".cpmp/portfolio.toml")]
        manifest: std::path::PathBuf,
    },
    /// Mine a receipt chain for process conformance (Van der Aalst / pm4py)
    ChainMine {
        /// Path to the chain.json file (portfolio.chain.v1 format)
        chain: std::path::PathBuf,
        /// Output OCEL 2.0 JSON file path
        #[arg(long, default_value = "/tmp/chain-events.jsonocel")]
        out: std::path::PathBuf,
        /// Run pm4py POWL discovery + token-based replay conformance after export
        #[arg(long)]
        replay: bool,
        /// Check against the declared DFLSS+TPS model instead of discovering one
        #[arg(long)]
        check_declared: bool,
        /// Print ALL violations instead of the top 5
        #[arg(long)]
        verbose: bool,
        /// Write a Markdown remediation plan to this file
        #[arg(long)]
        remediation_plan: Option<std::path::PathBuf>,
    },
    /// Ranked action items based on gap analysis, fitness scores, and scan freshness
    Recommend {
        /// Show only high-priority recommendations
        #[arg(long)]
        high_only: bool,
    },
    /// Portfolio intelligence overview — graph stats, scan quality, top capabilities, gaps
    Dashboard,
    /// Write routing triples for all taxonomy capabilities to the graph store
    GraphRefresh {
        /// Also write fitness=0 placeholder for capabilities without conformance scores
        #[arg(long)]
        include_fitness_placeholders: bool,
    },
    /// Push cpmp findings as obligations to the speckit-ralph portfolio queue
    ObligationPush {
        /// Source of obligations to push: gaps | conformance | recommend | all
        source: String,
        /// Dry run — show what would be pushed without writing
        #[arg(long)]
        dry_run: bool,
        /// Portfolio queue directory
        #[arg(long, default_value = "/Users/sac/speckit-ralph/.portfolio/queue/pending")]
        queue_dir: std::path::PathBuf,
    },
    /// CI/pre-commit gate: run key checks, exit 0 (pass) or 1 (fail)
    Ci {
        /// Path to the repo to check (also used to find portfolio catalog)
        path: std::path::PathBuf,
        /// Minimum declared conformance % (default 70)
        #[arg(long, default_value_t = 70)]
        min_conformance: u8,
        /// Treat MEDIUM capability gaps as failures (not just warnings)
        #[arg(long)]
        strict: bool,
        /// Chain JSON path for conformance check
        #[arg(long)]
        chain: Option<std::path::PathBuf>,
    },
    /// Diagnose the open-ontologies graph store health (path, existence, triple count)
    GraphStoreStatus,
    /// Guided capability intelligence pipeline: scan → refresh → conformance → obligations
    Workflow {
        #[command(subcommand)]
        cmd: WorkflowCommands,
    },
}

#[derive(Subcommand)]
enum WorkflowCommands {
    /// Run the full pipeline for a repo (scan → graph-refresh → conformance → audit → obligations)
    Run {
        /// Path to the repository to process
        path: std::path::PathBuf,
        /// Chain JSON for conformance check (auto-detect if speckit-ralph layout found)
        #[arg(long)]
        chain: Option<std::path::PathBuf>,
        /// Skip interactive prompts — always push obligations
        #[arg(long)]
        yes: bool,
        /// Skip the obligation push step
        #[arg(long)]
        no_push: bool,
    },
    /// Run just the scan + graph refresh steps
    Scan {
        /// Path to the repository to scan
        path: std::path::PathBuf,
    },
    /// Run just the conformance steps (replay + declared chain check)
    Conformance {
        /// Path to the repository (used to locate the catalog database)
        path: std::path::PathBuf,
    },
}

#[derive(Subcommand)]
enum ComputerCommands {
    /// Scan paths and emit catalog + receipts + reports
    Discover {
        paths: Vec<std::path::PathBuf>,
        #[arg(long, default_value = ".cpmp")]
        out: std::path::PathBuf,
        /// Augment capability detection with Groq LLM (requires GROQ_API_KEY)
        #[arg(long)]
        groq: bool,
        /// Skip files whose BLAKE3 hash matches the previous scan (requires existing --out catalog)
        #[arg(long)]
        incremental: bool,
        /// Stop scanning after this many files (prevents runaway scans of huge repos)
        #[arg(long)]
        max_files: Option<usize>,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::Computer(ComputerCommands::Discover { paths, out, groq, incremental, max_files }) => {
            cpmp::scanner::scan_with_opts(&paths, &out, groq, incremental, max_files)?;
        }
        Commands::Receipt(args) => cpmp::cmds::receipt::run(args)?,
        Commands::Graph(args) => cpmp::cmds::graph::run(args)?,
        Commands::Capability(args) => cpmp::cmds::capability::run(args)?,
        Commands::Summary(args) => cpmp::cmds::summary::run(args)?,
        Commands::Report(args) => cpmp::cmds::report::run(args)?,
        Commands::Enterprise(args) => cpmp::cmds::enterprise::run(args)?,
        Commands::Portfolio(args) => cpmp::cmds::portfolio::run(args)?,
        Commands::Serve { http, port } => {
            if http {
                cpmp::cmds::serve::run_http(port)?;
            } else {
                cpmp::cmds::serve::run()?;
            }
        }
        Commands::Search { query, limit, files } => {
            cpmp::search::semantic_search(&query, limit, files)?;
        }
        Commands::Watch { path, out, interval, groq } => {
            cpmp::watch::run(&path, &out, interval, groq)?;
        }
        Commands::Export { what, format, out, db } => {
            match what.as_str() {
                "capabilities" => cpmp::export::export_capabilities(&db, &format, &out)?,
                "portfolio"    => cpmp::export::export_portfolio(&db, &format, &out)?,
                "ocel"         => cpmp::export::export_ocel(&db, &format, &out)?,
                other => anyhow::bail!(
                    "unknown export target '{}'; use: capabilities | portfolio | ocel", other
                ),
            }
        }
        Commands::SelfUpdate => self_update()?,
        Commands::ScanQuality { manifest } => scan_quality(&manifest)?,
        Commands::ChainMine { chain, out, replay, check_declared, verbose, remediation_plan } => chain_mine_cmd(&chain, &out, replay, check_declared, verbose, remediation_plan.as_deref())?,
        Commands::Recommend { high_only } => cpmp::recommend::run(high_only)?,
        Commands::Dashboard => cpmp::dashboard::run()?,
        Commands::GraphRefresh { include_fitness_placeholders } => {
            graph_refresh(include_fitness_placeholders)?;
        }
        Commands::ObligationPush { source, dry_run, queue_dir } => {
            obligation_push(&source, dry_run, &queue_dir)?;
        }
        Commands::Ci { path, min_conformance, strict, chain } => {
            cpmp::ci::run(&path, min_conformance, strict, chain.as_ref())?;
        }
        Commands::GraphStoreStatus => graph_store_status()?,
        Commands::Workflow { cmd } => match cmd {
            WorkflowCommands::Run { path, chain, yes, no_push } => {
                cpmp::workflow::run(cpmp::workflow::WorkflowRunArgs {
                    path,
                    chain,
                    yes,
                    no_push,
                })?;
            }
            WorkflowCommands::Scan { path } => {
                cpmp::workflow::run_scan(cpmp::workflow::WorkflowScanArgs { path })?;
            }
            WorkflowCommands::Conformance { path } => {
                cpmp::workflow::run_conformance(cpmp::workflow::WorkflowConformanceArgs { path })?;
            }
        },
    }
    Ok(())
}

// ── graph-refresh ─────────────────────────────────────────────────────────────

/// Write routing triples for every CAPABILITY_TAXONOMY entry into the
/// persistent open-ontologies graph store.  Does not rescan files — purely
/// enriches pre-existing capability nodes with agentHint / mcpTool / a2aVerb
/// so that `capability audit` shows A/B grades instead of D.
fn graph_refresh(include_fitness_placeholders: bool) -> anyhow::Result<()> {
    use cpmp::rdf::CAPABILITY_TAXONOMY;

    if !cpmp::mem::is_available() {
        anyhow::bail!(
            "open-ontologies is not on PATH.\n\
             Install it first, then run:  cpmp computer discover <path>  to create the graph store."
        );
    }

    let ts = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut triples_added = 0usize;
    let mut entries_written = 0usize;

    for h in CAPABILITY_TAXONOMY {
        // Build a stable slug identical to what rdf::build_and_emit uses.
        let slug = cpmp::rdf::slug(h.name);
        let cap_iri = format!("urn:cpmp:capability:{}", slug);

        // Escape any double-quote characters in literal values so the Turtle is valid.
        let name        = h.name.replace('"', "'");
        let desc        = h.description.replace('"', "'");
        let agent       = h.agent_hint.replace('"', "'");
        let mcp         = h.mcp_tool.replace('"', "'");
        let verb        = h.a2a_verb.replace('"', "'");
        let input       = h.required_input.replace('"', "'");
        let output      = h.produced_output.replace('"', "'");

        let fitness_triple = if include_fitness_placeholders {
            format!("    <urn:cpmp:fitnessScore> \"0.0\"^^<http://www.w3.org/2001/XMLSchema#decimal> ;\n")
        } else {
            String::new()
        };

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
{fitness_triple}    prov:generatedAtTime "{ts}"^^xsd:dateTime .
"#
        );

        // Write to a per-capability temp file and load it.
        let tmp_path = std::env::temp_dir().join(format!("cpmp-refresh-{}.ttl", slug));
        std::fs::write(&tmp_path, &ttl)
            .map_err(|e| anyhow::anyhow!("write temp file {}: {}", tmp_path.display(), e))?;

        match cpmp::mem::load_ttl(&tmp_path, None) {
            Ok(n) => {
                triples_added += n;
                entries_written += 1;
            }
            Err(e) => {
                eprintln!("warn: failed to load triples for '{}': {}", h.name, e);
            }
        }

        let _ = std::fs::remove_file(&tmp_path);
    }

    println!(
        "Graph refresh complete: {}/{} taxonomy entries written, {} triples loaded",
        entries_written,
        CAPABILITY_TAXONOMY.len(),
        triples_added
    );
    println!();
    println!("Run:  cpmp capability audit  (should now show A/B grades for ROUTING criterion)");
    Ok(())
}

fn self_update() -> anyhow::Result<()> {
    let manifest = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");
    let status = std::process::Command::new("cargo")
        .args(["build", "--release", "--manifest-path", manifest])
        .status()?;
    if !status.success() {
        return Err(anyhow::anyhow!("cargo build --release failed"));
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/cpmp");
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    let dst = std::path::PathBuf::from(home).join(".local/bin/cpmp");
    std::fs::copy(&src, &dst)?;
    println!("cpmp self-update: rebuilt from source → {}", dst.display());
    Ok(())
}

// ── chain-mine ────────────────────────────────────────────────────────────────

fn chain_mine_cmd(
    chain: &std::path::Path,
    out: &std::path::Path,
    replay: bool,
    check_declared: bool,
    verbose: bool,
    remediation_plan: Option<&std::path::Path>,
) -> anyhow::Result<()> {
    let summary = cpmp::chain_mine::export_chain_ocel(chain, out)?;

    println!();
    println!("=== Chain Mining Summary ===");
    println!("  Total events   : {}", summary.event_count);
    println!("  OCEL objects   : {}", summary.object_count);
    println!("  Distinct cells : {}", summary.distinct_cells);
    println!("  Activities     : {}", summary.distinct_activities);
    println!();
    println!("Top {} activities:", summary.top5_activities.len());
    for (act, count) in &summary.top5_activities {
        println!("  {:30}  {}", act, count);
    }

    if replay {
        println!();
        println!("=== pm4py Conformance Replay ===");
        let conf = cpmp::chain_mine::replay_chain_conformance(out)?;
        println!();
        if !conf.activity_fitness.is_empty() {
            println!("Per-activity fitness:");
            let mut acts: Vec<(&String, &f64)> = conf.activity_fitness.iter().collect();
            acts.sort_by(|a, b| b.1.partial_cmp(a.1).unwrap_or(std::cmp::Ordering::Equal));
            for (act, f) in &acts {
                println!("  {:30}  fitness={:.4}", act, f);
            }
        }
    }

    if check_declared || remediation_plan.is_some() {
        println!();
        let events = cpmp::chain_mine::load_chain_events(chain)?;
        let result = cpmp::chain_mine::check_declared_conformance(&events);
        print_declared_conformance(
            &result,
            chain,
            summary.event_count,
            summary.distinct_cells,
            verbose,
        );
        write_declared_conformance_triples(&result, remediation_plan.as_deref())?;
        if let Some(plan_path) = remediation_plan {
            write_remediation_plan_md(&result, chain, summary.event_count, plan_path)?;
            println!("Remediation plan written: {}", plan_path.display());
        }
    }

    Ok(())
}

fn print_declared_conformance(
    result: &cpmp::chain_mine::DeclaredConformanceResult,
    chain: &std::path::Path,
    event_count: usize,
    distinct_cells: usize,
    verbose: bool,
) {
    let sep = "─".repeat(67);
    println!("Declared DFLSS+TPS Conformance Check");
    println!(
        "Chain: {} ({} events, {} cells)",
        chain.display(),
        event_count,
        distinct_cells
    );
    println!();
    println!(
        "{:<44} {:>6}  {:>8}  {:>5}",
        "RULE", "PASSED", "VIOLATED", "RATE"
    );
    println!("{}", sep);
    for (name, passed, violated) in &result.rules {
        let total = passed + violated;
        let rate = if total == 0 {
            "N/A".to_string()
        } else {
            format!("{:.0}%", (*passed as f64 / total as f64) * 100.0)
        };
        println!(
            "{:<44} {:>6}  {:>8}  {:>5}",
            name, passed, violated, rate
        );
    }
    println!("{}", sep);
    let total_rate = if result.total_checks == 0 {
        "N/A".to_string()
    } else {
        format!(
            "{:.0}%",
            (result.passed as f64 / result.total_checks as f64) * 100.0
        )
    };
    println!(
        "{:<44} {:>6}  {:>8}  {:>5}",
        "Overall declared conformance:",
        result.passed,
        result.total_checks - result.passed,
        total_rate
    );

    if !result.violations.is_empty() {
        println!();
        let show = if verbose {
            result.violations.len()
        } else {
            result.violations.len().min(5)
        };
        if verbose {
            println!("VIOLATION DETAIL (all {}):", result.violations.len());
        } else {
            println!("VIOLATION DETAIL (top {}):", show);
        }
        for v in result.violations.iter().take(show) {
            println!(
                "  Rule {}: cell={}, tick={}, {}",
                v.rule_id, v.cell, v.tick_id, v.description
            );
        }
        if !verbose && result.violations.len() > show {
            println!(
                "  ... {} more violations hidden (use --verbose to see all)",
                result.violations.len() - show
            );
        }
    }
    println!();
    println!("Declared fitness: {:.4}", result.fitness);
}

fn write_declared_conformance_triples(
    result: &cpmp::chain_mine::DeclaredConformanceResult,
    remediation_plan: Option<&std::path::Path>,
) -> anyhow::Result<()> {
    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let fitness_str = format!("{:.4}", result.fitness);

    // Build a JSON payload compatible with `open-ontologies data extend`.
    // The SPARQL endpoint only supports SELECT/CONSTRUCT (read-only),
    // so we use data extend (structured ingest) to write triples.
    let mut triples = vec![
        serde_json::json!({
            "subject":   "urn:cpmp:portfolio:speckit-ralph",
            "predicate": "urn:cpmp:declaredFitness",
            "object":    &fitness_str
        }),
        serde_json::json!({
            "subject":   "urn:cpmp:portfolio:speckit-ralph",
            "predicate": "urn:cpmp:declaredCheckedAt",
            "object":    &now
        }),
    ];
    // When a remediation plan path is provided, include the cpmp:remediationPlan
    // triple in the same extend call so fitness, checkedAt, and plan land atomically.
    if let Some(plan_path) = remediation_plan {
        let plan_uri = format!("file://{}", plan_path.display());
        triples.push(serde_json::json!({
            "subject":   "urn:cpmp:portfolio:speckit-ralph",
            "predicate": "urn:cpmp:remediationPlan",
            "object":    plan_uri
        }));
    }
    let payload = serde_json::Value::Array(triples);

    let tmp = std::env::temp_dir().join("cpmp-declared-conformance.json");
    std::fs::write(&tmp, serde_json::to_string(&payload)?)?;

    let status = std::process::Command::new("open-ontologies")
        .args([
            "data",
            "extend",
            "--data_path",
            tmp.to_str().unwrap_or("/tmp/cpmp-declared-conformance.json"),
        ])
        .status();

    match status {
        Ok(s) if s.success() => {
            println!(
                "Graph triples written: declaredFitness={} at {}",
                fitness_str, now
            );
        }
        Ok(s) => {
            eprintln!(
                "open-ontologies data extend exited {:?}; triples not persisted",
                s.code()
            );
        }
        Err(e) => {
            eprintln!(
                "open-ontologies not available ({}); triples not persisted",
                e
            );
        }
    }
    Ok(())
}

/// Write a Markdown remediation plan summarising the top violations.
fn write_remediation_plan_md(
    result: &cpmp::chain_mine::DeclaredConformanceResult,
    chain: &std::path::Path,
    event_count: usize,
    plan_path: &std::path::Path,
) -> anyhow::Result<()> {
    let md = cpmp::chain_mine::render_remediation_plan(result, chain, event_count);
    if let Some(parent) = plan_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(plan_path, md.as_bytes())
        .with_context(|| format!("write remediation plan {}", plan_path.display()))?;
    Ok(())
}

// ── scan-quality ──────────────────────────────────────────────────────────────

fn scan_quality(manifest_path: &std::path::Path) -> anyhow::Result<()> {
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Manifest {
        #[serde(default)]
        repos: Vec<RepoEntry>,
    }
    #[derive(Deserialize)]
    struct RepoEntry {
        name: String,
        #[serde(default)]
        priority: u32,
    }

    // Load manifest
    let raw = std::fs::read_to_string(manifest_path)
        .with_context(|| format!("read manifest {}", manifest_path.display()))?;
    let manifest: Manifest = toml::from_str(&raw)
        .with_context(|| format!("parse manifest {}", manifest_path.display()))?;
    let mut repos = manifest.repos;
    repos.sort_by_key(|r| r.priority);

    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    let portfolio_dir = std::path::PathBuf::from(&home).join(".cpmp").join("portfolio");

    // Per-repo metrics
    struct RepoMetrics {
        name: String,
        files: i64,
        caps: i64,
        symbols: i64,
        last_scan: String,   // ISO-8601 or "—"
        age_hours: f64,      // hours since last scan; f64::MAX if never
    }

    let now = chrono::Utc::now();
    let mut metrics: Vec<RepoMetrics> = Vec::new();
    let mut total_files = 0i64;
    let mut total_caps = 0i64;
    let mut total_symbols = 0i64;

    for repo in &repos {
        let db_path = portfolio_dir.join(&repo.name).join("workspace.sqlite");
        if !db_path.exists() {
            metrics.push(RepoMetrics {
                name: repo.name.clone(),
                files: 0,
                caps: 0,
                symbols: 0,
                last_scan: "—".into(),
                age_hours: f64::MAX,
            });
            continue;
        }

        let conn = match cpmp::db::open(&db_path) {
            Ok(c) => c,
            Err(_) => {
                metrics.push(RepoMetrics {
                    name: repo.name.clone(),
                    files: 0,
                    caps: 0,
                    symbols: 0,
                    last_scan: "error".into(),
                    age_hours: f64::MAX,
                });
                continue;
            }
        };

        let files: i64 = conn
            .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
            .unwrap_or(0);
        let caps: i64 = conn
            .query_row("SELECT COUNT(DISTINCT capability) FROM capabilities WHERE capability <> ''", [], |r| r.get(0))
            .unwrap_or(0);
        let symbols: i64 = conn
            .query_row("SELECT COUNT(*) FROM symbols", [], |r| r.get(0))
            .unwrap_or(0);
        let last_ts: String = conn
            .query_row(
                "SELECT COALESCE(MAX(finished_at), MAX(timestamp), '') FROM scan_runs",
                [],
                |r| r.get(0),
            )
            .unwrap_or_default();

        let (last_scan, age_hours) = if last_ts.is_empty() {
            ("—".into(), f64::MAX)
        } else {
            // Parse ISO-8601 timestamp; compute age in hours
            let age = chrono::DateTime::parse_from_rfc3339(&last_ts)
                .ok()
                .map(|dt| {
                    let dur = now.signed_duration_since(dt.with_timezone(&chrono::Utc));
                    dur.num_seconds() as f64 / 3600.0
                })
                .unwrap_or(f64::MAX);
            // Display: truncate to "YYYY-MM-DD HH:MM"
            let display = if last_ts.len() >= 16 {
                last_ts[..16].replace('T', " ")
            } else {
                last_ts.clone()
            };
            (display, age)
        };

        total_files += files;
        total_caps += caps;
        total_symbols += symbols;

        metrics.push(RepoMetrics {
            name: repo.name.clone(),
            files,
            caps,
            symbols,
            last_scan,
            age_hours,
        });
    }

    // Freshness grade
    let not_scanned = metrics.iter().any(|m| m.age_hours == f64::MAX);
    let some_stale_day = metrics.iter().any(|m| m.age_hours > 24.0 && m.age_hours < f64::MAX);
    let all_fresh_hour = metrics.iter().all(|m| m.age_hours <= 1.0);
    let all_fresh_day = metrics.iter().all(|m| m.age_hours <= 24.0);

    let grade = if not_scanned {
        "D (some repos not scanned)"
    } else if some_stale_day {
        "C (some repos > 24h old)"
    } else if all_fresh_hour {
        "A (all scanned < 1h ago)"
    } else if all_fresh_day {
        "B (all scanned < 24h ago)"
    } else {
        "C (mixed freshness)"
    };

    // Graph store triple count
    let graph_triples = cpmp::mem::stats(None)
        .ok()
        .and_then(|v| v["triples"].as_u64())
        .unwrap_or(0);

    // ── render ────────────────────────────────────────────────────────────────
    println!("Portfolio Scan Quality Report");
    println!("{}", "═".repeat(78));
    println!(
        "{:<20} {:>6} {:>14} {:>8}  {:<19}  {}",
        "Repo", "Files", "Capabilities", "Symbols", "Last Scan", "Age"
    );
    println!("{}", "─".repeat(78));

    for m in &metrics {
        let age_str = if m.age_hours == f64::MAX {
            "not scanned".to_string()
        } else if m.age_hours < 1.0 {
            format!("{:.0}m", m.age_hours * 60.0)
        } else {
            format!("{:.1}h", m.age_hours)
        };
        println!(
            "{:<20} {:>6} {:>14} {:>8}  {:<19}  {}",
            m.name,
            m.files,
            m.caps,
            m.symbols,
            m.last_scan,
            age_str
        );
    }

    println!("{}", "─".repeat(78));
    println!(
        "{:<20} {:>6} {:>14} {:>8}",
        "Total", total_files, total_caps, total_symbols
    );
    println!();
    if graph_triples > 0 {
        println!("Graph triples:  {:>9}   Freshness: {}", graph_triples, grade);
    } else {
        println!("Graph triples:  unavailable   Freshness: {}", grade);
    }
    println!("{}", "═".repeat(78));

    Ok(())
}

// ── graph-store-status ────────────────────────────────────────────────────────

fn graph_store_status() -> anyhow::Result<()> {
    let data_dir = cpmp::mem::default_data_dir();
    let oxi_path = std::path::Path::new(&data_dir).join("oxigraph");

    println!("Graph store diagnostic");
    println!("  data_dir      : {}", data_dir);
    println!("  oxigraph path : {}", oxi_path.display());
    println!("  exists        : {}", oxi_path.exists());

    if oxi_path.exists() {
        let file_count = std::fs::read_dir(&oxi_path)
            .map(|d| d.count())
            .unwrap_or(0);
        println!("  oxigraph files: {}", file_count);
    }

    match cpmp::mem::stats(None) {
        Ok(s) => {
            println!("  triples       : {}", s["triples"].as_u64().unwrap_or(0));
            println!("  individuals   : {}", s["individuals"].as_u64().unwrap_or(0));
        }
        Err(e) => {
            println!("  stats error   : {}", e);
        }
    }
    Ok(())
}

// ── obligation-push ───────────────────────────────────────────────────────────

fn obligation_push(
    source: &str,
    dry_run: bool,
    queue_dir: &std::path::Path,
) -> anyhow::Result<()> {
    let sources: Vec<&str> = match source {
        "all" => vec!["gaps", "conformance", "recommend"],
        s => vec![s],
    };

    let mut all_obligations: Vec<cpmp::obligation::Obligation> = Vec::new();

    for src in &sources {
        let mut batch = match *src {
            "gaps"        => cpmp::obligation::obligations_from_gaps(),
            "conformance" => cpmp::obligation::obligations_from_conformance(),
            "recommend"   => cpmp::obligation::obligations_from_recommend(),
            other => {
                anyhow::bail!(
                    "unknown source '{}'; use: gaps | conformance | recommend | all",
                    other
                );
            }
        };
        all_obligations.append(&mut batch);
    }

    if all_obligations.is_empty() {
        println!("obligation-push: no obligations generated (0 findings).");
        return Ok(());
    }

    let sep = "─".repeat(72);
    println!();
    println!(
        "cpmp obligation-push  source={}  queue={}",
        source,
        queue_dir.display()
    );
    println!("{}", sep);
    println!(
        "{:<52} {:>4}  {}",
        "ID", "PRI", "SOURCE"
    );
    println!("{}", sep);

    let mut written = 0usize;
    let mut skipped = 0usize;

    for obl in &all_obligations {
        let filename = format!("{}.json", obl.id);
        let dest = queue_dir.join(&filename);
        let exists = dest.exists();

        println!("{:<52} {:>4}  {}", obl.id, obl.priority, obl.source);
        println!("    verb={} target={}", obl.verb, obl.target);
        println!("    reason: {}", obl.reason);
        println!("    cmd: {}", obl.suggested_command);
        if exists {
            println!("    [SKIP — already in queue]");
        } else if dry_run {
            println!("    [DRY-RUN — would write {}]", dest.display());
        } else {
            match cpmp::obligation::push_obligation(obl, queue_dir) {
                Ok(p) => {
                    println!("    [WRITTEN → {}]", p.display());
                    written += 1;
                }
                Err(e) => {
                    eprintln!("    [ERROR: {}]", e);
                }
            }
        }
        if exists {
            skipped += 1;
        }
        println!();
    }

    println!("{}", sep);
    if dry_run {
        println!(
            "DRY-RUN: {} obligations would be pushed ({} already existed).",
            all_obligations.len() - skipped,
            skipped
        );
    } else {
        println!(
            "Pushed {} new obligations, skipped {} duplicates.",
            written,
            skipped
        );
    }

    Ok(())
}
