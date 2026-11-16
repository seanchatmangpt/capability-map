//! `cpmp obligation-push` — push cpmp findings as obligations to the
//! speckit-ralph portfolio queue (`portfolio.obligation.v2` schema).
//!
//! Three sources:
//!   gaps        — capability gap analysis (co-occurrence inference)
//!   conformance — declared DFLSS+TPS conformance violations from chain-mine
//!   recommend   — HIGH-priority recommendations from cpmp recommend

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

// ── Obligation struct ─────────────────────────────────────────────────────────

/// A portfolio obligation in `portfolio.obligation.v2` format, ready to be
/// written to `.portfolio/queue/pending/<id>.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Obligation {
    pub schema: String,
    pub id: String,
    pub cell: String,
    pub kind: String,
    pub verb: String,
    pub target: String,
    pub agent_pref: String,
    pub execution: String,
    pub priority: u8,
    pub description: String,
    pub created_at: String,
    /// Why this obligation was created (cpmp evidence).
    pub reason: String,
    /// Suggested cpmp command to resolve the obligation.
    pub suggested_command: String,
    /// Which cpmp source produced this obligation.
    pub source: String,
}

impl Obligation {
    pub fn new(
        id: impl Into<String>,
        cell: impl Into<String>,
        verb: impl Into<String>,
        target: impl Into<String>,
        priority: u8,
        description: impl Into<String>,
        reason: impl Into<String>,
        suggested_command: impl Into<String>,
        source: impl Into<String>,
    ) -> Self {
        let now = chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string();
        Obligation {
            schema: "portfolio.obligation.v2".to_string(),
            id: id.into(),
            cell: cell.into(),
            kind: "CpmpFinding".to_string(),
            verb: verb.into(),
            target: target.into(),
            agent_pref: "claude".to_string(),
            execution: "llm".to_string(),
            priority,
            description: description.into(),
            created_at: now,
            reason: reason.into(),
            suggested_command: suggested_command.into(),
            source: source.into(),
        }
    }
}

// ── Write one obligation to the queue ────────────────────────────────────────

/// Write a single obligation JSON file to `queue_dir/<id>.json`.
///
/// Returns the path written.  Skips (returns the existing path) if a file
/// with that id already exists (deduplication by file name).
pub fn push_obligation(obligation: &Obligation, queue_dir: &Path) -> Result<PathBuf> {
    let filename = format!("{}.json", obligation.id);
    let dest = queue_dir.join(&filename);

    if dest.exists() {
        return Ok(dest);
    }

    std::fs::create_dir_all(queue_dir)?;
    let json = serde_json::to_string(obligation)?;
    std::fs::write(&dest, json)?;
    Ok(dest)
}

// ── Source: gaps ──────────────────────────────────────────────────────────────

/// Generate obligations from `cpmp capability gap` findings.
///
/// Each HIGH/MEDIUM co-occurrence gap becomes an `implement` obligation
/// on the target cell.
pub fn obligations_from_gaps() -> Vec<Obligation> {
    if !crate::mem::is_available() {
        return vec![];
    }

    let rules = get_co_occurrence_rules();
    if rules.is_empty() {
        return vec![];
    }

    let rules: Vec<(String, String, u64)> = rules
        .into_iter()
        .filter(|(_, _, count)| *count >= 200)
        .collect();
    if rules.is_empty() {
        return vec![];
    }

    let coverage = get_coverage_by_repo();
    if coverage.is_empty() {
        return vec![];
    }

    // key: (repo, missing_cap) → max_co_count
    let mut gap_map: std::collections::HashMap<(String, String), u64> =
        std::collections::HashMap::new();
    let mut gap_partners: std::collections::HashMap<(String, String), Vec<String>> =
        std::collections::HashMap::new();

    for (repo, caps) in &coverage {
        for (cap1, cap2, count) in &rules {
            let has1 = caps.contains(cap1);
            let has2 = caps.contains(cap2);
            if has1 && !has2 {
                let e = gap_map.entry((repo.clone(), cap2.clone())).or_insert(0);
                if *count > *e {
                    *e = *count;
                }
                gap_partners
                    .entry((repo.clone(), cap2.clone()))
                    .or_default()
                    .push(cap1.clone());
            }
            if has2 && !has1 {
                let e = gap_map.entry((repo.clone(), cap1.clone())).or_insert(0);
                if *count > *e {
                    *e = *count;
                }
                gap_partners
                    .entry((repo.clone(), cap1.clone()))
                    .or_default()
                    .push(cap2.clone());
            }
        }
    }

    let mut obligations = Vec::new();
    for ((repo, missing_cap), max_count) in &gap_map {
        let confidence = if *max_count >= 500 { "HIGH" } else { "MEDIUM" };
        let priority: u8 = if *max_count >= 500 { 20 } else { 40 };

        let partners = gap_partners
            .get(&(repo.clone(), missing_cap.clone()))
            .map(|v| {
                let mut s = v.clone();
                s.sort();
                s.dedup();
                s.join("+")
            })
            .unwrap_or_default();

        // Build a stable slug: only alphanumeric + hyphens
        let cap_slug = missing_cap
            .chars()
            .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect::<String>()
            .trim_matches('-')
            .to_string();
        let repo_slug = repo
            .chars()
            .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect::<String>()
            .trim_matches('-')
            .to_string();
        let id = format!("cpmp-gap-{}-{}-001", repo_slug, cap_slug);

        let reason = format!(
            "Capability gap: {} has {} but not {} ({} files at risk, {} confidence)",
            repo, partners, missing_cap, max_count, confidence
        );
        let suggested = format!(
            "cpmp computer discover /Users/sac/{} --out ~/.cpmp/portfolio/{} --groq",
            repo, repo
        );
        let description = format!(
            "CPMP gap finding: add {} capability to {}",
            missing_cap, repo
        );

        obligations.push(Obligation::new(
            id,
            repo.clone(),
            "implement",
            "capability",
            priority,
            description,
            reason,
            suggested,
            "cpmp:gaps",
        ));
    }

    obligations
}

