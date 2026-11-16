//! Portfolio-wide operations: scan all repos listed in a TOML manifest.
//!
//! Manifest format (`~/.cpmp/portfolio.toml` or `.cpmp/portfolio.toml`):
//! ```toml
//! [[repos]]
//! path = "/Users/sac/speckit-ralph"
//! name = "speckit-ralph"
//! priority = 1
//! ```

use clap::{Args, Subcommand};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

// ── clap surface ─────────────────────────────────────────────────────────────

#[derive(Args)]
pub struct PortfolioArgs {
    #[command(subcommand)]
    pub command: PortfolioCommands,
}

#[derive(Subcommand)]
pub enum PortfolioCommands {
    /// Scan all repos listed in the manifest file
    Scan {
        /// TOML manifest listing repos to scan
        #[arg(long, default_value = ".cpmp/portfolio.toml")]
        manifest: PathBuf,
        /// Augment with Groq semantic inference (requires GROQ_API_KEY)
        #[arg(long)]
        groq: bool,
        /// Skip files whose BLAKE3 hash matches the catalog (faster re-scans)
        #[arg(long)]
        incremental: bool,
        /// Stop scanning after this many files per repo (overrides per-repo max_files in manifest)
        #[arg(long)]
        max_files: Option<usize>,
    },
    /// Show portfolio scan status (last-scan timestamps per repo)
    Status {
        /// TOML manifest listing repos to scan
        #[arg(long, default_value = ".cpmp/portfolio.toml")]
        manifest: PathBuf,
    },
    /// Show most recently detected capabilities across the portfolio (newest scan first)
    Recent {
        /// Maximum number of capabilities to show
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Cross-repo capability overlap — capabilities shared between two repos
    Overlap {
        /// First repo (e.g. "speckit-ralph")
        repo_a: String,
        /// Second repo (e.g. "open-ontologies")
        repo_b: String,
    },
    /// Capability diff — what each repo has that the other lacks
    Diff {
        /// First repo
        repo_a: String,
        /// Second repo
        repo_b: String,
    },
    /// Top process hubs — files implementing the most capabilities (Van der Aalst refactoring risk)
    Hubs {
        /// Number of top files to show
        #[arg(long, default_value_t = 20)]
        top: usize,
        /// Filter to a specific repo (e.g. "speckit-ralph"). Empty = all repos.
        #[arg(long)]
        repo: Option<String>,
    },
    /// Capability coverage matrix — which repos implement which capabilities
    Matrix {
        /// Show only capabilities present in at least this many repos
        #[arg(long, default_value_t = 1)]
        min_repos: usize,
        /// Output format: table | csv | json
        #[arg(long, default_value = "table")]
        format: String,
        /// TOML manifest listing repos (used for column order and SQLite fallback)
        #[arg(long, default_value = ".cpmp/portfolio.toml")]
        manifest: PathBuf,
    },
    /// Capability co-occurrence: which capabilities always appear in the same files
    CoOccurrence {
        /// Minimum co-occurrence count to show
        #[arg(long, default_value_t = 10)]
        min_count: usize,
        /// Filter to a specific repo (e.g. "speckit-ralph"). Empty = all repos.
        #[arg(long)]
        repo: Option<String>,
    },
    /// Scan cells from the speckit-ralph portfolio registry (tier 1+2 active cells only)
    ScanRegistry {
        /// Path to the portfolio registry YAML
        #[arg(long, default_value = "/Users/sac/speckit-ralph/.portfolio/registry.yaml")]
        registry: std::path::PathBuf,
        /// Only scan cells at this tier or lower (1=T1 only, 2=T1+T2, 3=all active)
        #[arg(long, default_value_t = 2)]
        max_tier: u8,
        /// Skip unchanged files
        #[arg(long)]
        incremental: bool,
        /// Groq semantic augmentation
        #[arg(long)]
        groq: bool,
    },
    /// Capture a dated portfolio state snapshot for trend comparison
    Snapshot {
        /// Output directory for snapshots (default: ~/.cpmp/snapshots/)
        #[arg(long)]
        out: Option<std::path::PathBuf>,
        /// Compare with the most recent previous snapshot
        #[arg(long)]
        diff: bool,
    },
    /// List all saved portfolio snapshots
    Snapshots,
    /// Rolling health score across multiple dimensions with snapshot trend
    Health {
        /// Show last N snapshots in history
        #[arg(long, default_value_t = 5)]
        history: usize,
    },
}

// ── registry schema ───────────────────────────────────────────────────────────

/// A cell entry parsed from `.portfolio/registry.yaml`.
struct RegistryCell {
    pub id: String,
    pub tier: u8,
    pub path: Option<String>,
}

/// Parse the speckit-ralph portfolio registry YAML into a vec of `RegistryCell`.
///
/// Uses `python3` to convert YAML → JSON (avoids adding a `serde_yaml` dep).
/// The registry has two top-level keys: `cells` (active) and `cells_frozen` (tier-3).
fn parse_registry_yaml(path: &Path) -> Result<Vec<RegistryCell>> {
    let yaml_str = std::fs::read_to_string(path)
        .with_context(|| format!("read registry {}", path.display()))?;

    // Shell out to python3 to convert YAML → JSON.
    let mut child = std::process::Command::new("python3")
        .args(["-c", "import yaml,json,sys; d=yaml.safe_load(sys.stdin); print(json.dumps(d))"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("spawn python3 for YAML→JSON conversion (is python3 + PyYAML installed?)")?;

    // Write YAML to stdin.
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        stdin.write_all(yaml_str.as_bytes())
            .context("write registry YAML to python3 stdin")?;
    }

    let output = child.wait_with_output().context("wait for python3")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("python3 YAML conversion failed: {}", stderr.trim());
    }

    let json: serde_json::Value = serde_json::from_slice(&output.stdout)
        .context("parse JSON output from python3")?;

    let mut cells: Vec<RegistryCell> = Vec::new();

    // Helper closure: extract cells from a JSON array.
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
    extract(&json["cells_frozen"]);

    Ok(cells)
}

// ── manifest schema ───────────────────────────────────────────────────────────

#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    repos: Vec<RepoEntry>,
}

#[derive(Deserialize)]
struct RepoEntry {
    path: String,
    name: String,
    #[serde(default)]
    priority: u32,
    #[serde(default)]
    max_files: Option<usize>,
}

// ── dispatch ──────────────────────────────────────────────────────────────────

pub fn run(args: PortfolioArgs) -> Result<()> {
    match args.command {
        PortfolioCommands::Scan { manifest, groq, incremental, max_files } => scan(manifest, groq, incremental, max_files),
        PortfolioCommands::Status { manifest } => status(manifest),
        PortfolioCommands::Recent { limit } => recent(limit),
        PortfolioCommands::Overlap { repo_a, repo_b } => overlap(&repo_a, &repo_b),
        PortfolioCommands::Diff { repo_a, repo_b } => diff(&repo_a, &repo_b),
        PortfolioCommands::Hubs { top, repo } => hubs(top, repo.as_deref()),
        PortfolioCommands::Matrix { min_repos, format, manifest } => matrix(min_repos, &format, manifest),
        PortfolioCommands::CoOccurrence { min_count, repo } => co_occurrence(min_count, repo.as_deref()),
        PortfolioCommands::ScanRegistry { registry, max_tier, incremental, groq } => {
            scan_registry(registry, max_tier, incremental, groq)
        }
        PortfolioCommands::Snapshot { out, diff } => snapshot(out, diff),
        PortfolioCommands::Snapshots => list_snapshots(),
        PortfolioCommands::Health { history } => health(history),
    }
}

// ── scan ──────────────────────────────────────────────────────────────────────

fn scan(manifest_path: PathBuf, use_groq: bool, incremental: bool, cli_max_files: Option<usize>) -> Result<()> {
    let mut repos = load_manifest(&manifest_path)?;
    repos.sort_by_key(|r| r.priority);

    let total = repos.len();
    println!("Portfolio scan: {} repos from {}", total, manifest_path.display());
    println!("{}", "─".repeat(60));

    // Summary accumulators
    let mut summary: Vec<(String, usize, usize, usize)> = Vec::new(); // (name, files, caps, triples)

    for (idx, repo) in repos.iter().enumerate() {
        let repo_path = Path::new(&repo.path);
        if !repo_path.exists() {
            eprintln!("[{}/{}] {} — path not found, skipping", idx + 1, total, repo.name);
            continue;
        }

        // Output dir: ~/.cpmp/portfolio/<name>/
        let out_dir = home_portfolio_dir()?.join(&repo.name);
        std::fs::create_dir_all(&out_dir)
            .with_context(|| format!("create output dir {}", out_dir.display()))?;

        // --max-files: CLI flag takes precedence over per-repo manifest setting
        let effective_max_files = cli_max_files.or(repo.max_files);

        print!("[{}/{}] {} ... ", idx + 1, total, repo.name);

        let rec = crate::scanner::scan_with_opts(
            &[repo_path.to_path_buf()],
            &out_dir,
            use_groq,
            incremental,
            effective_max_files,
        )
        .with_context(|| format!("scanning {}", repo.name))?;

        let files = rec.file_count;
        // Count capabilities from the SQLite catalog produced by the scan
        let caps = count_capabilities(&out_dir.join("workspace.sqlite")).unwrap_or(0);
        // Triples from mem stats is best-effort (open-ontologies may not be present)
        let triples = rec.file_count; // placeholder — actual triple count is logged to stderr by scanner

        println!("+{} files, {} capabilities", files, caps);
        summary.push((repo.name.clone(), files as usize, caps, triples as usize));
    }

    // Print summary table
    println!();
    println!("{}", "─".repeat(60));
    println!("{:<24} {:>8} {:>12}", "REPO", "FILES", "CAPABILITIES");
    println!("{}", "─".repeat(60));
    let mut total_files = 0usize;
    let mut total_caps = 0usize;
    for (name, files, caps, _) in &summary {
        println!("{:<24} {:>8} {:>12}", name, files, caps);
        total_files += files;
        total_caps += caps;
    }
    println!("{}", "─".repeat(60));
    println!("{:<24} {:>8} {:>12}", "TOTAL", total_files, total_caps);

    Ok(())
}

