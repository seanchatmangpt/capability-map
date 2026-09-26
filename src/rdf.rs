use crate::models::{DetectedCapability, FileEntry, ScanReceipt, Symbol};
use anyhow::{Context, Result};
use oxigraph::io::RdfFormat;
use oxigraph::model::*;
use oxigraph::store::Store;
use std::path::Path;

// Public vocabulary namespaces
const PROV:    &str = "http://www.w3.org/ns/prov#";
const DCAT:    &str = "http://www.w3.org/ns/dcat#";
const DOAP:    &str = "http://usefulinc.com/ns/doap#";
const SPDX:    &str = "http://spdx.org/rdf/terms#";
const SKOS:    &str = "http://www.w3.org/2004/02/skos/core#";
const DCTERMS: &str = "http://purl.org/dc/terms/";
const RDF_NS:  &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const XSD:     &str = "http://www.w3.org/2001/XMLSchema#";

// cpmp private namespace — routing metadata for alphastar/mustar/MCP/A2A
const CPMP: &str = "urn:cpmp:";

// ─── capability routing taxonomy ─────────────────────────────────────────────
//
// Each entry tells alphastar / mustar / MCP / A2A callers:
//  • which agent to invoke (agentHint)
//  • which open-ontologies MCP tool handles it (mcpTool)
//  • the A2A protocol verb (a2aVerb)
//  • what input is required and what output is produced

pub struct CapabilityHint {
    pub name:            &'static str,
    pub description:     &'static str,
    pub agent_hint:      &'static str,  // "alphastar" | "mustar" | "groq" | "human"
    pub mcp_tool:        &'static str,  // open-ontologies MCP tool name
    pub a2a_verb:        &'static str,  // A2A protocol verb
    pub required_input:  &'static str,
    pub produced_output: &'static str,
}