// ── Source: conformance ───────────────────────────────────────────────────────

/// Generate obligations from declared DFLSS+TPS conformance violations.
///
/// Reads the default chain path.  Each violated cell produces an `analyze`
/// obligation at priority 30.
pub fn obligations_from_conformance() -> Vec<Obligation> {
    let chain_path = PathBuf::from(
        "/Users/sac/speckit-ralph/.portfolio/chain.json",
    );
    if !chain_path.exists() {
        return vec![];
    }

    let events = match crate::chain_mine::load_chain_events(&chain_path) {
        Ok(e) => e,
        Err(_) => return vec![],
    };

    let result = crate::chain_mine::check_declared_conformance(&events);
    if result.violations.is_empty() {
        return vec![];
    }

    // Deduplicate per (cell, rule_id) — one obligation per cell-rule pair.
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut obligations = Vec::new();

    for v in &result.violations {
        let dedup_key = format!("{}-rule{}", v.cell, v.rule_id);
        if !seen.insert(dedup_key) {
            continue;
        }

        let cell_slug = v
            .cell
            .chars()
            .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect::<String>()
            .trim_matches('-')
            .to_string();
        let id = format!(
            "cpmp-conformance-{}-rule{}-001",
            cell_slug, v.rule_id
        );

        let reason = format!(
            "DFLSS Rule {} violation in cell {} (tick {}): {}",
            v.rule_id, v.cell, v.tick_id, v.description
        );
        let suggested = "cpmp chain-mine /Users/sac/speckit-ralph/.portfolio/chain.json --check-declared".to_string();
        let description = format!(
            "CPMP conformance: fix DFLSS Rule {} violation in {}",
            v.rule_id, v.cell
        );

        obligations.push(Obligation::new(
            id,
            v.cell.clone(),
            "analyze",
            "conformance",
            30,
            description,
            reason,
            suggested,
            "cpmp:conformance",
        ));
    }

    obligations
}

// ── Source: recommend ─────────────────────────────────────────────────────────

/// Generate obligations from HIGH-priority `cpmp recommend` findings.
pub fn obligations_from_recommend() -> Vec<Obligation> {
    let recs = crate::recommend::collect_high_priority();
    let mut obligations = Vec::new();

    for rec in recs {
        // Build a stable id from the action string
        let slug: String = rec
            .action
            .chars()
            .map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
            .collect::<String>()
            .split('-')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let id = format!("cpmp-recommend-{}-001", &slug.chars().take(60).collect::<String>());

        // Extract cell name from action heuristically (first word after "Scan"/"Add" etc.)
        let cell = rec
            .action
            .split_whitespace()
            .find(|w| {
                // Skip common verbs and noise words
                !matches!(
                    *w,
                    "Add" | "Scan" | "Run" | "Cold-scan" | "Re-scan" | "fully" | "T1" | "T2"
                )
            })
            .unwrap_or("unknown")
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '-')
            .to_string();

        let description = format!("CPMP recommendation (HIGH): {}", rec.action);
        let reason = rec.why.join("; ");

        obligations.push(Obligation::new(
            id,
            cell,
            "implement",
            "recommendation",
            20,
            description,
            reason,
            rec.command,
            "cpmp:recommend",
        ));
    }

    obligations
}

// ── Shared graph helpers (mirrors recommend.rs internals) ─────────────────────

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
            let cap1 = row.get("cap1")?.clone();
            let cap2 = row.get("cap2")?.clone();
            let count = row
                .get("co_count")
                .and_then(|v| {
                    let s = v.split("^^").next().unwrap_or(v).trim_matches('"');
                    s.parse::<u64>().ok()
                })
                .unwrap_or(0);
            if cap1.is_empty() || cap2.is_empty() {
                return None;
            }
            Some((cap1, cap2, count))
        })
        .collect()
}

fn get_coverage_by_repo(
) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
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
        let file_uri = match row.get("file") {
            Some(f) => f.clone(),
            None => continue,
        };
        let cap = match row.get("cap") {
            Some(c) => c.clone(),
            None => continue,
        };
        if cap.is_empty() {
            continue;
        }

        let path = file_uri
            .trim_start_matches("file:///Users/sac/")
            .trim_start_matches("file://");
        let repo = path.split('/').next().unwrap_or("").to_string();
        if repo.is_empty() {
            continue;
        }

        coverage.entry(repo).or_default().insert(cap);
    }

    coverage
}