// ── scan-registry ─────────────────────────────────────────────────────────────

fn scan_registry(registry_path: PathBuf, max_tier: u8, incremental: bool, use_groq: bool) -> Result<()> {
    let all_cells = parse_registry_yaml(&registry_path)
        .with_context(|| format!("parse registry {}", registry_path.display()))?;

    // Filter to active cells (tier ≤ max_tier) that have a path.
    let cells: Vec<&RegistryCell> = all_cells
        .iter()
        .filter(|c| c.tier <= max_tier && c.path.is_some())
        .collect();

    if cells.is_empty() {
        anyhow::bail!(
            "No cells found in registry {} at max_tier={} with a path set.",
            registry_path.display(),
            max_tier
        );
    }

    let total = cells.len();
    println!(
        "Registry scan: {} cells (tier ≤ {}) from {}",
        total,
        max_tier,
        registry_path.display()
    );
    println!("{}", "─".repeat(60));

    let mut summary: Vec<(String, usize, usize)> = Vec::new(); // (id, files, caps)

    for (idx, cell) in cells.iter().enumerate() {
        let cell_path_str = cell.path.as_deref().unwrap(); // safe: filtered above
        let cell_path = Path::new(cell_path_str);

        if !cell_path.exists() {
            eprintln!(
                "[{}/{}] {} (T{}) — path not found: {}, skipping",
                idx + 1,
                total,
                cell.id,
                cell.tier,
                cell_path_str
            );
            continue;
        }

        let out_dir = home_portfolio_dir()?.join(&cell.id);
        std::fs::create_dir_all(&out_dir)
            .with_context(|| format!("create output dir {}", out_dir.display()))?;

        print!("[{}/{}] {} (T{}) {} ... ", idx + 1, total, cell.id, cell.tier, cell_path_str);
        // Flush so the user sees progress before the (potentially slow) scan.
        use std::io::Write;
        let _ = std::io::stdout().flush();

        let rec = crate::scanner::scan_with_opts(
            &[cell_path.to_path_buf()],
            &out_dir,
            use_groq,
            incremental,
            None,
        )
        .with_context(|| format!("scanning cell {}", cell.id))?;

        let files = rec.file_count as usize;
        let caps = count_capabilities(&out_dir.join("workspace.sqlite")).unwrap_or(0);
        println!("+{} files, {} capabilities", files, caps);
        summary.push((cell.id.clone(), files, caps));
    }

    // Summary table
    println!();
    println!("{}", "─".repeat(60));
    println!("{:<28} {:>8} {:>12}", "CELL", "FILES", "CAPABILITIES");
    println!("{}", "─".repeat(60));
    let mut total_files = 0usize;
    let mut total_caps = 0usize;
    for (id, files, caps) in &summary {
        println!("{:<28} {:>8} {:>12}", id, files, caps);
        total_files += files;
        total_caps += caps;
    }
    println!("{}", "─".repeat(60));
    println!("{:<28} {:>8} {:>12}", "TOTAL", total_files, total_caps);

    Ok(())
}

// ── recent ────────────────────────────────────────────────────────────────────

fn recent(limit: usize) -> Result<()> {
    let query = crate::mem::Q_RECENT_CAPABILITIES.replace("LIMIT 20", &format!("LIMIT {}", limit));

    match crate::mem::sparql(&query, None) {
        Err(e) => {
            eprintln!("open-ontologies unavailable ({}); falling back to SQLite", e);
            recent_from_sqlite(limit)
        }
        Ok(rows) if rows.is_empty() => {
            eprintln!("No capabilities with prov:generatedAtTime found in graph store.");
            eprintln!("Run `cpmp portfolio scan` (or `cpmp computer discover`) to populate.");
            Ok(())
        }
        Ok(rows) => {
            println!("{:<36} {:<28} {:>6}", "CAPABILITY", "TIMESTAMP", "FILES");
            println!("{}", "─".repeat(74));
            for row in &rows {
                let cap   = row.get("cap").map(|s| s.as_str()).unwrap_or("—");
                let ts    = row.get("ts").map(|s| s.as_str()).unwrap_or("—");
                let files = row.get("files").map(|s| s.as_str()).unwrap_or("0");
                println!("{:<36} {:<28} {:>6}", cap, ts, files);
            }
            Ok(())
        }
    }
}

/// Fallback: query capabilities from the portfolio SQLite catalogs when the
/// open-ontologies graph store is unavailable or has no prov:generatedAtTime data.
fn recent_from_sqlite(limit: usize) -> Result<()> {
    let portfolio_dir = home_portfolio_dir()?;
    if !portfolio_dir.exists() {
        eprintln!("No portfolio scans found at {}", portfolio_dir.display());
        return Ok(());
    }

    // Collect (capability, timestamp, repo) from each repo's SQLite catalog
    let mut rows: Vec<(String, String, String)> = Vec::new();

    for entry in std::fs::read_dir(&portfolio_dir)? {
        let entry = entry?;
        let db_path = entry.path().join("workspace.sqlite");
        if !db_path.exists() { continue; }
        let repo_name = entry.file_name().to_string_lossy().to_string();
        if let Ok(conn) = crate::db::open(&db_path) {
            let ts: String = conn.query_row(
                "SELECT COALESCE(MAX(finished_at), MAX(timestamp), '') FROM scan_runs",
                [],
                |r| r.get(0),
            ).unwrap_or_default();

            let mut stmt = conn.prepare(
                "SELECT DISTINCT capability FROM capabilities ORDER BY rowid DESC"
            ).unwrap_or_else(|_| conn.prepare("SELECT ''").unwrap());

            let caps: Vec<String> = stmt.query_map([], |r| r.get::<_, String>(0))
                .unwrap_or_else(|_| panic!("query failed"))
                .filter_map(|r| r.ok())
                .filter(|c| !c.is_empty())
                .collect();

            for cap in caps {
                rows.push((cap, ts.clone(), repo_name.clone()));
            }
        }
    }

    // Sort newest-first by timestamp
    rows.sort_by(|a, b| b.1.cmp(&a.1));
    rows.truncate(limit);

    if rows.is_empty() {
        println!("No capabilities found in any portfolio scan.");
        return Ok(());
    }

    println!("{:<36} {:<28} {:<16}", "CAPABILITY", "TIMESTAMP", "REPO");
    println!("{}", "─".repeat(82));
    for (cap, ts, repo) in &rows {
        let ts_display = if ts.is_empty() { "—".to_string() } else { ts.clone() };
        println!("{:<36} {:<28} {:<16}", cap, ts_display, repo);
    }

    Ok(())
}

// ── status ────────────────────────────────────────────────────────────────────

fn status(manifest_path: PathBuf) -> Result<()> {
    let mut repos = load_manifest(&manifest_path)?;
    repos.sort_by_key(|r| r.priority);

    println!("Portfolio status: {} repos", repos.len());
    println!("{}", "─".repeat(72));
    println!("{:<24} {:<10} {}", "REPO", "STATUS", "LAST SCAN");
    println!("{}", "─".repeat(72));

    for repo in &repos {
        let db_path = home_portfolio_dir()?.join(&repo.name).join("workspace.sqlite");
        let (status_str, last_scan) = if db_path.exists() {
            let ts = query_last_scan(&db_path).unwrap_or_else(|_| "unknown".into());
            ("scanned".to_string(), ts)
        } else {
            ("not scanned".to_string(), "—".to_string())
        };
        println!("{:<24} {:<10} {}", repo.name, status_str, last_scan);
    }

    Ok(())
}

// ── overlap ───────────────────────────────────────────────────────────────────

