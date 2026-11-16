//! Persistent graph-backed memory via the open-ontologies local build.
//!
//! The open-ontologies binary (~/open-ontologies, installed to ~/.local/bin/)
//! keeps a file-backed Oxigraph store at `~/.open-ontologies/oxigraph/`.
//! Every `cpmp computer discover` run loads its Turtle catalog into that store
//! so capabilities accumulate cross-session.  SPARQL queries then read the
//! full history without rescanning.
//!
//! CLI (noun-verb, v5.6.2+):
//!   open-ontologies ontology load  --path <TTL> [--data_dir DIR]
//!   open-ontologies ontology sparql --sparql_query <Q> [--data_dir DIR]
//!   open-ontologies ontology stats  [--data_dir DIR]
//!   open-ontologies ontology version --label <L> [--data_dir DIR]

use anyhow::Result;
use std::path::Path;
use std::process::Command;

/// Default data directory — mirrors open-ontologies default.
/// Note: tilde is expanded at runtime via `expand_data_dir()`.
pub const DATA_DIR: &str = "~/.open-ontologies";

/// Return the absolute default data directory, with `~` expanded to `$HOME`.
/// Use this instead of `DATA_DIR` when constructing subprocess arguments.
pub fn default_data_dir() -> String {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    format!("{}/.open-ontologies", home)
}

/// Expand a leading `~` in a data_dir path to the real HOME directory.
fn expand_data_dir(dir: &str) -> String {
    if dir.starts_with('~') {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        format!("{}{}", home, &dir[1..])
    } else {
        dir.to_string()
    }
}

// ── public API ───────────────────────────────────────────────────────────────

