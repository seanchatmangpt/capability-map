//! Natural language semantic search over the capability graph (powered by Groq).
//!
//! `cpmp search "cryptographic integrity and provenance"` fans out over all known
//! capabilities (from graph store → static taxonomy fallback), calls the Groq
//! chat completion API to rank by relevance, and prints a scored results table.
//!
//! When `GROQ_API_KEY` is absent the function falls back to keyword substring
//! matching so the command always produces useful output.

use std::process::Command;

/// One ranked result from either Groq or the keyword fallback.
#[derive(Debug)]
struct SearchResult {
    capability:  String,
    agent:       String,
    confidence:  f64,   // 0.0–1.0
    reason:      String,
    #[allow(dead_code)]
    source:      Source,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Source {
    Groq,
    Keyword,
}

// ── public entry point ────────────────────────────────────────────────────────

/// Run a natural-language semantic search over the capability graph.
///
/// * `query`  — free-text query
/// * `limit`  — max results to return
/// * `files`  — if true, print the top 3 source files for each result
pub fn semantic_search(query: &str, limit: usize, files: bool) -> anyhow::Result<()> {
    // 1. Build capability context from graph store (or taxonomy fallback).
    let caps = build_capability_context();

    if caps.is_empty() {
        anyhow::bail!(
            "No capabilities found. Run: cpmp computer discover <path> --out .cpmp"
        );
    }

    // 2. Rank via Groq or keyword fallback.
    let key = std::env::var("GROQ_API_KEY").unwrap_or_default();
    let (results, source_label) = if key.is_empty() {
        (keyword_rank(query, &caps, limit), "keyword fallback — set GROQ_API_KEY for semantic search")
    } else {
        match groq_rank(query, &caps, &key, limit) {
            Ok(r) => (r, "Groq semantic match — openai/gpt-oss-20b"),
            Err(e) => {
                eprintln!("[cpmp search] Groq unavailable ({}), falling back to keyword match", e);
                (keyword_rank(query, &caps, limit), "keyword fallback — Groq error")
            }
        }
    };

    // 3. Render output.
    println!("\n# Search: {:?}", query);
    println!("({})\n", source_label);

    if results.is_empty() {
        println!("No matches found for {:?}.", query);
        return Ok(());
    }

    // Header
    println!("{:<4}  {:<22}  {:<12}  {:<10}  {}",
        "RANK", "CAPABILITY", "AGENT", "CONFIDENCE", "REASON");
    println!("{}", "─".repeat(84));

    for (i, r) in results.iter().enumerate() {
        let conf_pct = format!("{:.0}%", r.confidence * 100.0);
        let reason_short: String = r.reason.chars().take(40).collect();
        println!("{:>4}  {:<22}  {:<12}  {:>10}  {}",
            i + 1,
            r.capability,
            r.agent,
            conf_pct,
            reason_short,
        );

        // Optional: show top 3 files per capability
        if files {
            let query_str = crate::mem::q_find_capability(&r.capability);
            if let Ok(rows) = crate::mem::sparql(&query_str, None) {
                let file_rows: Vec<_> = rows.iter()
                    .filter_map(|row| row.get("file").cloned())
                    .map(|f| {
                        let stripped = f.trim_start_matches("file://").to_string();
                        // Show last two path components for readability
                        let parts: Vec<&str> = stripped.rsplitn(3, '/').collect();
                        if parts.len() >= 2 {
                            format!("  …/{}/{}", parts[1], parts[0])
                        } else {
                            format!("  {}", stripped)
                        }
                    })
                    .take(3)
                    .collect();
                for f in file_rows {
                    println!("        {}", f);
                }
            }
        }
    }

    println!("\n{} result(s)", results.len());
    Ok(())
}

// ── capability context builder ────────────────────────────────────────────────

/// A flat representation of one capability for ranking purposes.
#[derive(Debug, Clone)]
struct CapEntry {
    name:        String,
    agent:       String,
    description: String,
}

/// Query the graph store for all capabilities; fall back to the static taxonomy.
fn build_capability_context() -> Vec<CapEntry> {
    // Try graph store first (richer data, includes runtime-inferred entries).
    let sparql = r#"SELECT DISTINCT ?cap ?agent ?description
WHERE {
    ?capNode a <urn:cpmp:Capability> ;
             <http://www.w3.org/2004/02/skos/core#prefLabel> ?cap .
    OPTIONAL { ?capNode <urn:cpmp:agentHint> ?agent }
    OPTIONAL { ?capNode <http://purl.org/dc/terms/description> ?description }
}
ORDER BY ?cap"#;

    if let Ok(rows) = crate::mem::sparql(sparql, None) {
        if !rows.is_empty() {
            let entries: Vec<CapEntry> = rows.iter().map(|row| CapEntry {
                name:        row.get("cap").cloned().unwrap_or_default(),
                agent:       row.get("agent").cloned().unwrap_or_else(|| "—".into()),
                description: row.get("description").cloned().unwrap_or_default(),
            }).filter(|e| !e.name.is_empty()).collect();
            if !entries.is_empty() {
                return entries;
            }
        }
    }

    // Static taxonomy fallback — always non-empty.
    crate::rdf::CAPABILITY_TAXONOMY.iter().map(|h| CapEntry {
        name:        h.name.to_string(),
        agent:       h.agent_hint.to_string(),
        description: h.description.to_string(),
    }).collect()
}

// ── Groq ranker ───────────────────────────────────────────────────────────────

fn groq_rank(
    query:  &str,
    caps:   &[CapEntry],
    key:    &str,
    limit:  usize,
) -> anyhow::Result<Vec<SearchResult>> {
    let model = std::env::var("CPMP_GROQ_MODEL")
        .unwrap_or_else(|_| "openai/gpt-oss-20b".to_string());

    // Build capability lines for the prompt.
    let cap_lines: String = caps.iter().map(|c| {
        if c.description.is_empty() {
            format!("{}: [no description] [agent: {}]", c.name, c.agent)
        } else {
            format!("{}: {} [agent: {}]", c.name, c.description, c.agent)
        }
    }).collect::<Vec<_>>().join("\n");

    let prompt = format!(
        "You are a code capability search engine. Given a natural language query \
        and a list of capabilities with descriptions, rank the top {limit} most \
        relevant capabilities.\n\n\
        Query: \"{query}\"\n\n\
        Capabilities:\n{cap_lines}\n\n\
        Return ONLY a JSON array of objects, ordered by relevance (highest first):\n\
        [{{\"capability\": \"Receipt\", \"confidence\": 0.95, \"reason\": \"one-line reason\"}}, ...]\n\n\
        Include only capabilities with confidence > 0.1. Return at most {limit} entries."
    );

    let body = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": prompt}],
        "max_tokens": 512,
        "temperature": 0.1
    });