pub static CAPABILITY_TAXONOMY: &[CapabilityHint] = &[
    CapabilityHint {
        name:            "Receipt",
        description:     "BLAKE3 cryptographic receipt — provenance chain entry linking artifact to scan activity.",
        agent_hint:      "groq",
        mcp_tool:        "onto_verify_receipt",
        a2a_verb:        "verify",
        required_input:  "receipt TOML file path",
        produced_output: "verification pass/fail with root_hash",
    },
    CapabilityHint {
        name:            "BLAKE3",
        description:     "BLAKE3 hash algorithm used for file integrity and receipt chaining.",
        agent_hint:      "groq",
        mcp_tool:        "onto_verify_receipt",
        a2a_verb:        "hash",
        required_input:  "file bytes",
        produced_output: "64-char hex digest",
    },
    CapabilityHint {
        name:            "OpenOntologies",
        description:     "Integration point with the open-ontologies RDF graph store and MCP server.",
        agent_hint:      "alphastar",
        mcp_tool:        "onto_load",
        a2a_verb:        "load",
        required_input:  "Turtle or N-Triples file path",
        produced_output: "triples_loaded count in persistent store",
    },
    CapabilityHint {
        name:            "SPARQL",
        description:     "SPARQL 1.1 SELECT/UPDATE query over the persistent Oxigraph graph store.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_sparql",
        a2a_verb:        "query",
        required_input:  "SPARQL SELECT string + optional data_dir",
        produced_output: "SPARQL 1.1 JSON result set",
    },
    CapabilityHint {
        name:            "Ontology",
        description:     "OWL/RDF ontology management: load, validate, reason, version, SHACL check.",
        agent_hint:      "alphastar",
        mcp_tool:        "onto_validate",
        a2a_verb:        "validate",
        required_input:  "Turtle/OWL file",
        produced_output: "validation report JSON",
    },
    CapabilityHint {
        name:            "Admission",
        description:     "Admission gate: SHACL + POWL conformance check before artifact enters the graph.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_mustar_solve",
        a2a_verb:        "admit",
        required_input:  "catalog Turtle + SHACL shapes",
        produced_output: "admission verdict + fitness score",
    },
    CapabilityHint {
        name:            "Conformance",
        description:     "Process conformance replay — verifies event log matches declared POWL model.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_mustar_solve",
        a2a_verb:        "replay",
        required_input:  "OCEL event log + POWL model",
        produced_output: "fitness/precision/generalization/simplicity metrics",
    },
    CapabilityHint {
        name:            "Provenance",
        description:     "PROV-O provenance tracking — links artifacts to their generating activities.",
        agent_hint:      "alphastar",
        mcp_tool:        "onto_load",
        a2a_verb:        "trace",
        required_input:  "artifact IRI",
        produced_output: "provenance chain as RDF subgraph",
    },
    CapabilityHint {
        name:            "Capability",
        description:     "Capability detection and routing — maps code patterns to agent/MCP/A2A handlers.",
        agent_hint:      "groq",
        mcp_tool:        "onto_sparql",
        a2a_verb:        "discover",
        required_input:  "file path or SPARQL query",
        produced_output: "capability list with routing metadata",
    },
    CapabilityHint {
        name:            "Obligation",
        description:     "Portfolio obligation queue — pending work items with verb/target/scope.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_plan_workflow",
        a2a_verb:        "dispatch",
        required_input:  "obligation YAML",
        produced_output: "receipt JSON on completion",
    },
    CapabilityHint {
        name:            "Genesis",
        description:     "Genesis construction — initial artifact materialization from ontology seeds.",
        agent_hint:      "alphastar",
        mcp_tool:        "onto_alphastar_solve",
        a2a_verb:        "construct",
        required_input:  "domain + constraints",
        produced_output: "validated artifact with BLAKE3 receipt",
    },
    CapabilityHint {
        name:            "Refusal",
        description:     "Hard refusal gate — blocks non-conforming artifacts before they enter the store.",
        agent_hint:      "human",
        mcp_tool:        "onto_shacl",
        a2a_verb:        "refuse",
        required_input:  "artifact + violation details",
        produced_output: "refusal receipt with reason",
    },
    CapabilityHint {
        name:            "Construct8",
        description:     "Construct8 manufacturing stage — 8-step artifact construction protocol.",
        agent_hint:      "alphastar",
        mcp_tool:        "onto_alphastar_solve",
        a2a_verb:        "construct",
        required_input:  "stage inputs + domain ontology",
        produced_output: "manufactured artifact + stage receipts",
    },
    CapabilityHint {
        name:            "Pair2",
        description:     "Pair2 dual-agent pattern — two agents cross-validate a manufactured artifact.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_mustar_solve",
        a2a_verb:        "verify",
        required_input:  "artifact + primary agent receipt",
        produced_output: "cross-validation verdict",
    },
    // ── Groq-inferred architectural capabilities ──────────────────────────────
    // These were discovered by Groq semantic inference across portfolio scans.
    // Adding them to the taxonomy closes the Jidoka violations and gives them
    // proper agent routing for alphastar/mustar/MCP/A2A callers.
    CapabilityHint {
        name:            "RDF_GRAPH_STORE",
        description:     "Persistent RDF triple store queryable via SPARQL — the cross-session capability memory substrate.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_sparql",
        a2a_verb:        "query",
        required_input:  "SPARQL SELECT string",
        produced_output: "SPARQL 1.1 JSON bindings from Oxigraph",
    },
    CapabilityHint {
        name:            "PROCESS_MINING",
        description:     "OCEL event log discovery and conformance checking via pm4py and POWL models.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_mustar_solve",
        a2a_verb:        "discover",
        required_input:  "OCEL 2.0 JSON event log",
        produced_output: "POWL model + fitness/precision/generalization/simplicity metrics",
    },
    CapabilityHint {
        name:            "ADMISSION_GATE",
        description:     "Runtime admission control: SHACL + POWL conformance check before an artifact enters the graph.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_mustar_solve",
        a2a_verb:        "admit",
        required_input:  "artifact IRI + SHACL shapes",
        produced_output: "admission verdict + fitness score",
    },
    CapabilityHint {
        name:            "CRYPTOGRAPHIC_RECEIPT",
        description:     "BLAKE3-signed receipt protocol linking artifact to scan activity in an append-only chain.",
        agent_hint:      "groq",
        mcp_tool:        "onto_verify_receipt",
        a2a_verb:        "verify",
        required_input:  "receipt TOML + artifact bytes",
        produced_output: "verified chain entry with BLAKE3 root hash",
    },
    CapabilityHint {
        name:            "OBLIGATION_QUEUE",
        description:     "Structured obligation queue with lifecycle states (pending/in-flight/done/blocked/needs-human).",
        agent_hint:      "mustar",
        mcp_tool:        "onto_plan_workflow",
        a2a_verb:        "dispatch",
        required_input:  "obligation YAML with verb/target/scope",
        produced_output: "receipt JSON on completion or andon on failure",
    },
    CapabilityHint {
        name:            "SEMANTIC_LOWERING",
        description:     "Ontology-to-code generation: lowers high-level semantic specs into typed artifacts via Tera templates.",
        agent_hint:      "alphastar",
        mcp_tool:        "onto_alphastar_solve",
        a2a_verb:        "lower",
        required_input:  "domain ontology + target schema (Zod, TypeScript, Supabase)",
        produced_output: "generated code artifact with provenance receipt",
    },
    CapabilityHint {
        name:            "POWL_WORKFLOW",
        description:     "POWL (Partially Ordered Workflow Language) process model construction and replay.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_mustar_solve",
        a2a_verb:        "construct",
        required_input:  "process description (natural language or OCEL log)",
        produced_output: "POWL model JSON with SEQ/PAR/XOR operators",
    },
    CapabilityHint {
        name:            "OCEL_EVENT_LOG",
        description:     "Object-centric event log (OCEL 2.0) as a first-class artifact for process mining.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_mustar_solve",
        a2a_verb:        "log",
        required_input:  "case_id + activity + timestamp + object references",
        produced_output: "OCEL 2.0 JSON file consumable by pm4py",
    },
    CapabilityHint {
        name:            "SHACL_VALIDATION",
        description:     "Runtime SHACL shape enforcement — validates RDF graphs against declared shapes before admission.",
        agent_hint:      "alphastar",
        mcp_tool:        "onto_shacl",
        a2a_verb:        "validate",
        required_input:  "RDF graph + SHACL shapes Turtle file",
        produced_output: "validation report with violation details",
    },
    CapabilityHint {
        name:            "MCP_SERVER",
        description:     "Model Context Protocol server exposing tools over stdio/HTTP for Claude and agent callers.",
        agent_hint:      "groq",
        mcp_tool:        "onto_sparql",
        a2a_verb:        "serve",
        required_input:  "JSON-RPC 2.0 tools/call request",
        produced_output: "tool result JSON per MCP protocol spec",
    },
    // ── General engineering capabilities (broad Groq inference) ──────────────
    CapabilityHint {
        name:            "ASYNC_PROCESSING",
        description:     "Async/concurrent execution pattern — tokio tasks, futures, or parallel agent dispatch.",
        agent_hint:      "groq",
        mcp_tool:        "onto_sparql",
        a2a_verb:        "execute",
        required_input:  "async task description",
        produced_output: "completion receipt with timing",
    },
    CapabilityHint {
        name:            "AUTHENTICATION",
        description:     "Auth gate — API key verification, OAuth, Ed25519 signature checks. Human-gated for security.",
        agent_hint:      "human",
        mcp_tool:        "onto_shacl",
        a2a_verb:        "authenticate",
        required_input:  "credential material",
        produced_output: "auth verdict — never logged verbatim",
    },
    CapabilityHint {
        name:            "VALIDATION",
        description:     "Input/schema validation — SHACL, JSON Schema, Zod, or custom rules.",
        agent_hint:      "mustar",
        mcp_tool:        "onto_shacl",
        a2a_verb:        "validate",
        required_input:  "data + schema",
        produced_output: "pass/fail with violation details",
    },
    CapabilityHint {
        name:            "HTTP_CLIENT",
        description:     "Outbound HTTP calls — Groq API, open-ontologies endpoints, external data sources.",
        agent_hint:      "groq",
        mcp_tool:        "onto_sparql",
        a2a_verb:        "fetch",
        required_input:  "URL + headers + body",
        produced_output: "response JSON",
    },
    CapabilityHint {
        name:            "DATABASE_CONNECTION",
        description:     "SQLite or Postgres connection management for catalog and state persistence.",
        agent_hint:      "groq",
        mcp_tool:        "onto_sparql",
        a2a_verb:        "connect",
        required_input:  "connection string or file path",
        produced_output: "open connection handle",
    },
    CapabilityHint {
        name:            "JSON_SERIALIZATION",
        description:     "Serde JSON serialization/deserialization of domain models.",
        agent_hint:      "groq",
        mcp_tool:        "onto_sparql",
        a2a_verb:        "serialize",
        required_input:  "Rust struct or Python dict",
        produced_output: "JSON string",
    },
];