fn overlap(repo_a: &str, repo_b: &str) -> Result<()> {
    let query = format!(
        r#"SELECT DISTINCT ?cap (COUNT(DISTINCT ?fileA) AS ?filesA) (COUNT(DISTINCT ?fileB) AS ?filesB)
WHERE {{
    ?fileA <urn:cpmp:implementsCapability> ?capNode .
    ?fileB <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(STRSTARTS(STR(?fileA), "file:///Users/sac/{repo_a}/"))
    FILTER(STRSTARTS(STR(?fileB), "file:///Users/sac/{repo_b}/"))
    FILTER(?fileA != ?fileB)
}}
GROUP BY ?cap
ORDER BY ?cap"#,
        repo_a = repo_a,
        repo_b = repo_b,
    );

    let rows = crate::mem::sparql(&query, None)?;

    if rows.is_empty() {
        println!("No shared capabilities found between {} and {}.", repo_a, repo_b);
        println!("(Ensure both repos have been scanned into the graph store.)");
        return Ok(());
    }

    let a_hdr = format!("{}_FILES", repo_a);
    let b_hdr = format!("{}_FILES", repo_b);
    println!("Capability overlap: {} ∩ {}", repo_a, repo_b);
    println!("{}", "─".repeat(72));
    println!("{:<36} {:>16} {:>16}", "CAPABILITY", a_hdr, b_hdr);
    println!("{}", "─".repeat(72));
    for row in &rows {
        let cap = row.get("cap").map(String::as_str).unwrap_or("—");
        let fa  = parse_int(row.get("filesA").map(String::as_str).unwrap_or("0"));
        let fb  = parse_int(row.get("filesB").map(String::as_str).unwrap_or("0"));
        println!("{:<36} {:>16} {:>16}", cap, fa, fb);
    }
    println!("{}", "─".repeat(72));
    println!("  {} shared capabilities", rows.len());
    Ok(())
}

// ── diff ──────────────────────────────────────────────────────────────────────

fn diff(repo_a: &str, repo_b: &str) -> Result<()> {
    // Capabilities present in repo_a files but NOT in repo_b files.
    // Uses per-side capNode variables + shared label join so that the shared
    // urn:cpmp:capability:* IRIs don't confuse the NOT EXISTS check.
    let query_only_a = format!(
        r#"SELECT ?cap (COUNT(DISTINCT ?fileA) AS ?files)
WHERE {{
    ?fileA <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(STRSTARTS(STR(?fileA), "file:///Users/sac/{repo_a}/"))
    FILTER NOT EXISTS {{
        ?fileB <urn:cpmp:implementsCapability> ?capNodeB .
        ?capNodeB <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
        FILTER(STRSTARTS(STR(?fileB), "file:///Users/sac/{repo_b}/"))
    }}
}}
GROUP BY ?cap
ORDER BY ?cap"#,
        repo_a = repo_a,
        repo_b = repo_b,
    );

    let query_only_b = format!(
        r#"SELECT ?cap (COUNT(DISTINCT ?fileB) AS ?files)
WHERE {{
    ?fileB <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(STRSTARTS(STR(?fileB), "file:///Users/sac/{repo_b}/"))
    FILTER NOT EXISTS {{
        ?fileA <urn:cpmp:implementsCapability> ?capNodeA .
        ?capNodeA <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
        FILTER(STRSTARTS(STR(?fileA), "file:///Users/sac/{repo_a}/"))
    }}
}}
GROUP BY ?cap
ORDER BY ?cap"#,
        repo_a = repo_a,
        repo_b = repo_b,
    );

    let only_a = crate::mem::sparql(&query_only_a, None)?;
    let only_b = crate::mem::sparql(&query_only_b, None)?;

    println!("Capability diff: {} vs {}", repo_a, repo_b);
    println!("{}", "─".repeat(60));

    println!("\nCapabilities only in {} ({}):", repo_a, only_a.len());
    if only_a.is_empty() {
        println!("  (none — all capabilities also present in {})", repo_b);
    } else {
        for row in &only_a {
            let cap   = row.get("cap").map(String::as_str).unwrap_or("—");
            let files = parse_int(row.get("files").map(String::as_str).unwrap_or("0"));
            println!("  {:<32}  ({} files)", cap, files);
        }
    }

    println!("\nCapabilities only in {} ({}):", repo_b, only_b.len());
    if only_b.is_empty() {
        println!("  (none — all capabilities also present in {})", repo_a);
    } else {
        for row in &only_b {
            let cap   = row.get("cap").map(String::as_str).unwrap_or("—");
            let files = parse_int(row.get("files").map(String::as_str).unwrap_or("0"));
            println!("  {:<32}  ({} files)", cap, files);
        }
    }

    println!();
    Ok(())
}

// ── hubs ──────────────────────────────────────────────────────────────────────

fn hubs(top: usize, repo: Option<&str>) -> Result<()> {
    let repo_filter = match repo {
        Some(r) => format!(
            r#"    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/{}/"))"#,
            r
        ),
        None => String::new(),
    };

    let query = format!(
        r#"SELECT ?file (COUNT(DISTINCT ?cap) AS ?caps)
WHERE {{
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
{filter}}}
GROUP BY ?file ORDER BY DESC(?caps) LIMIT {top}"#,
        filter = if repo_filter.is_empty() { String::new() } else { format!("{}\n", repo_filter) },
        top = top,
    );

    let rows = crate::mem::sparql(&query, None)?;

    let title = match repo {
        Some(r) => format!("Top {} capability hubs in {}", top, r),
        None    => format!("Top {} capability hubs (all repos)", top),
    };
    println!("{}", title);
    println!("{}", "─".repeat(80));
    println!("{:<40} {:<18} {:>6}", "FILE", "REPO", "CAPS");
    println!("{}", "─".repeat(80));

    for row in &rows {
        let file_iri = row.get("file").map(String::as_str).unwrap_or("");
        let caps     = parse_int(row.get("caps").map(String::as_str).unwrap_or("0"));

        // Extract repo name and short file path from IRI
        let (repo_name, short_file) = parse_file_iri(file_iri);
        println!("{:<40} {:<18} {:>6}", short_file, repo_name, caps);
    }
    println!("{}", "─".repeat(80));
    println!("  {} files shown", rows.len());
    Ok(())
}

// ── co_occurrence ─────────────────────────────────────────────────────────────

fn co_occurrence(min_count: usize, repo: Option<&str>) -> Result<()> {
    let repo_filter = match repo {
        Some(r) => format!(
            r#"    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/{}/"))"#,
            r
        ),
        None => String::new(),
    };

    // Find pairs of capabilities that appear together in the same file.
    // FILTER(?cap1 < ?cap2) prevents double-counting (A,B) and (B,A).
    // Note: Oxigraph does not support HAVING on aggregates — filter in Rust instead.
    let query = format!(
        r#"SELECT ?cap1 ?cap2 (COUNT(DISTINCT ?file) AS ?co_count)
WHERE {{
    ?file <urn:cpmp:implementsCapability> ?node1 .
    ?file <urn:cpmp:implementsCapability> ?node2 .
    ?node1 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap1 .
    ?node2 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap2 .
    FILTER(?cap1 < ?cap2)
{filter}}}
GROUP BY ?cap1 ?cap2
ORDER BY DESC(?co_count)
LIMIT 200"#,
        filter = if repo_filter.is_empty() {
            String::new()
        } else {
            format!("{}\n", repo_filter)
        },
    );

    let all_rows = crate::mem::sparql(&query, None)?;

    // Apply min_count filter in Rust (Oxigraph HAVING not supported)
    let rows: Vec<_> = all_rows
        .into_iter()
        .filter(|row| {
            let count = parse_int(row.get("co_count").map(String::as_str).unwrap_or("0"));
            count >= min_count as u64
        })
        .take(30)
        .collect();

    // Fetch graph store triple count for the header
    let triple_count = crate::mem::stats(None)
        .ok()
        .and_then(|v| v["triples"].as_u64())
        .unwrap_or(0);

    let title = match repo {
        Some(r) => format!(
            "Capability co-occurrence (>={} files) in {}  [{} triples]",
            min_count, r, triple_count
        ),
        None => format!(
            "Capability co-occurrence (>={} files)  [{} triples]",
            min_count, triple_count
        ),
    };
    println!("{}", title);
    println!();

    if rows.is_empty() {
        println!("  (no co-occurring pairs found at min_count={})", min_count);
        println!("  Ensure repos have been scanned: `cpmp portfolio scan`");
        return Ok(());
    }

    println!("{:<20} {:<20} {:>8}  COUPLING", "CAP_A", "CAP_B", "CO_FILES");
    println!("{}", "─".repeat(65));

    for row in &rows {
        let cap1  = row.get("cap1").map(String::as_str).unwrap_or("—");
        let cap2  = row.get("cap2").map(String::as_str).unwrap_or("—");
        let count = parse_int(row.get("co_count").map(String::as_str).unwrap_or("0"));
        let coupling = if count >= 500 {
            "strong"
        } else if count >= 100 {
            "moderate"
        } else {
            "weak"
        };
        println!("{:<20} {:<20} {:>8}  {}", cap1, cap2, count, coupling);
    }

    println!("{}", "─".repeat(65));
    println!("  {} pairs shown (limit 30)", rows.len());

    Ok(())
}

// ── matrix ────────────────────────────────────────────────────────────────────

/// Short display name for a repo (first 4 chars, or full if shorter).
fn short_name(name: &str) -> String {
    // Use up to 4 chars; preserve readability for short names
    name.chars().take(4).collect()
}

