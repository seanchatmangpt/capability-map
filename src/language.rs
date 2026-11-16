use std::path::Path;

/// Canonical extension → language name mapping, shared by scanner and capability detection.
pub fn detect_language(path: &Path) -> String {
    match path.extension().and_then(|e| e.to_str()) {
        Some("rs")   => "rust",
        Some("py")   => "python",
        Some("ts") | Some("tsx") => "typescript",
        Some("js") | Some("jsx") => "javascript",
        Some("toml") => "toml",
        Some("yaml") | Some("yml") => "yaml",
        Some("json") => "json",
        Some("md")   => "markdown",
        Some("sh")   => "shell",
        Some("sql")  => "sql",
        Some("ttl")  => "turtle",
        Some("nt")   => "ntriples",
        Some("sparql") => "sparql",
        Some("html") | Some("htm") => "html",
        Some("css")  => "css",
        Some("java") => "java",
        Some("go")   => "go",
        Some("rb")   => "ruby",
        Some("nq")   => "nquads",
        Some("jsonocel") | Some("jsonl") => "jsonl",
        Some("lock") => "lockfile",
        Some("txt")  => "text",
        _            => "binary",
    }
    .to_string()
}

/// Return language-specific capability keyword aliases for `detect_capabilities`.
/// Rust and other statically-typed languages already rely on the primary keyword list,
/// so they return an empty slice here.
pub fn language_keywords(language: &str) -> &'static [&'static str] {
    match language {
        "python" => &[
            "receipt", "blake3", "conformance", "sparql", "admission",
            "obligation", "ontology", "provenance", "genesis", "refusal",
            "capability",
        ],
        "yaml" | "toml" => &["receipt", "obligation", "conformance", "capability"],
        "markdown" => &[
            "Receipt", "BLAKE3", "SPARQL", "Conformance", "Ontology",
            "Admission", "Obligation", "Capability",
        ],
        "shell" => &["receipt", "blake3", "capability", "obligation"],
        _ => &[],
    }
}