// ─── helpers ─────────────────────────────────────────────────────────────────

fn gate_iri(iri: &str) -> Result<NamedNode> {
    NamedNode::new(iri)
        .map_err(|e| anyhow::anyhow!("Gate[IRI]: invalid IRI `{iri}`: {e}"))
}

/// Build a file:// IRI from a filesystem path, percent-encoding chars that
/// are invalid in IRIs (spaces, brackets, etc.) per RFC 3986.
fn file_iri(path: &str) -> String {
    // Only encode chars that IRIs forbid: space and a small set of delimiters.
    // Preserve forward slashes, colons, dots, hyphens, underscores — all legal.
    let encoded: String = path.chars().map(|c| match c {
        ' '  => "%20".to_string(),
        '"'  => "%22".to_string(),
        '<'  => "%3C".to_string(),
        '>'  => "%3E".to_string(),
        '{'  => "%7B".to_string(),
        '}'  => "%7D".to_string(),
        '['  => "%5B".to_string(),  // Next.js dynamic routes e.g. [slug]
        ']'  => "%5D".to_string(),
        '('  => "%28".to_string(),  // Next.js route groups e.g. (app)
        ')'  => "%29".to_string(),
        '|'  => "%7C".to_string(),
        '\\' => "%5C".to_string(),
        '^'  => "%5E".to_string(),
        '`'  => "%60".to_string(),
        _    => c.to_string(),
    }).collect();
    format!("file://{encoded}")
}