/// Load a Turtle file into the persistent open-ontologies graph store.
/// Returns the number of new triples loaded.
pub fn load_ttl(path: &Path, data_dir: Option<&str>) -> Result<usize> {
    let dir = data_dir.map(|d| expand_data_dir(d)).unwrap_or_else(default_data_dir);
    let out = Command::new("open-ontologies")
        .args(["ontology", "load",
               "--path", &path.to_string_lossy(),
               "--data_dir", &dir])
        .output()?;

    if out.status.success() {
        let json: serde_json::Value =
            serde_json::from_slice(&out.stdout).unwrap_or(serde_json::json!({}));
        Ok(json["triples_loaded"].as_u64().unwrap_or(0) as usize)
    } else {
        Err(anyhow::anyhow!(
            "open-ontologies ontology load failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Run a SPARQL SELECT query against the persistent graph store.
/// Returns rows as Vec<HashMap<varname, value>>.
///
/// Retries once after 200 ms if the result is empty — this handles the case
/// where a concurrent `open-ontologies` invocation holds the RocksDB exclusive
/// lock and the first attempt silently falls back to an empty in-memory store.
pub fn sparql(query: &str, data_dir: Option<&str>) -> Result<Vec<std::collections::HashMap<String, String>>> {
    let dir = data_dir.map(|d| expand_data_dir(d)).unwrap_or_else(default_data_dir);
    for attempt in 0..2u8 {
        let out = Command::new("open-ontologies")
            .args(["ontology", "sparql",
                   "--sparql_query", query,
                   "--data_dir", &dir])
            .output()?;

        if !out.status.success() {
            return Err(anyhow::anyhow!("SPARQL query failed"));
        }

        let json: serde_json::Value =
            serde_json::from_slice(&out.stdout)
                .unwrap_or(serde_json::json!({"results":{"bindings":[]}}));

        let rows = bindings(&json);
        // If we got results, or this is the second attempt, return what we have.
        if !rows.is_empty() || attempt == 1 {
            return Ok(rows);
        }
        // Empty result on first attempt — wait for any concurrent lock holder to finish.
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Ok(vec![])
}

/// Load a Turtle file and return `(loaded, net_new)` where `net_new` is the
/// count of triples that were genuinely novel to the store (Oxigraph deduplicates
/// by IRI, so a re-scan of the same repo yields 0 net-new on the second run).
pub fn load_ttl_with_delta(path: &Path, data_dir: Option<&str>) -> Result<(usize, usize)> {
    let dir = data_dir.map(|d| expand_data_dir(d)).unwrap_or_else(default_data_dir);
    let before = stats(Some(&dir))?
        .get("triples")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let loaded = load_ttl(path, Some(&dir))?;
    let after = stats(Some(&dir))?
        .get("triples")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as usize;
    let net_new = after.saturating_sub(before);
    Ok((loaded, net_new))
}

/// Return graph stats from the persistent store.
pub fn stats(data_dir: Option<&str>) -> Result<serde_json::Value> {
    let dir = data_dir.map(|d| expand_data_dir(d)).unwrap_or_else(default_data_dir);
    let out = Command::new("open-ontologies")
        .args(["ontology", "stats", "--data_dir", &dir])
        .output()?;
    Ok(serde_json::from_slice(&out.stdout)
        .unwrap_or(serde_json::json!({"error":"unavailable"})))
}

/// Save a named version snapshot.
pub fn version(label: &str, data_dir: Option<&str>) -> Result<()> {
    let dir = data_dir.map(|d| expand_data_dir(d)).unwrap_or_else(default_data_dir);
    Command::new("open-ontologies")
        .args(["ontology", "version", "--label", label, "--data_dir", &dir])
        .status()?;
    Ok(())
}

/// True if the `open-ontologies` binary is on PATH and responds.
pub fn is_available() -> bool {
    Command::new("open-ontologies")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

// ── canned SPARQL queries ────────────────────────────────────────────────────

/// List all capabilities with file count.
pub const Q_LIST_CAPABILITIES: &str = r#"
SELECT ?cap (COUNT(DISTINCT ?file) AS ?files)
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
}
GROUP BY ?cap
ORDER BY DESC(?files)
"#;

/// Find files implementing a named capability (case-insensitive contains).
pub fn q_find_capability(name: &str) -> String {
    format!(
        r#"SELECT ?file ?cap ?agent ?tool ?confidence ?description
WHERE {{
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    OPTIONAL {{ ?capNode <urn:cpmp:agentHint>     ?agent }}
    OPTIONAL {{ ?capNode <urn:cpmp:mcpTool>        ?tool }}
    OPTIONAL {{ ?capNode <urn:cpmp:confidence>     ?confidence }}
    OPTIONAL {{ ?capNode <http://purl.org/dc/terms/description> ?description }}
    FILTER(CONTAINS(LCASE(STR(?cap)), "{}"))
}}
ORDER BY ?file"#,
        name.to_ascii_lowercase()
    )
}

/// Routing manifest — all capability nodes with full agent/MCP/A2A metadata.
pub const Q_ROUTING_MANIFEST: &str = r#"
SELECT DISTINCT ?cap ?agent ?tool ?a2aVerb ?input ?output ?description
WHERE {
    ?capNode a <urn:cpmp:Capability> ;
             <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    OPTIONAL { ?capNode <urn:cpmp:agentHint>      ?agent }
    OPTIONAL { ?capNode <urn:cpmp:mcpTool>         ?tool }
    OPTIONAL { ?capNode <urn:cpmp:a2aVerb>         ?a2aVerb }
    OPTIONAL { ?capNode <urn:cpmp:requiredInput>   ?input }
    OPTIONAL { ?capNode <urn:cpmp:producedOutput>  ?output }
    OPTIONAL { ?capNode <http://purl.org/dc/terms/description> ?description }
}
ORDER BY ?agent ?cap
"#;

/// Agent load distribution — capabilities and invocation file counts per agent.
pub const Q_AGENT_LOAD: &str = r#"
SELECT ?agent (COUNT(DISTINCT ?cap) AS ?caps) (COUNT(?file) AS ?invocations)
WHERE {
    ?file <urn:cpmp:implementsCapability> ?capNode .
    ?capNode <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    OPTIONAL { ?capNode <urn:cpmp:agentHint> ?agent }
}
GROUP BY ?agent ORDER BY DESC(?invocations)
"#;

/// INFERRED vs LIVE classification ratio.
pub const Q_CLASSIFICATION_RATIO: &str = r#"
SELECT ?classification (COUNT(DISTINCT ?cap) AS ?n)
WHERE {
    ?capNode a <urn:cpmp:Capability> ;
             <http://www.w3.org/2004/02/skos/core#notation> ?classification .
}
GROUP BY ?classification
"#;

/// Find symbols that implement a named capability (via fuzzy name match in the graph).
pub fn q_capability_symbols(capability: &str) -> String {
    format!(
        r#"SELECT ?sym ?name ?kind ?file
WHERE {{
    <urn:cpmp:capability:{cap}> a <urn:cpmp:Capability> .
    ?sym <urn:cpmp:relatesTo> <urn:cpmp:capability:{cap}> ;
         <urn:cpmp:symbolName> ?name ;
         <urn:cpmp:symbolKind> ?kind .
    OPTIONAL {{ ?sym <http://purl.org/dc/terms/isPartOf> ?file }}
}}
ORDER BY ?kind ?name"#,
        cap = capability
    )
}

/// Top 10 most connected files by capability count.
pub const Q_TOP_FILES: &str = r#"
SELECT ?file (COUNT(DISTINCT ?cap) AS ?caps)
WHERE { ?file <urn:cpmp:implementsCapability> ?cap }
GROUP BY ?file ORDER BY DESC(?caps) LIMIT 10
"#;

/// Most recently detected capabilities (newest scan first).
/// Requires prov:generatedAtTime on each capability node (written by rdf::build_and_emit).
pub const Q_RECENT_CAPABILITIES: &str = r#"
SELECT ?cap ?ts (COUNT(DISTINCT ?file) AS ?files)
WHERE {
    ?capNode a <urn:cpmp:Capability> ;
             <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap ;
             <http://www.w3.org/ns/prov#generatedAtTime> ?ts .
    ?file <urn:cpmp:implementsCapability> ?capNode .
}
GROUP BY ?cap ?ts
ORDER BY DESC(?ts) LIMIT 20
"#;

// ── helpers ──────────────────────────────────────────────────────────────────

/// Extract binding rows from open-ontologies' custom SPARQL result format.
///
/// The format is `{"variables":[...], "results":[{"var": "<IRI>" | "\"lit\"" ...}]}`.
/// IRI values are wrapped in `<>`, literals in `""`.  This strips both so callers
/// get plain strings.
pub fn bindings(result: &serde_json::Value) -> Vec<std::collections::HashMap<String, String>> {
    // Support both open-ontologies custom format and SPARQL 1.1 JSON
    let rows = if result["results"].is_array() {
        // Custom format: {"results": [{var: "<IRI>"|'"lit"'}, ...]}
        result["results"].as_array().cloned().unwrap_or_default()
    } else {
        // SPARQL 1.1: {"results": {"bindings": [{var: {"type":..,"value":..}}, ...]}}
        return result["results"]["bindings"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|row| {
                row.as_object().cloned().unwrap_or_default().into_iter()
                    .map(|(k, v)| (k, v["value"].as_str().unwrap_or("").to_string()))
                    .collect()
            })
            .collect();
    };

    rows.into_iter()
        .map(|row| {
            row.as_object().cloned().unwrap_or_default().into_iter()
                .map(|(k, v)| {
                    let raw = v.as_str().unwrap_or("");
                    let clean = if raw.starts_with('<') && raw.ends_with('>') {
                        raw[1..raw.len() - 1].to_string()        // <IRI> → IRI
                    } else if raw.starts_with('"') {
                        // "literal" or "literal"@lang or "literal"^^<type>
                        let inner = &raw[1..];
                        let end = inner.find('"').unwrap_or(inner.len());
                        inner[..end].to_string()
                    } else {
                        raw.to_string()
                    };
                    (k, clean)
                })
                .collect()
        })
        .collect()
}