/// Repo short-name map matching the spec: speckit-ralph→spec, open-ontologies→open, etc.
fn repo_short(name: &str) -> String {
    match name {
        "speckit-ralph"    => "spec".to_string(),
        "open-ontologies"  => "open".to_string(),
        "dteam"            => "dtea".to_string(),
        "unibit"           => "unit".to_string(),
        "clap-noun-verb"   => "clap".to_string(),
        "mcpp"             => "mcpp".to_string(),
        "ostar"            => "osta".to_string(),
        "ggen"             => "ggen".to_string(),
        "wasm4pm"          => "wasm".to_string(),
        "capability-map"   => "cmap".to_string(),
        other              => short_name(other),
    }
}

fn matrix(min_repos: usize, format: &str, manifest_path: PathBuf) -> Result<()> {
    // ── 1. Load repo order from manifest (for column ordering) ────────────────
    let manifest_repos: Vec<String> = if manifest_path.exists() {
        load_manifest(&manifest_path)
            .unwrap_or_default()
            .into_iter()
            .map(|r| r.name)
            .collect()
    } else {
        Vec::new()
    };

    // ── 2. Query live SPARQL graph store ──────────────────────────────────────
    let sparql_query = r#"SELECT DISTINCT ?cap ?file
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}
ORDER BY ?cap ?file"#;

    // repo_name → set of capabilities
    let mut data: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    let use_sparql = crate::mem::is_available();
    if use_sparql {
        match crate::mem::sparql(sparql_query, None) {
            Ok(rows) if !rows.is_empty() => {
                for row in &rows {
                    let cap = row.get("cap").map(String::as_str).unwrap_or("").to_string();
                    let file_iri = row.get("file").map(String::as_str).unwrap_or("");
                    if cap.is_empty() { continue; }
                    let (repo, _) = parse_file_iri(file_iri);
                    data.entry(repo).or_default().insert(cap);
                }
            }
            _ => {
                // SPARQL returned empty or failed — fall through to SQLite
                matrix_from_sqlite(&mut data)?;
            }
        }
    } else {
        matrix_from_sqlite(&mut data)?;
    }

    if data.is_empty() {
        eprintln!("No capability data found. Run `cpmp portfolio scan` to populate.");
        return Ok(());
    }

    // ── 3. Determine repo column order ────────────────────────────────────────
    // Manifest order first, then any extras sorted
    let mut repos: Vec<String> = Vec::new();
    for r in &manifest_repos {
        if data.contains_key(r) {
            repos.push(r.clone());
        }
    }
    for r in data.keys() {
        if !repos.contains(r) {
            repos.push(r.clone());
        }
    }

    // ── 4. Collect all distinct capabilities ─────────────────────────────────
    let all_caps: BTreeSet<String> = data.values().flat_map(|s| s.iter().cloned()).collect();

    // ── 5. Apply --min-repos filter ───────────────────────────────────────────
    let caps: Vec<String> = all_caps
        .into_iter()
        .filter(|cap| {
            let count = repos.iter().filter(|r| {
                data.get(*r).map(|s| s.contains(cap)).unwrap_or(false)
            }).count();
            count >= min_repos
        })
        .collect();

    // ── 6. Render ─────────────────────────────────────────────────────────────
    match format {
        "csv"  => render_csv(&caps, &repos, &data),
        "json" => render_json(&caps, &repos, &data),
        _      => render_table(&caps, &repos, &data, min_repos),
    }
}

/// Populate `data` from per-repo SQLite portfolio catalogs (fallback path).
fn matrix_from_sqlite(data: &mut BTreeMap<String, BTreeSet<String>>) -> Result<()> {
    let portfolio_dir = home_portfolio_dir()?;
    if !portfolio_dir.exists() {
        return Ok(());
    }
    for entry in std::fs::read_dir(&portfolio_dir)? {
        let entry = entry?;
        let db_path = entry.path().join("workspace.sqlite");
        if !db_path.exists() { continue; }
        let repo_name = entry.file_name().to_string_lossy().to_string();
        if let Ok(conn) = crate::db::open(&db_path) {
            let mut stmt = conn.prepare(
                "SELECT DISTINCT capability FROM capabilities WHERE capability <> ''"
            ).unwrap_or_else(|_| conn.prepare("SELECT ''").unwrap());
            let caps: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .unwrap_or_else(|_| panic!("SQLite query failed"))
                .filter_map(|r| r.ok())
                .filter(|c| !c.is_empty())
                .collect();
            for cap in caps {
                data.entry(repo_name.clone()).or_default().insert(cap);
            }
        }
    }
    Ok(())
}

fn render_table(
    caps: &[String],
    repos: &[String],
    data: &BTreeMap<String, BTreeSet<String>>,
    min_repos: usize,
) -> Result<()> {
    let total_caps = caps.len();
    let n_repos = repos.len();

    // Column headers: short names, right-padded to 4
    let col_w = 4usize;
    let cap_col_w = 20usize;
    let breadth_col = 5usize; // "repos" breadth column

    // Title
    println!("Capability Coverage Matrix  ({} repos × {} capabilities{})",
        n_repos, total_caps,
        if min_repos > 1 { format!(", min {} repos", min_repos) } else { String::new() }
    );
    println!();

    // Header row
    let short_names: Vec<String> = repos.iter().map(|r| repo_short(r)).collect();
    print!("{:<cap_w$}", "", cap_w = cap_col_w);
    for sn in &short_names {
        print!(" {:>cw$}", sn, cw = col_w);
    }
    println!("  repos");

    // Separator
    let sep_len = cap_col_w + (col_w + 1) * n_repos + 2 + breadth_col;
    println!("{}", "─".repeat(sep_len));

    // One row per capability
    for cap in caps {
        // Truncate cap name to cap_col_w
        let cap_display: String = cap.chars().take(cap_col_w).collect();
        print!("{:<cap_w$}", cap_display, cap_w = cap_col_w);
        let mut breadth = 0usize;
        for repo in repos {
            let has = data.get(repo).map(|s| s.contains(cap)).unwrap_or(false);
            if has { breadth += 1; }
            print!(" {:>cw$}", if has { "✓" } else { " " }, cw = col_w);
        }
        println!("  {:>bw$}", breadth, bw = breadth_col);
    }

    // Separator
    println!("{}", "─".repeat(sep_len));

    // Coverage row
    print!("{:<cap_w$}", "Coverage:", cap_w = cap_col_w);
    for repo in repos {
        let repo_cap_count = caps.iter().filter(|c| {
            data.get(repo).map(|s| s.contains(*c)).unwrap_or(false)
        }).count();
        let score = format!("{}/{}", repo_cap_count, total_caps);
        print!(" {:>cw$}", score, cw = col_w);
    }
    println!();

    Ok(())
}

fn render_csv(
    caps: &[String],
    repos: &[String],
    data: &BTreeMap<String, BTreeSet<String>>,
) -> Result<()> {
    // Header
    let header_cols: Vec<String> = std::iter::once("capability".to_string())
        .chain(repos.iter().cloned())
        .collect();
    println!("{}", header_cols.join(","));

    // Rows
    for cap in caps {
        let mut row = vec![cap.clone()];
        for repo in repos {
            let has = data.get(repo).map(|s| s.contains(cap)).unwrap_or(false);
            row.push(if has { "1" } else { "0" }.to_string());
        }
        println!("{}", row.join(","));
    }

    Ok(())
}

fn render_json(
    caps: &[String],
    repos: &[String],
    data: &BTreeMap<String, BTreeSet<String>>,
) -> Result<()> {
    // Build {"matrix": {"CapName": {"repo": true/false, ...}, ...}}
    let mut matrix_obj = serde_json::Map::new();
    for cap in caps {
        let mut repo_map = serde_json::Map::new();
        for repo in repos {
            let has = data.get(repo).map(|s| s.contains(cap)).unwrap_or(false);
            repo_map.insert(repo.clone(), serde_json::Value::Bool(has));
        }
        matrix_obj.insert(cap.clone(), serde_json::Value::Object(repo_map));
    }
    let out = serde_json::json!({ "matrix": matrix_obj });
    println!("{}", serde_json::to_string_pretty(&out)?);
    Ok(())
}

// ── snapshot ──────────────────────────────────────────────────────────────────

/// Snapshot data structures (serialised to ~/.cpmp/snapshots/<id>.json).