fn n(iri: &str) -> NamedNode {
    NamedNode::new(iri).expect("hard-coded IRI must be valid")
}


// ─── public entry point ──────────────────────────────────────────────────────

/// Public slugify — used by capability audit and any other callers outside this module.
/// Converts a capability name to a URN-safe slug: lowercase, non-alnum → `_`.
pub fn slug(s: &str) -> String {
    slugify(s)
}

/// Slugify a string for use in a URN: lowercase, spaces/non-alnum → `_`.
fn slugify(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect()
}

/// Build an in-memory RDF graph and serialise to Turtle, N-Quads, and SHACL
/// shapes under `out_dir`.
pub fn build_and_emit(
    files: &[FileEntry],
    symbols: &[Symbol],
    capabilities: &[DetectedCapability],
    receipt: &ScanReceipt,
    out_dir: &Path,
) -> Result<()> {
    let store = Store::new().context("creating oxigraph store")?;

    let rdf_type  = n(&format!("{RDF_NS}type"));
    let xsd_dt    = n(&format!("{XSD}dateTime"));
    let xsd_int   = n(&format!("{XSD}integer"));

    // ── Catalog (DCAT) ────────────────────────────────────────────────────────
    let catalog = gate_iri(&format!("urn:cpmp:catalog:{}", receipt.id))?;
    insert_triple(&store, &catalog, &rdf_type, &n(&format!("{DCAT}Catalog")))?;
    insert_lit(&store, &catalog, &n(&format!("{DCTERMS}identifier")), &receipt.id, None)?;
    insert_lit(&store, &catalog, &n(&format!("{DCTERMS}issued")), &receipt.timestamp, Some(&xsd_dt))?;

    // ── Scan Activity (PROV-O) ────────────────────────────────────────────────
    let scan_node = gate_iri(&format!("urn:cpmp:scan:{}", receipt.id))?;
    insert_triple(&store, &scan_node, &rdf_type, &n(&format!("{PROV}Activity")))?;
    insert_lit(&store, &scan_node, &n(&format!("{PROV}startedAtTime")), &receipt.timestamp, Some(&xsd_dt))?;
    insert_lit(&store, &scan_node, &n(&format!("{DCTERMS}description")), "cpmp filesystem scan", None)?;

    // Catalog was generated by scan
    insert_triple(&store, &catalog, &n(&format!("{PROV}wasGeneratedBy")), &scan_node)?;

    // ── DOAP Project ──────────────────────────────────────────────────────────
    let project = n("urn:cpmp:project:local");
    insert_triple(&store, &project, &rdf_type, &n(&format!("{DOAP}Project")))?;
    insert_triple(&store, &catalog, &n(&format!("{DCAT}dataset")), &project)?;

    // ── Files (SPDX) ─────────────────────────────────────────────────────────
    for file in files {
        let path_str  = file.path.to_string_lossy();
        let file_node = gate_iri(&file_iri(&path_str))?;

        insert_triple(&store, &file_node, &rdf_type, &n(&format!("{SPDX}File")))?;
        insert_triple(&store, &file_node, &n(&format!("{PROV}wasGeneratedBy")), &scan_node)?;
        insert_lit(&store, &file_node, &n(&format!("{DCTERMS}format")), &file.language, None)?;
        insert_lit(&store, &file_node, &n(&format!("{SPDX}fileSize")), &file.size.to_string(), Some(&xsd_int))?;
        insert_triple(&store, &catalog, &n(&format!("{DCAT}distribution")), &file_node)?;

        // SPDX Checksum (BLAKE3)
        let cs_node = gate_iri(&format!("urn:cpmp:checksum:{}", file.hash))?;
        insert_triple(&store, &cs_node, &rdf_type, &n(&format!("{SPDX}Checksum")))?;
        insert_triple(&store, &cs_node, &n(&format!("{SPDX}algorithm")), &n("http://spdx.org/rdf/terms#checksumAlgorithm_blake3"))?;
        insert_lit(&store, &cs_node, &n(&format!("{SPDX}checksumValue")), &file.hash, None)?;
        insert_triple(&store, &file_node, &n(&format!("{SPDX}checksum")), &cs_node)?;
    }

    // ── Capabilities (SKOS + cpmp routing metadata) ───────────────────────────
    // Each capability node carries full routing hints so alphastar/mustar/MCP/A2A
    // callers can discover the correct agent, MCP tool, A2A verb, and I/O shape
    // via a single SPARQL query rather than hard-coded dispatch tables.
    for cap in capabilities {
        let path_str = cap.file_path.to_string();
        // Groq-inferred caps use the catalog project node (already a valid IRI).
        // File-system paths get the file:// scheme.
        let file_node = if path_str.starts_with("urn:") || path_str.starts_with("http") {
            gate_iri(&path_str)?
        } else {
            gate_iri(&file_iri(&path_str))?
        };

        let slug     = cap.capability.replace(' ', "_");
        let cap_node = gate_iri(&format!("{CPMP}capability:{slug}"))?;

        // Core SKOS identity
        insert_triple(&store, &cap_node, &rdf_type, &n(&format!("{SKOS}Concept")))?;
        insert_triple(&store, &cap_node, &rdf_type, &n(&format!("{CPMP}Capability")))?;
        insert_lit(&store, &cap_node, &n(&format!("{SKOS}prefLabel")), &cap.capability, None)?;
        insert_lit(&store, &cap_node, &n(&format!("{SKOS}notation")), &cap.classification, None)?;
        insert_lit(&store, &cap_node, &n(&format!("{SKOS}inScheme")), &format!("{CPMP}capability-scheme"), None)?;

        // Evidence provenance
        if !cap.evidence_type.is_empty() {
            insert_lit(&store, &cap_node, &n(&format!("{CPMP}evidenceType")), &cap.evidence_type, None)?;
        }
        if cap.confidence > 0.0 {
            insert_lit(&store, &cap_node, &n(&format!("{CPMP}confidence")),
                &format!("{:.2}", cap.confidence), Some(&n(&format!("{XSD}decimal"))))?;
        }
        if !cap.snippet.is_empty() {
            insert_lit(&store, &cap_node, &n(&format!("{SKOS}example")), &cap.snippet, None)?;
        }

        // Agent routing hints — looked up from static taxonomy
        let hint = CAPABILITY_TAXONOMY.iter().find(|t| {
            t.name.eq_ignore_ascii_case(&cap.capability)
        });
        if let Some(h) = hint {
            insert_lit(&store, &cap_node, &n(&format!("{DCTERMS}description")), h.description, None)?;
            insert_lit(&store, &cap_node, &n(&format!("{CPMP}agentHint")),    h.agent_hint,   None)?;
            insert_lit(&store, &cap_node, &n(&format!("{CPMP}mcpTool")),      h.mcp_tool,     None)?;
            insert_lit(&store, &cap_node, &n(&format!("{CPMP}a2aVerb")),      h.a2a_verb,     None)?;
            insert_lit(&store, &cap_node, &n(&format!("{CPMP}requiredInput")),  h.required_input,  None)?;
            insert_lit(&store, &cap_node, &n(&format!("{CPMP}producedOutput")), h.produced_output, None)?;
        }

        // Temporal provenance — anchor capability to scan timestamp so SPARQL
        // temporal queries can order by detection time across portfolio scans.
        insert_lit(&store, &cap_node, &n(&format!("{PROV}generatedAtTime")),
            &receipt.timestamp, Some(&xsd_dt))?;

        // Attribution — link capability node to the scan activity that produced it.
        insert_triple(&store, &cap_node, &n(&format!("{PROV}wasAttributedTo")), &scan_node)?;

        // File → capability link (the queryable join predicate)
        insert_triple(&store, &file_node, &n(&format!("{CPMP}implementsCapability")), &cap_node)?;
    }

    // ── Symbols (cpmp:Symbol + cpmp:definesSymbol + capability links) ─────────
    for sym in symbols {
        let path_str  = &sym.file_path;
        let file_node = gate_iri(&file_iri(path_str))?;

        let kind_slug = slugify(&sym.kind);
        let name_slug = slugify(&sym.name);
        let sym_iri   = format!("{CPMP}symbol:{kind_slug}_{name_slug}");
        let sym_node  = gate_iri(&sym_iri)?;

        // <file> cpmp:definesSymbol <sym>
        insert_triple(&store, &file_node, &n(&format!("{CPMP}definesSymbol")), &sym_node)?;

        // <sym> a cpmp:Symbol
        insert_triple(&store, &sym_node, &rdf_type, &n(&format!("{CPMP}Symbol")))?;

        // <sym> cpmp:symbolName "..."
        insert_lit(&store, &sym_node, &n(&format!("{CPMP}symbolName")), &sym.name, None)?;

        // <sym> cpmp:symbolKind "..."
        insert_lit(&store, &sym_node, &n(&format!("{CPMP}symbolKind")), &sym.kind, None)?;

        // <sym> dcterms:isPartOf <file>
        insert_triple(&store, &sym_node, &n(&format!("{DCTERMS}isPartOf")), &file_node)?;

        // Link symbol to capability nodes whose name fuzzy-matches the symbol name
        let sym_name_lower = sym.name.to_ascii_lowercase();
        for hint in CAPABILITY_TAXONOMY {
            let cap_name_lower = hint.name.to_ascii_lowercase();
            if sym_name_lower.contains(&cap_name_lower) || cap_name_lower.contains(&sym_name_lower) {
                let cap_slug = slugify(hint.name);
                let cap_node = gate_iri(&format!("{CPMP}capability:{cap_slug}"))?;
                insert_triple(&store, &sym_node, &n(&format!("{CPMP}relatesTo")), &cap_node)?;
            }
        }
    }

    // ── Emit ──────────────────────────────────────────────────────────────────
    std::fs::create_dir_all(out_dir)?;

    // N-Quads (full dataset) — serializer then writer
    let nq_path = out_dir.join("cpmp-catalog.nq");
    let nq_file = std::fs::File::create(&nq_path)?;
    store
        .dump_to_writer(RdfFormat::NQuads, std::io::BufWriter::new(nq_file))
        .map_err(|e| anyhow::anyhow!("N-Quads dump failed: {e}"))?;

    // Turtle (default graph only) — graph_name, serializer, buffer
    let mut ttl_buf = Vec::new();
    store
        .dump_graph_to_writer(GraphNameRef::DefaultGraph, RdfFormat::Turtle, &mut ttl_buf)
        .map_err(|e| anyhow::anyhow!("Turtle dump failed: {e}"))?;
    let ttl_str = String::from_utf8(ttl_buf).context("invalid UTF-8 in Turtle dump")?;
    let prefixed_ttl = apply_prefixes(&ttl_str);
    let ttl_path = out_dir.join("cpmp-catalog.ttl");
    std::fs::write(&ttl_path, prefixed_ttl)?;

    // SHACL shapes
    std::fs::write(out_dir.join("cpmp-shapes.ttl"), SHACL_SHAPES)?;

    Ok(())
}

