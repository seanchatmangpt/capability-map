use crate::models::DetectedCapability;
use crate::language::language_keywords;
use regex::Regex;
use std::path::Path;

pub fn detect_capabilities(path: &Path, content: &str, language: &str, extra_keywords: &[String]) -> Vec<DetectedCapability> {
    let mut caps = Vec::new();
    let mut keywords = vec![
        "Genesis".to_string(), "Construct8".to_string(), "Pair2".to_string(),
        "Receipt".to_string(), "BLAKE3".to_string(), "OpenOntologies".to_string(),
        "Refusal".to_string(), "Admission".to_string(), "Conformance".to_string(),
        "Ontology".to_string(), "SPARQL".to_string(), "Provenance".to_string(),
        "Capability".to_string(), "Obligation".to_string(),
    ];
    // Language-specific aliases — e.g. Python uses snake_case function names,
    // YAML/TOML use lowercase keys, Markdown uses title-case headings.
    for kw in language_keywords(language) {
        keywords.push(kw.to_string());
    }
    keywords.extend_from_slice(extra_keywords);
    keywords.dedup();

    for kw in keywords {
        let pattern = format!(r"(?i)\b{}\b", regex::escape(&kw));
        if let Ok(re) = Regex::new(&pattern) {
            if let Some(mat) = re.find(content) {
                let line_no = content[..mat.start()].chars().filter(|&c| c == '\n').count() + 1;
                let line = content.lines().nth(line_no.saturating_sub(1)).unwrap_or("").trim();
                caps.push(DetectedCapability {
                    file_path: path.to_string_lossy().to_string(),
                    capability: kw.to_string(),
                    matched_term: mat.as_str().to_string(),
                    snippet: line.chars().take(120).collect(),
                    classification: "LIVE".to_string(),
                    evidence_type: "keyword_regex".to_string(),
                    confidence: 0.85,
                });
            }
        }
    }
    caps
}

/// Augment a scan's capability list with Groq semantic classification.
/// Calls `openai/gpt-oss-20b` via the Groq API (env: GROQ_API_KEY).
/// Falls back silently if the key is absent or curl fails.
pub fn groq_augment(
    existing: &[DetectedCapability],
    root_summary: &str,
) -> Vec<DetectedCapability> {
    let key = match std::env::var("GROQ_API_KEY") {
        Ok(k) if !k.is_empty() => k,
        _ => return vec![],
    };

    let model = std::env::var("CPMP_GROQ_MODEL")
        .unwrap_or_else(|_| "openai/gpt-oss-20b".to_string());

    let existing_names: Vec<&str> = existing.iter().map(|c| c.capability.as_str()).collect();
    let existing_list = existing_names.join(", ");

    let prompt = format!(
        "You are a code capability analyst. Given this project summary:\n\n{}\n\n\
        The keyword scanner already found these capabilities: {}\n\n\
        Identify up to 10 additional semantic capabilities NOT in that list \
        (e.g. 'RDF_GRAPH_STORE', 'PROCESS_MINING', 'ADMISSION_GATE', \
        'CRYPTOGRAPHIC_RECEIPT', 'OBLIGATION_QUEUE', 'SEMANTIC_LOWERING', \
        'POWL_WORKFLOW', 'OCEL_EVENT_LOG', 'SHACL_VALIDATION', 'MCP_SERVER').\n\n\
        Reply with ONLY a JSON array of strings. Example: [\"CAPABILITY_A\", \"CAPABILITY_B\"]",
        root_summary, existing_list
    );

    let body = serde_json::json!({
        "model": model,
        "messages": [{"role": "user", "content": prompt}],
        "max_tokens": 512,
        "temperature": 0.2
    });

    let body_str = body.to_string();

    let output = std::process::Command::new("curl")
        .args([
            "-sS", "--max-time", "30",
            "-X", "POST",
            "https://api.groq.com/openai/v1/chat/completions",
            "-H", "Content-Type: application/json",
            "-H", &format!("Authorization: Bearer {}", key),
            "-d", &body_str,
        ])
        .output();

    let response = match output {
        Ok(o) if o.status.success() => o.stdout,
        _ => return vec![],
    };

    let json: serde_json::Value = match serde_json::from_slice(&response) {
        Ok(v) => v,
        Err(_) => return vec![],
    };

    let text = json["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .trim();

    let start = text.find('[').unwrap_or(0);
    let end = text.rfind(']').map(|i| i + 1).unwrap_or(text.len());
    let arr_str = &text[start..end];

    let names: Vec<String> = match serde_json::from_str(arr_str) {
        Ok(v) => v,
        Err(_) => return vec![],
    };

    // Groq-inferred capabilities have no single source file.
    // Use the catalog node IRI so rdf.rs can emit a valid triple.
    // Subject: urn:cpmp:project:local (the DOAP project node always present in every catalog)
    names
        .into_iter()
        .filter(|n| !existing_names.contains(&n.as_str()))
        .map(|name| DetectedCapability {
            file_path: "urn:cpmp:project:local".to_string(),
            capability: name.clone(),
            matched_term: name,
            snippet: String::new(),
            classification: "INFERRED".to_string(),
            evidence_type: "groq_llm".to_string(),
            confidence: 0.70,
        })
        .collect()
}