    let body_str = body.to_string();

    let output = Command::new("curl")
        .args([
            "-sS", "--max-time", "30",
            "-X", "POST",
            "https://api.groq.com/openai/v1/chat/completions",
            "-H", "Content-Type: application/json",
            "-H", &format!("Authorization: Bearer {}", key),
            "-d", &body_str,
        ])
        .output()?;

    if !output.status.success() {
        return Err(anyhow::anyhow!(
            "curl failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    let json: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|e| anyhow::anyhow!("JSON parse error: {e}"))?;

    // Check for API-level errors.
    if let Some(err) = json.get("error") {
        return Err(anyhow::anyhow!("Groq API error: {}", err));
    }

    let text = json["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .trim();

    // Extract the JSON array (Groq may wrap it in markdown fences).
    let start = text.find('[').unwrap_or(0);
    let end   = text.rfind(']').map(|i| i + 1).unwrap_or(text.len());
    let arr_str = &text[start..end];

    let raw: Vec<serde_json::Value> = serde_json::from_str(arr_str)
        .map_err(|e| anyhow::anyhow!("Could not parse Groq result array: {e}\nRaw: {arr_str}"))?;

    // Build a quick lookup: cap name → agent.
    let agent_map: std::collections::HashMap<String, String> = caps.iter()
        .map(|c| (c.name.to_ascii_lowercase(), c.agent.clone()))
        .collect();

    let results: Vec<SearchResult> = raw.into_iter()
        .filter_map(|item| {
            let cap_name = item["capability"].as_str()?.to_string();
            let confidence = item["confidence"].as_f64().unwrap_or(0.0);
            let reason = item["reason"].as_str().unwrap_or("").to_string();
            let agent = agent_map
                .get(&cap_name.to_ascii_lowercase())
                .cloned()
                .unwrap_or_else(|| "groq".to_string());
            Some(SearchResult {
                capability: cap_name,
                agent,
                confidence,
                reason,
                source: Source::Groq,
            })
        })
        .take(limit)
        .collect();

    Ok(results)
}

// ── keyword fallback ranker ───────────────────────────────────────────────────

/// Score each capability by how many query words appear in name + description.
fn keyword_rank(query: &str, caps: &[CapEntry], limit: usize) -> Vec<SearchResult> {
    const STOP: &[&str] = &[
        "and", "or", "the", "a", "an", "in", "of", "to", "for",
        "with", "via", "by", "on", "at", "is", "are", "be",
    ];
    let words: Vec<String> = query
        .split_whitespace()
        .map(|w| w.to_ascii_lowercase()
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_string())
        .filter(|w| w.len() > 2 && !STOP.contains(&w.as_str()))
        .collect();

    if words.is_empty() {
        return vec![];
    }

    let mut scored: Vec<(f64, &CapEntry)> = caps.iter().filter_map(|c| {
        let haystack = format!(
            "{} {}",
            c.name.to_ascii_lowercase(),
            c.description.to_ascii_lowercase()
        );
        let hits: usize = words.iter()
            .filter(|w| haystack.contains(w.as_str()))
            .count();
        if hits == 0 {
            return None;
        }
        // Normalize: fraction of query words matched, boosted for name hits.
        let name_lower = c.name.to_ascii_lowercase();
        let name_hits: usize = words.iter()
            .filter(|w| name_lower.contains(w.as_str()))
            .count();
        let score = (hits as f64 / words.len() as f64) * 0.7
            + (name_hits as f64 / words.len() as f64) * 0.3;
        Some((score, c))
    }).collect();

    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    scored.into_iter()
        .take(limit)
        .map(|(score, c)| {
            let matched: Vec<&str> = words.iter()
                .filter(|w| {
                    let hay = format!("{} {}", c.name.to_ascii_lowercase(), c.description.to_ascii_lowercase());
                    hay.contains(w.as_str())
                })
                .map(|w| w.as_str())
                .collect();
            SearchResult {
                capability: c.name.clone(),
                agent:      c.agent.clone(),
                confidence: score,
                reason:     format!("keyword match on: {}", matched.join(", ")),
                source:     Source::Keyword,
            }
        })
        .collect()
}