fn apply_prefixes(turtle: &str) -> String {
    let prefixes = r#"@prefix prov:    <http://www.w3.org/ns/prov#> .
@prefix dcat:    <http://www.w3.org/ns/dcat#> .
@prefix doap:    <http://usefulinc.com/ns/doap#> .
@prefix spdx:    <http://spdx.org/rdf/terms#> .
@prefix skos:    <http://www.w3.org/2004/02/skos/core#> .
@prefix dcterms: <http://purl.org/dc/terms/> .
@prefix rdf:     <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix xsd:     <http://www.w3.org/2001/XMLSchema#> .

"#;

    let mut result = turtle.to_string();

    let mappings = [
        ("http://www.w3.org/ns/prov#", "prov:"),
        ("http://www.w3.org/ns/dcat#", "dcat:"),
        ("http://usefulinc.com/ns/doap#", "doap:"),
        ("http://spdx.org/rdf/terms#", "spdx:"),
        ("http://www.w3.org/2004/02/skos/core#", "skos:"),
        ("http://purl.org/dc/terms/", "dcterms:"),
        ("http://www.w3.org/1999/02/22-rdf-syntax-ns#", "rdf:"),
        ("http://www.w3.org/2001/XMLSchema#", "xsd:"),
    ];

    for (ns, prefix) in &mappings {
        let pattern = format!(r#"<{}([^>]+)>"#, regex::escape(ns));
        if let Ok(re) = regex::Regex::new(&pattern) {
            result = re.replace_all(&result, format!("{}$1", prefix)).to_string();
        }
    }

    format!("{}{}", prefixes, result)
}

// ─── insert helpers ──────────────────────────────────────────────────────────

fn insert_triple(store: &Store, s: &NamedNode, p: &NamedNode, o: &NamedNode) -> Result<()> {
    store
        .insert(QuadRef::new(
            NamedNodeRef::new(s.as_str()).unwrap(),
            NamedNodeRef::new(p.as_str()).unwrap(),
            NamedNodeRef::new(o.as_str()).unwrap(),
            GraphNameRef::DefaultGraph,
        ))
        .map(|_| ())
        .map_err(|e| anyhow::anyhow!("store insert triple failed: {e}"))
}

fn insert_lit(store: &Store, s: &NamedNode, p: &NamedNode, val: &str, dt: Option<&NamedNode>) -> Result<()> {
    let lit = match dt {
        Some(d) => Literal::new_typed_literal(val, d.as_ref()),
        None    => Literal::new_simple_literal(val),
    };
    store
        .insert(QuadRef::new(
            NamedNodeRef::new(s.as_str()).unwrap(),
            NamedNodeRef::new(p.as_str()).unwrap(),
            LiteralRef::from(&lit),
            GraphNameRef::DefaultGraph,
        ))
        .map(|_| ())
        .map_err(|e| anyhow::anyhow!("store insert literal failed: {e}"))
}

// ─── catalog source hash ──────────────────────────────────────────────────────

pub fn catalog_source_hash(ttl_path: &Path) -> Result<String> {
    let content = std::fs::read(ttl_path)?;
    Ok(blake3::hash(&content).to_hex().to_string())
}

// ─── SHACL shapes ─────────────────────────────────────────────────────────────

const SHACL_SHAPES: &str = r#"@prefix sh:    <http://www.w3.org/ns/shacl#> .
@prefix spdx:  <http://spdx.org/rdf/terms#> .
@prefix prov:  <http://www.w3.org/ns/prov#> .
@prefix skos:  <http://www.w3.org/2004/02/skos/core#> .
@prefix xsd:   <http://www.w3.org/2001/XMLSchema#> .

<#FileShape> a sh:NodeShape ;
    sh:targetClass spdx:File ;
    sh:property [
        sh:path prov:wasGeneratedBy ;
        sh:minCount 1 ;
        sh:class prov:Activity ;
        sh:name "Lineage link required" ;
    ] ;
    sh:property [
        sh:path spdx:checksum ;
        sh:minCount 1 ;
        sh:class spdx:Checksum ;
        sh:name "Checksum required" ;
    ] .

<#ChecksumShape> a sh:NodeShape ;
    sh:targetClass spdx:Checksum ;
    sh:property [
        sh:path spdx:checksumValue ;
        sh:minCount 1 ;
        sh:datatype xsd:string ;
        sh:name "Hash value required" ;
    ] .

<#CapabilityShape> a sh:NodeShape ;
    sh:targetClass skos:Concept ;
    sh:property [
        sh:path skos:prefLabel ;
        sh:minCount 1 ;
        sh:datatype xsd:string ;
        sh:name "Capability label required" ;
    ] ;
    sh:property [
        sh:path skos:notation ;
        sh:minCount 1 ;
        sh:name "Classification required" ;
    ] .
"#;