#[derive(Serialize, Deserialize, Debug, Clone)]
struct SnapshotGraph {
    triples: u64,
    individuals: u64,
    classes: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct SnapshotScanQuality {
    repos: usize,
    total_files: u64,
    total_symbols: u64,
    freshness_grade: String,
    oldest_scan_age_h: f64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct SnapshotCapabilities {
    total_distinct: u64,
    taxonomy_coverage: usize,
    by_agent: BTreeMap<String, u64>,
    top5: Vec<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct SnapshotConformance {
    declared_fitness: f64,
    chain_events: u64,
    top_activity: String,
    violations_by_rule: BTreeMap<String, usize>,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct SnapshotGap {
    repo: String,
    missing: String,
    confidence: String,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct SnapshotCoOccurrence {
    cap1: String,
    cap2: String,
    files: u64,
}

#[derive(Serialize, Deserialize, Debug, Clone)]
struct PortfolioSnapshot {
    snapshot_id: String,
    cpmp_version: String,
    graph: SnapshotGraph,
    scan_quality: SnapshotScanQuality,
    capabilities: SnapshotCapabilities,
    conformance: SnapshotConformance,
    gaps: Vec<SnapshotGap>,
    top_co_occurrences: Vec<SnapshotCoOccurrence>,
    /// Health score computed at snapshot time (0-100). Populated by `portfolio health`.
    #[serde(default)]
    health_score: Option<f64>,
}

fn snapshots_dir(out: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(p) = out {
        return Ok(p);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    Ok(PathBuf::from(home).join(".cpmp").join("snapshots"))
}

fn snapshot(out: Option<PathBuf>, do_diff: bool) -> Result<()> {
    let dir = snapshots_dir(out)?;
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("create snapshots dir {}", dir.display()))?;

    let now = chrono::Utc::now();
    let snapshot_id = now.format("%Y-%m-%dT%H-%M-%SZ").to_string();

    // ── 1. Graph stats ─────────────────────────────────────────────────────────
    let graph_stats = crate::mem::stats(None).unwrap_or_default();
    let triples     = graph_stats["triples"].as_u64().unwrap_or(0);
    let individuals = graph_stats["individuals"].as_u64().unwrap_or(0);

    let classes_rows = crate::mem::sparql(
        "SELECT (COUNT(DISTINCT ?c) AS ?n) WHERE { ?c a <http://www.w3.org/2002/07/owl#Class> }",
        None,
    ).unwrap_or_default();
    let classes = classes_rows.first()
        .and_then(|r| r.get("n"))
        .and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok())
        .unwrap_or(0);

    // ── 2. Scan quality ────────────────────────────────────────────────────────
    let (repos_scanned, _repos_total, total_files, total_symbols, oldest_age_str, grade) =
        collect_scan_quality_for_snapshot();

    // Parse oldest_age_h from the display string
    let oldest_age_h: f64 = if oldest_age_str == "—" {
        0.0
    } else if oldest_age_str.ends_with("m ago") {
        oldest_age_str.trim_end_matches(" ago").trim_end_matches('m')
            .parse::<f64>().unwrap_or(0.0) / 60.0
    } else {
        oldest_age_str.trim_end_matches(" ago").trim_end_matches('h')
            .parse::<f64>().unwrap_or(0.0)
    };

    // ── 3. Capabilities ────────────────────────────────────────────────────────
    let cap_count_rows = crate::mem::sparql(
        "SELECT (COUNT(DISTINCT ?cap) AS ?n) WHERE { ?capNode a <urn:cpmp:Capability> ; <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap }",
        None,
    ).unwrap_or_default();
    let total_distinct = cap_count_rows.first()
        .and_then(|r| r.get("n"))
        .and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok())
        .unwrap_or(0);

    let taxonomy_coverage = crate::rdf::CAPABILITY_TAXONOMY.len();

    // Agent load
    let agent_rows = crate::mem::sparql(crate::mem::Q_AGENT_LOAD, None).unwrap_or_default();
    let mut by_agent: BTreeMap<String, u64> = BTreeMap::new();
    for r in &agent_rows {
        if let Some(agent) = r.get("agent") {
            if !agent.is_empty() {
                let inv = r.get("invocations")
                    .and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok())
                    .unwrap_or(0);
                by_agent.insert(agent.clone(), inv);
            }
        }
    }

    // Top 5 capabilities
    const Q_TOP5: &str = r#"SELECT ?cap (COUNT(DISTINCT ?file) AS ?files)
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
}
GROUP BY ?cap ORDER BY DESC(?files) LIMIT 5"#;
    let top5_rows = crate::mem::sparql(Q_TOP5, None).unwrap_or_default();
    let top5: Vec<String> = top5_rows.iter()
        .filter_map(|r| r.get("cap").cloned())
        .filter(|c| !c.is_empty())
        .collect();

    // ── 4. Chain conformance ───────────────────────────────────────────────────
    let chain_path = std::path::Path::new("/Users/sac/speckit-ralph/.portfolio/chain.json");
    let (chain_events, declared_fitness, top_activity, violations_by_rule) =
        if chain_path.exists() {
            match crate::chain_mine::load_chain_events(chain_path) {
                Ok(events) => {
                    let count = events.len() as u64;
                    let result = crate::chain_mine::check_declared_conformance(&events);
                    let top_act = result.rules.iter()
                        .max_by_key(|(_, p, v)| p + v)
                        .map(|(n, _, _)| n.clone())
                        .unwrap_or_else(|| "—".into());
                    // Find actual top activity from events
                    let mut act_counts: BTreeMap<String, usize> = BTreeMap::new();
                    for e in &events {
                        *act_counts.entry(e.activity.clone()).or_insert(0) += 1;
                    }
                    let real_top = act_counts.iter().max_by_key(|(_, c)| *c)
                        .map(|(a, _)| a.clone())
                        .unwrap_or(top_act);

                    let mut viols: BTreeMap<String, usize> = BTreeMap::new();
                    for (name, _passed, violated) in &result.rules {
                        let key = name.to_lowercase().replace(' ', "_").replace('-', "_");
                        viols.insert(key, *violated);
                    }
                    (count, result.fitness, real_top, viols)
                }
                Err(_) => (0, 0.0, "—".to_string(), BTreeMap::new()),
            }
        } else {
            (0, 0.0, "—".to_string(), BTreeMap::new())
        };

    // ── 5. Gaps ────────────────────────────────────────────────────────────────
    let gaps: Vec<SnapshotGap> = collect_gaps_for_snapshot();

    // ── 6. Co-occurrences ──────────────────────────────────────────────────────
    let cooc_rows = crate::mem::sparql(
        r#"SELECT ?cap1 ?cap2 (COUNT(DISTINCT ?file) AS ?co)
WHERE {
    ?file <urn:cpmp:implementsCapability> ?n1 .
    ?file <urn:cpmp:implementsCapability> ?n2 .
    ?n1 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap1 .
    ?n2 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap2 .
    FILTER(?cap1 < ?cap2)
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}
GROUP BY ?cap1 ?cap2 ORDER BY DESC(?co) LIMIT 5"#,
        None,
    ).unwrap_or_default();
    let top_co_occurrences: Vec<SnapshotCoOccurrence> = cooc_rows.iter()
        .filter_map(|r| {
            let c1 = r.get("cap1")?.clone();
            let c2 = r.get("cap2")?.clone();
            let files = r.get("co")
                .and_then(|v| v.split("^^").next().unwrap_or(v).trim_matches('"').parse::<u64>().ok())
                .unwrap_or(0);
            if c1.is_empty() || c2.is_empty() { return None; }
            Some(SnapshotCoOccurrence { cap1: c1, cap2: c2, files })
        })
        .collect();

    // ── Assemble ───────────────────────────────────────────────────────────────
    let snap = PortfolioSnapshot {
        snapshot_id: snapshot_id.clone(),
        cpmp_version: env!("CARGO_PKG_VERSION").to_string(),
        graph: SnapshotGraph { triples, individuals, classes },
        scan_quality: SnapshotScanQuality {
            repos: repos_scanned,
            total_files,
            total_symbols,
            freshness_grade: grade.to_string(),
            oldest_scan_age_h: oldest_age_h,
        },
        capabilities: SnapshotCapabilities {
            total_distinct,
            taxonomy_coverage,
            by_agent,
            top5,
        },
        conformance: SnapshotConformance {
            declared_fitness,
            chain_events,
            top_activity,
            violations_by_rule,
        },
        gaps,
        top_co_occurrences,
        health_score: None,
    };

    // ── Save ───────────────────────────────────────────────────────────────────
    let snap_path = dir.join(format!("{}.json", snapshot_id));
    let json_pretty = serde_json::to_string_pretty(&snap)?;
    std::fs::write(&snap_path, &json_pretty)
        .with_context(|| format!("write snapshot {}", snap_path.display()))?;

    println!("{}", json_pretty);
    eprintln!("Snapshot saved → {}", snap_path.display());

    // ── Diff ───────────────────────────────────────────────────────────────────
    if do_diff {
        println!();
        diff_snapshots(&dir, &snap)?;
    }

    Ok(())
}

fn list_snapshots() -> Result<()> {
    let dir = snapshots_dir(None)?;
    if !dir.exists() {
        println!("No snapshots found. Run: cpmp portfolio snapshot");
        return Ok(());
    }

    let mut entries: Vec<_> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
        .collect();
    entries.sort_by_key(|e| e.file_name());

    if entries.is_empty() {
        println!("No snapshots found. Run: cpmp portfolio snapshot");
        return Ok(());
    }

    println!("{:<28} {:>10} {:>12} {:>8} {:>9}",
        "SNAPSHOT_ID", "TRIPLES", "CONFORMANCE", "GAPS", "FRESHNESS");
    println!("{}", "─".repeat(75));

    for entry in &entries {
        let path = entry.path();
        let raw = std::fs::read_to_string(&path).unwrap_or_default();
        let snap: PortfolioSnapshot = match serde_json::from_str(&raw) {
            Ok(s) => s,
            Err(_) => continue,
        };
        let fitness = if snap.conformance.declared_fitness > 0.0 {
            format!("{:.1}%", snap.conformance.declared_fitness * 100.0)
        } else {
            "N/A".to_string()
        };
        println!("{:<28} {:>10} {:>12} {:>8} {:>9}",
            snap.snapshot_id,
            fmt_num_u64(snap.graph.triples),
            fitness,
            snap.gaps.len(),
            snap.scan_quality.freshness_grade,
        );
    }

    println!("{}", "─".repeat(75));
    println!("  {} snapshots  (dir: {})", entries.len(), dir.display());
    Ok(())
}

fn diff_snapshots(dir: &Path, current: &PortfolioSnapshot) -> Result<()> {
    // Find the most recent previous snapshot (not the current one).
    let mut entries: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
        .filter(|e| {
            // Exclude the snapshot we just wrote (by matching the id in filename).
            let name = e.file_name();
            let name_str = name.to_string_lossy();
            !name_str.contains(&current.snapshot_id)
        })
        .collect();
    entries.sort_by_key(|e| e.file_name());

    let prev: PortfolioSnapshot = match entries.last() {
        None => {
            println!("No previous snapshot to compare with.");
            return Ok(());
        }
        Some(e) => {
            let raw = std::fs::read_to_string(e.path())
                .with_context(|| format!("read snapshot {}", e.path().display()))?;
            serde_json::from_str(&raw)
                .with_context(|| "parse previous snapshot")?
        }
    };

    // Compute elapsed time
    let prev_dt = chrono::DateTime::parse_from_rfc3339(
        &prev.snapshot_id.replace("T", "T").replace("-", "-")
    );
    // snapshot_id is "2026-05-29T09-47-00Z" — dashes in time part, need colons
    let prev_id_rfc3339 = {
        // Format is YYYY-MM-DDTHH-MM-SSZ → YYYY-MM-DDTHH:MM:SSZ
        let parts: Vec<&str> = prev.snapshot_id.splitn(2, 'T').collect();
        if parts.len() == 2 {
            let time_part = parts[1].replacen('-', ":", 2);
            format!("{}T{}", parts[0], time_part)
        } else {
            prev.snapshot_id.clone()
        }
    };
    let curr_id_rfc3339 = {
        let parts: Vec<&str> = current.snapshot_id.splitn(2, 'T').collect();
        if parts.len() == 2 {
            let time_part = parts[1].replacen('-', ":", 2);
            format!("{}T{}", parts[0], time_part)
        } else {
            current.snapshot_id.clone()
        }
    };

    let elapsed_str = match (
        chrono::DateTime::parse_from_rfc3339(&prev_id_rfc3339),
        chrono::DateTime::parse_from_rfc3339(&curr_id_rfc3339),
    ) {
        (Ok(p), Ok(c)) => {
            let dur = c.signed_duration_since(p);
            let h = dur.num_seconds() as f64 / 3600.0;
            format!("{:.1}h", h)
        }
        _ => "?".to_string(),
    };
    let _ = prev_dt; // suppress unused warning

    println!("Portfolio Snapshot Diff");
    println!("{} → {}  (elapsed: {})",
        prev.snapshot_id, current.snapshot_id, elapsed_str);
    println!();
    println!("{:<28} {:>12} {:>12} {:>10}",
        "METRIC", "BEFORE", "AFTER", "CHANGE");
    println!("{}", "─".repeat(67));

    // Helper macro-like function for printing a row
    fn diff_row(metric: &str, before: i64, after: i64) {
        let change = after - before;
        let arrow = if change > 0 { "↑" } else if change < 0 { "↓" } else { "→" };
        let change_str = if change == 0 {
            "0".to_string()
        } else {
            format!("{:+}", change)
        };
        println!("{:<28} {:>12} {:>12} {:>8}  {}",
            metric,
            fmt_num_i64(before),
            fmt_num_i64(after),
            change_str,
            arrow,
        );
    }

    diff_row("Triples",        prev.graph.triples as i64,        current.graph.triples as i64);
    diff_row("Individuals",    prev.graph.individuals as i64,    current.graph.individuals as i64);
    diff_row("Files scanned",  prev.scan_quality.total_files as i64,  current.scan_quality.total_files as i64);
    diff_row("Symbols",        prev.scan_quality.total_symbols as i64, current.scan_quality.total_symbols as i64);
    diff_row("Capabilities",   prev.capabilities.total_distinct as i64, current.capabilities.total_distinct as i64);
    diff_row("Chain events",   prev.conformance.chain_events as i64,  current.conformance.chain_events as i64);
    diff_row("Capability gaps", prev.gaps.len() as i64,          current.gaps.len() as i64);

    // Freshness grade — letter comparison
    println!("{:<28} {:>12} {:>12} {:>8}  {}",
        "Freshness grade",
        prev.scan_quality.freshness_grade,
        current.scan_quality.freshness_grade,
        "",
        if current.scan_quality.freshness_grade > prev.scan_quality.freshness_grade { "↑" }
          else if current.scan_quality.freshness_grade < prev.scan_quality.freshness_grade { "↓" }
          else { "→" },
    );

    // Declared conformance — percent strings
    let prev_fit = if prev.conformance.declared_fitness > 0.0 {
        format!("{:.1}%", prev.conformance.declared_fitness * 100.0)
    } else { "N/A".to_string() };
    let curr_fit = if current.conformance.declared_fitness > 0.0 {
        format!("{:.1}%", current.conformance.declared_fitness * 100.0)
    } else { "N/A".to_string() };
    let fit_change = if prev.conformance.declared_fitness > 0.0 && current.conformance.declared_fitness > 0.0 {
        let delta = (current.conformance.declared_fitness - prev.conformance.declared_fitness) * 100.0;
        format!("{:+.1}%", delta)
    } else { "N/A".to_string() };
    let fit_arrow = if prev.conformance.declared_fitness < current.conformance.declared_fitness { "↑" }
        else if prev.conformance.declared_fitness > current.conformance.declared_fitness { "↓" }
        else { "→" };
    println!("{:<28} {:>12} {:>12} {:>8}  {}", "Declared conformance", prev_fit, curr_fit, fit_change, fit_arrow);

    println!("{}", "─".repeat(67));

    // Capability changes
    let prev_caps: BTreeSet<String> = BTreeSet::new(); // We don't store full cap list in snapshot
    let _ = prev_caps;

    // Gap changes
    let prev_gap_set: BTreeSet<String> = prev.gaps.iter()
        .map(|g| format!("{}:{}", g.repo, g.missing))
        .collect();
    let curr_gap_set: BTreeSet<String> = current.gaps.iter()
        .map(|g| format!("{}:{}", g.repo, g.missing))
        .collect();
    let new_gaps: Vec<_> = curr_gap_set.difference(&prev_gap_set).collect();
    let resolved_gaps: Vec<_> = prev_gap_set.difference(&curr_gap_set).collect();

    if !new_gaps.is_empty() || !resolved_gaps.is_empty() {
        println!();
        if !new_gaps.is_empty() {
            println!("New gaps (+{}):", new_gaps.len());
            for g in &new_gaps { println!("  + {}", g); }
        }
        if !resolved_gaps.is_empty() {
            println!("Resolved gaps (-{}):", resolved_gaps.len());
            for g in &resolved_gaps { println!("  - {}", g); }
        }
    }

    Ok(())
}

fn collect_scan_quality_for_snapshot() -> (usize, usize, u64, u64, String, char) {
    use serde::Deserialize as D;

    #[derive(D)]
    struct Manifest { #[serde(default)] repos: Vec<RepoEntry2> }
    #[derive(D)]
    struct RepoEntry2 { name: String, #[serde(default)] priority: u32 }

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

fn collect_gaps_for_snapshot() -> Vec<SnapshotGap> {
    let co_query = r#"SELECT ?cap1 ?cap2 (COUNT(DISTINCT ?file) AS ?co_count)
WHERE {
    ?file <urn:cpmp:implementsCapability> ?n1 .
    ?file <urn:cpmp:implementsCapability> ?n2 .
    ?n1 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap1 .
    ?n2 <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap2 .
    FILTER(?cap1 < ?cap2)
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}
GROUP BY ?cap1 ?cap2 ORDER BY DESC(?co_count) LIMIT 50"#;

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

    let coverage_q = r#"SELECT DISTINCT ?file ?cap
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    FILTER(STRSTARTS(STR(?file), "file:///Users/sac/"))
}"#;
    let cov_rows = crate::mem::sparql(coverage_q, None).unwrap_or_default();
    let mut coverage: std::collections::HashMap<String, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    for r in cov_rows {
        let file = r.get("file").cloned().unwrap_or_default();
        let cap  = r.get("cap").cloned().unwrap_or_default();
        if cap.is_empty() { continue; }
        let path = file.trim_start_matches("file:///Users/sac/").trim_start_matches("file://");
        let repo = path.split('/').next().unwrap_or("").to_string();
        if repo.is_empty() { continue; }
        coverage.entry(repo).or_default().insert(cap);
    }

    let mut gap_map: std::collections::HashMap<(String, String), (u64, String)> =
        std::collections::HashMap::new();
    for (repo, caps) in &coverage {
        for (cap1, cap2, count) in &rules {
            if caps.contains(cap1) && !caps.contains(cap2) {
                let e = gap_map.entry((repo.clone(), cap2.clone())).or_insert((0, "LOW".into()));
                if *count > e.0 {
                    *e = (*count, if *count >= 500 { "HIGH" } else if *count >= 200 { "MEDIUM" } else { "LOW" }.into());
                }
            }
            if caps.contains(cap2) && !caps.contains(cap1) {
                let e = gap_map.entry((repo.clone(), cap1.clone())).or_insert((0, "LOW".into()));
                if *count > e.0 {
                    *e = (*count, if *count >= 500 { "HIGH" } else if *count >= 200 { "MEDIUM" } else { "LOW" }.into());
                }
            }
        }
    }

    let mut result: Vec<SnapshotGap> = gap_map
        .into_iter()
        .filter(|(_, (count, _))| *count >= 100)
        .map(|((repo, missing), (_, confidence))| SnapshotGap { repo, missing, confidence })
        .collect();
    result.sort_by(|a, b| a.repo.cmp(&b.repo).then(a.missing.cmp(&b.missing)));
    result
}

// ── health ────────────────────────────────────────────────────────────────────

/// Health scoring dimensions (name, weight, score 0-100, trend arrow).
struct Dimension {
    name: &'static str,
    score: f64,
    weight: f64,  // 0.0-1.0, must sum to 1.0 across all dimensions
    trend: char,  // '↑' '↓' '→'
}

/// Map a 0-100 score to a letter grade.
fn letter_grade(score: f64) -> &'static str {
    if score >= 90.0      { "A"  }
    else if score >= 80.0 { "B+" }
    else if score >= 70.0 { "B"  }
    else if score >= 60.0 { "B-" }
    else if score >= 50.0 { "C+" }
    else if score >= 40.0 { "C"  }
    else if score >= 30.0 { "C-" }
    else                  { "D"  }
}

/// Trend arrow: ↑ if improved >5 pts, ↓ if worse >5 pts, → otherwise.
fn trend_arrow(current: f64, previous: f64) -> char {
    let delta = current - previous;
    if delta > 5.0       { '↑' }
    else if delta < -5.0 { '↓' }
    else                 { '→' }
}

/// Compute the scan-freshness score (0-100) from oldest_scan_age_h and grade.
fn score_scan_freshness(snap: &PortfolioSnapshot) -> f64 {
    let age = snap.scan_quality.oldest_scan_age_h;
    if age == 0.0 && snap.scan_quality.repos == 0 {
        return 0.0;
    }
    match snap.scan_quality.freshness_grade.chars().next().unwrap_or('D') {
        'A' => 100.0,
        'B' => {
            // B covers < 24h; interpolate 90 → 70 over 1h..24h
            if age <= 1.0      { 90.0 }
            else if age <= 4.0 { 90.0 - (age - 1.0) / 3.0 * 20.0 }
            else               { 70.0 }
        }
        'C' => {
            // C covers >= 24h; interpolate 40 → 10 over 24h..168h
            if age <= 24.0      { 70.0 }
            else if age <= 168.0 { 70.0 - (age - 24.0) / 144.0 * 30.0 }
            else                { 10.0 }
        }
        _   => 10.0, // D — some repos never scanned
    }
}

/// Compute declared-conformance score (0-100).
fn score_conformance(snap: &PortfolioSnapshot) -> f64 {
    if snap.conformance.declared_fitness <= 0.0 { 0.0 }
    else { (snap.conformance.declared_fitness * 100.0).clamp(0.0, 100.0) }
}

/// Compute capability-coverage score (0-100).
/// Uses total_distinct vs taxonomy_coverage as a proxy.
fn score_capability_coverage(snap: &PortfolioSnapshot) -> f64 {
    let taxonomy_size = snap.capabilities.taxonomy_coverage as f64;
    if taxonomy_size == 0.0 { return 0.0; }
    // If we have data from the graph, use total_distinct / taxonomy_size.
    // Otherwise fall back to SQLite via portfolio dir.
    if snap.capabilities.total_distinct > 0 {
        let ratio = snap.capabilities.total_distinct as f64 / taxonomy_size;
        (ratio * 100.0).clamp(0.0, 100.0)
    } else {
        // No graph data — use repos scanned as proxy (partial credit).
        if snap.scan_quality.repos == 0 { 0.0 } else { 30.0 }
    }
}

/// Compute symbol-coverage score (0-100): symbols / files, capped at 100.
fn score_symbol_coverage(snap: &PortfolioSnapshot) -> f64 {
    let files = snap.scan_quality.total_files as f64;
    if files == 0.0 { return 0.0; }
    let symbols = snap.scan_quality.total_symbols as f64;
    (symbols / files * 100.0).clamp(0.0, 100.0)
}

/// Compute audit-grade distribution score (0-100).
/// Approximated from conformance and gaps: high conformance + few gaps = good audit.
fn score_audit_grade(snap: &PortfolioSnapshot) -> f64 {
    // We don't run a fresh audit here (expensive).
    // Proxy: conformance_fitness contributes 60%, low gaps contribute 40%.
    let conformance_contrib = score_conformance(snap) * 0.60;
    let gap_contrib = score_gap_count(snap) * 0.40;
    (conformance_contrib + gap_contrib).clamp(0.0, 100.0)
}

/// Compute gap-count score (0-100): 100 with 0 gaps, -20 per MEDIUM, -40 per HIGH.
fn score_gap_count(snap: &PortfolioSnapshot) -> f64 {
    let mut score = 100.0f64;
    for gap in &snap.gaps {
        match gap.confidence.as_str() {
            "HIGH"   => score -= 40.0,
            "MEDIUM" => score -= 20.0,
            _        => score -= 5.0,  // LOW
        }
    }
    score.clamp(0.0, 100.0)
}

/// Compute the composite health score (0-100) from a snapshot.
fn compute_health_score(snap: &PortfolioSnapshot) -> f64 {
    let dims = build_dimensions(snap, '→', '→', '→', '→', '→', '→');
    dims.iter().map(|d| d.score * d.weight).sum()
}

fn build_dimensions(
    snap: &PortfolioSnapshot,
    t_fresh: char, t_conf: char, t_cov: char, t_sym: char, t_audit: char, t_gap: char,
) -> Vec<Dimension> {
    vec![
        Dimension { name: "Scan freshness",        score: score_scan_freshness(snap), weight: 0.20, trend: t_fresh },
        Dimension { name: "Conformance fitness",   score: score_conformance(snap),     weight: 0.25, trend: t_conf  },
        Dimension { name: "Capability coverage",   score: score_capability_coverage(snap), weight: 0.15, trend: t_cov },
        Dimension { name: "Symbol coverage",       score: score_symbol_coverage(snap), weight: 0.15, trend: t_sym  },
        Dimension { name: "Audit grade dist",      score: score_audit_grade(snap),     weight: 0.15, trend: t_audit },
        Dimension { name: "Gap count",             score: score_gap_count(snap),        weight: 0.10, trend: t_gap  },
    ]
}

/// Load all snapshots sorted oldest-first, return Vec<PortfolioSnapshot>.
fn load_all_snapshots(dir: &Path) -> Vec<PortfolioSnapshot> {
    if !dir.exists() { return vec![]; }
    let mut entries: Vec<_> = match std::fs::read_dir(dir) {
        Ok(r) => r.filter_map(|e| e.ok())
            .filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json"))
            .collect(),
        Err(_) => return vec![],
    };
    entries.sort_by_key(|e| e.file_name());
    entries.iter().filter_map(|e| {
        let raw = std::fs::read_to_string(e.path()).ok()?;
        serde_json::from_str::<PortfolioSnapshot>(&raw).ok()
    }).collect()
}

/// Convert snapshot_id ("2026-05-29T10-22-19Z") to a human-readable display string.
fn snap_id_to_display(id: &str) -> String {
    // Format: YYYY-MM-DDTHH-MM-SSZ → YYYY-MM-DDTHH:MM
    let parts: Vec<&str> = id.splitn(2, 'T').collect();
    if parts.len() == 2 {
        let time_part = parts[1].replacen('-', ":", 2);
        // Drop seconds+Z suffix for brevity
        let short_time: String = time_part.chars().take(5).collect();
        format!("{}T{}", parts[0], short_time)
    } else {
        id.to_string()
    }
}

fn health(history_limit: usize) -> Result<()> {
    let dir = snapshots_dir(None)?;
    let all_snaps = load_all_snapshots(&dir);

    // Compute health score for all snapshots (not just the last N — needed for baseline label)
    let scored: Vec<(f64, &PortfolioSnapshot)> = all_snaps.iter()
        .map(|s| (compute_health_score(s), s))
        .collect();

    // ── Current snapshot (latest) ─────────────────────────────────────────────
    let (_current_score, current_snap) = match scored.last() {
        Some(v) => *v,
        None => {
            println!("No portfolio snapshots found.");
            println!("Run: cpmp portfolio snapshot");
            return Ok(());
        }
    };

    // ── Previous snapshot for overall trend ───────────────────────────────────
    let prev_opt = if scored.len() >= 2 { Some(scored[scored.len() - 2]) } else { None };

    // ── Build dimensions with per-dimension trends ────────────────────────────
    let (t_fresh, t_conf, t_cov, t_sym, t_audit, t_gap) = if let Some((_, prev_snap)) = prev_opt {
        (
            trend_arrow(score_scan_freshness(current_snap), score_scan_freshness(prev_snap)),
            trend_arrow(score_conformance(current_snap),    score_conformance(prev_snap)),
            trend_arrow(score_capability_coverage(current_snap), score_capability_coverage(prev_snap)),
            trend_arrow(score_symbol_coverage(current_snap), score_symbol_coverage(prev_snap)),
            trend_arrow(score_audit_grade(current_snap),    score_audit_grade(prev_snap)),
            trend_arrow(score_gap_count(current_snap),      score_gap_count(prev_snap)),
        )
    } else {
        ('→', '→', '→', '→', '→', '→')
    };

    let dims = build_dimensions(current_snap, t_fresh, t_conf, t_cov, t_sym, t_audit, t_gap);
    let total_score: f64 = dims.iter().map(|d| d.score * d.weight).sum();
    let grade = letter_grade(total_score);

    // ── Overall trend ─────────────────────────────────────────────────────────
    let (trend_str, prev_label) = if let Some((prev_score, prev_snap)) = prev_opt {
        let delta = total_score - prev_score;
        let arrow = if delta > 5.0 { '↑' } else if delta < -5.0 { '↓' } else { '→' };
        let elapsed = snapshot_elapsed(prev_snap, current_snap);
        let sign = if delta >= 0.0 { "+" } else { "" };
        (
            format!("{} {}{:.0} from {}", arrow, sign, delta, elapsed),
            format!(" ({:.0} pts)", prev_score),
        )
    } else {
        ("→ (baseline — no previous snapshot)".to_string(), String::new())
    };

    let _ = prev_label; // used inline

    // ── Header ────────────────────────────────────────────────────────────────
    println!();
    println!("Portfolio Health Score");
    println!("{}", "━".repeat(68));
    println!();
    println!("Current:  {}  ({:.0}/100)    Trend: {}", grade, total_score, trend_str);
    println!();

    // ── Dimension table ───────────────────────────────────────────────────────
    println!("{:<26} {:>6}  {:>6}  {:>13}  TREND",
        "DIMENSION", "SCORE", "WEIGHT", "CONTRIBUTION");
    println!("{}", "─".repeat(58));
    for d in &dims {
        let contrib = d.score * d.weight;
        println!("{:<26} {:>6.0}  {:>5.0}%  {:>13.1}  {}",
            d.name,
            d.score,
            d.weight * 100.0,
            contrib,
            d.trend,
        );
    }
    println!("{}", "─".repeat(58));
    println!("{:<26} {:>6}  {:>6}  {:>13.1}  {} {}",
        "Total", "", "", total_score, "→", grade);

    // ── History table ─────────────────────────────────────────────────────────
    let history_count = scored.len().min(history_limit);
    let history_slice = &scored[scored.len() - history_count..];

    println!();
    println!("HISTORY (last {} snapshots)", history_count);
    let is_first_in_all = |idx_in_scored: usize| idx_in_scored == 0;
    let base_idx = scored.len() - history_count;

    for (local_i, (sc, snap)) in history_slice.iter().enumerate() {
        let global_i = base_idx + local_i;
        let is_last = local_i == history_slice.len() - 1;
        let label = if is_first_in_all(global_i) { " [baseline]" } else if is_last { " ← now" } else { "" };
        println!("  {}  {:.1}  {}{}",
            snap_id_to_display(&snap.snapshot_id),
            sc,
            letter_grade(*sc),
            label,
        );
    }

    println!();

    // ── Persist health score back to the latest snapshot ──────────────────────
    // We update the JSON file so future invocations and external tools can read it.
    persist_health_score_to_snapshot(&dir, current_snap, total_score)?;

    // ── Write graph triple (best-effort, non-fatal) ────────────────────────────
    write_health_score_triple(total_score);

    Ok(())
}

/// Compute elapsed-time display string between two snapshots.
fn snapshot_elapsed(prev: &PortfolioSnapshot, current: &PortfolioSnapshot) -> String {
    let to_rfc3339 = |id: &str| -> Option<chrono::DateTime<chrono::FixedOffset>> {
        let parts: Vec<&str> = id.splitn(2, 'T').collect();
        if parts.len() != 2 { return None; }
        let time_part = parts[1].replacen('-', ":", 2);
        chrono::DateTime::parse_from_rfc3339(&format!("{}T{}", parts[0], time_part)).ok()
    };

    match (to_rfc3339(&prev.snapshot_id), to_rfc3339(&current.snapshot_id)) {
        (Some(p), Some(c)) => {
            let dur = c.signed_duration_since(p);
            let secs = dur.num_seconds().abs();
            if secs < 60 {
                format!("{}s ago", secs)
            } else if secs < 3600 {
                format!("{}m ago", secs / 60)
            } else {
                format!("{:.1}h ago", secs as f64 / 3600.0)
            }
        }
        _ => "?".to_string(),
    }
}

/// Update the health_score field in the snapshot JSON file on disk.
fn persist_health_score_to_snapshot(dir: &Path, snap: &PortfolioSnapshot, score: f64) -> Result<()> {
    let filename = format!("{}.json", snap.snapshot_id);
    let path = dir.join(&filename);
    if !path.exists() { return Ok(()); }

    // Re-read, patch, write.
    let raw = std::fs::read_to_string(&path)
        .with_context(|| format!("read snapshot {}", path.display()))?;
    let mut val: serde_json::Value = serde_json::from_str(&raw)
        .with_context(|| "parse snapshot JSON")?;
    val["health_score"] = serde_json::json!(score);
    std::fs::write(&path, serde_json::to_string_pretty(&val)?)
        .with_context(|| format!("write snapshot {}", path.display()))?;
    Ok(())
}

/// Write health score as a graph triple (non-fatal — graph store may not be available).
fn write_health_score_triple(score: f64) {
    if !crate::mem::is_available() { return; }

    let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let score_str = format!("{}", score.round() as i64);

    let ttl = format!(
        r#"@prefix cpmp: <urn:cpmp:> .
@prefix xsd:  <http://www.w3.org/2001/XMLSchema#> .
@prefix prov: <http://www.w3.org/ns/prov#> .

<urn:cpmp:portfolio:speckit-ralph>
    cpmp:healthScore "{score}"^^xsd:integer ;
    cpmp:healthCheckedAt "{ts}"^^xsd:dateTime .
"#,
        score = score_str,
        ts    = now,
    );

    let tmp = std::env::temp_dir().join("cpmp-health-score.ttl");
    if std::fs::write(&tmp, ttl.as_bytes()).is_ok() {
        let _ = crate::mem::load_ttl(&tmp, None);
        let _ = std::fs::remove_file(&tmp);
    }
}

fn fmt_num_u64(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 { out.push(','); }
        out.push(c);
    }
    out.chars().rev().collect()
}

fn fmt_num_i64(n: i64) -> String {
    fmt_num_u64(n.unsigned_abs())
}

// ── iri / value helpers ───────────────────────────────────────────────────────

/// Strip `file:///Users/sac/` prefix; return (repo_name, last-2-components).
fn parse_file_iri(iri: &str) -> (String, String) {
    // IRI may already be stripped of <> by the bindings() helper
    let path = iri
        .trim_start_matches("file:///Users/sac/")
        .trim_start_matches("file://");

    // Split on '/'
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let repo = parts.first().cloned().unwrap_or("?").to_string();
    let short = if parts.len() >= 2 {
        format!("{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        parts.last().cloned().unwrap_or(path).to_string()
    };
    (repo, short)
}

/// Parse an integer value that may come back as `"26"^^<xsd:integer>` or plain `"26"`.
fn parse_int(raw: &str) -> u64 {
    // The bindings() helper strips the outer quotes already, leaving either:
    //   "26"   (rare — already stripped to just 26)
    //   26^^<http://...>  (typed literal remnant)
    //   26                (plain)
    let s = raw.split("^^").next().unwrap_or(raw).trim_matches('"');
    s.parse().unwrap_or(0)
}

// ── helpers ───────────────────────────────────────────────────────────────────

fn load_manifest(path: &Path) -> Result<Vec<RepoEntry>> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("read manifest {}", path.display()))?;
    let manifest: Manifest = toml::from_str(&raw)
        .with_context(|| format!("parse manifest {}", path.display()))?;
    Ok(manifest.repos)
}

fn home_portfolio_dir() -> Result<PathBuf> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    Ok(PathBuf::from(home).join(".cpmp").join("portfolio"))
}

fn count_capabilities(db_path: &Path) -> Result<usize> {
    if !db_path.exists() {
        return Ok(0);
    }
    let conn = crate::db::open(db_path)?;
    let n: i64 = conn.query_row(
        "SELECT COUNT(DISTINCT capability) FROM capabilities",
        [],
        |r| r.get(0),
    ).unwrap_or(0);
    Ok(n as usize)
}

fn query_last_scan(db_path: &Path) -> Result<String> {
    let conn = crate::db::open(db_path)?;
    let ts: String = conn.query_row(
        "SELECT COALESCE(MAX(finished_at), MAX(timestamp), '—') FROM scan_runs",
        [],
        |r| r.get(0),
    ).unwrap_or_else(|_| "—".into());
    Ok(ts)
}
