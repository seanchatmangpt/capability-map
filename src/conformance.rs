/// Van der Aalst evidence layer — OCEL export and process conformance.
///
/// This module provides:
///   1. `export_ocel`  — dump ocel_events from SQLite to OCEL 2.0 JSON
///   2. `replay_fitness` — shell out to pm4py, discover POWL, measure fitness,
///                         write scores back to SQLite, and emit to open-ontologies
use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::Connection;
use serde_json::{json, Value};

// ─── OCEL 2.0 JSON structure ─────────────────────────────────────────────────
//
// Format:  { "ocel:global-log": { "ocel:attribute-names": [...] },
//            "ocel:events":  { "<id>": { "ocel:activity": ..., "ocel:timestamp": ...,
//                                        "ocel:omap": [...], "ocel:vmap": {...} } },
//            "ocel:objects": { "<iri>": { "ocel:type": ..., "ocel:ovmap": {} } } }

/// Row from ocel_events table.
#[allow(dead_code)]
struct OcelRow {
    id: String,
    case_id: String,
    timestamp: String,
    activity: String,
    capability: String,
    agent: Option<String>,
    mcp_tool: Option<String>,
    file_path: Option<String>,
    confidence: Option<f64>,
    conformant: Option<i64>,
    fitness: Option<f64>,
    scan_run_id: Option<String>,
}

fn load_ocel_rows(conn: &Connection) -> Result<Vec<OcelRow>> {
    let mut stmt = conn.prepare(
        "SELECT id, case_id, timestamp, activity, capability, \
                agent, mcp_tool, file_path, confidence, conformant, fitness, scan_run_id \
         FROM ocel_events ORDER BY timestamp ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(OcelRow {
                id: r.get(0)?,
                case_id: r.get(1)?,
                timestamp: r.get(2)?,
                activity: r.get(3)?,
                capability: r.get(4)?,
                agent: r.get(5)?,
                mcp_tool: r.get(6)?,
                file_path: r.get(7)?,
                confidence: r.get(8)?,
                conformant: r.get(9)?,
                fitness: r.get(10)?,
                scan_run_id: r.get(11)?,
            })
        })?
        .filter_map(|r| r.ok())
        .collect();
    Ok(rows)
}

/// Export all ocel_events rows to an OCEL 2.0 JSON file.
///
/// Each event has two object references:
///   - the capability node IRI  (`urn:cpmp:capability:<Capability>`)
///   - the file IRI             (`file://<file_path>` or `urn:cpmp:file:unknown`)
pub fn export_ocel(db: &Path, out: &Path) -> Result<()> {
    let conn =
        Connection::open(db).with_context(|| format!("Cannot open SQLite: {}", db.display()))?;

    // Check if the ocel_events table has any rows at all; if the table does not
    // exist yet (scan was run before db schema migration) we synthesise from
    // the capabilities table instead.
    let table_exists: bool = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='ocel_events'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        > 0;

    let rows: Vec<OcelRow> = if table_exists {
        let r = load_ocel_rows(&conn)?;
        if r.is_empty() {
            // Synthesise from capabilities table so there is always something to mine.
            synthesise_from_capabilities(&conn)?
        } else {
            r
        }
    } else {
        synthesise_from_capabilities(&conn)?
    };

    if rows.is_empty() {
        anyhow::bail!(
            "No events to export. Run `cpmp computer discover` first to populate the catalog."
        );
    }

    let mut events = serde_json::Map::new();
    let mut objects = serde_json::Map::new();
    let mut attr_names: Vec<Value> = vec![
        json!("capability"),
        json!("agent"),
        json!("mcp_tool"),
        json!("confidence"),
        json!("conformant"),
        json!("case_id"),
        json!("scan_run_id"),
    ];
    // de-dup attr_names later if needed (already unique here)
    attr_names.dedup();

    for row in &rows {
        let cap_iri = format!("urn:cpmp:capability:{}", row.capability);
        let file_iri = row
            .file_path
            .as_deref()
            .filter(|s| !s.is_empty())
            .map(|f| {
                if f.starts_with("file://") {
                    f.to_owned()
                } else {
                    format!("file://{}", f)
                }
            })
            .unwrap_or_else(|| "urn:cpmp:file:unknown".to_owned());

        // Register objects (idempotent — last write wins for same IRI)
        objects.insert(
            cap_iri.clone(),
            json!({
                "ocel:type": "Capability",
                "ocel:ovmap": {}
            }),
        );
        objects.insert(
            file_iri.clone(),
            json!({
                "ocel:type": "File",
                "ocel:ovmap": {}
            }),
        );

        let mut vmap = serde_json::Map::new();
        vmap.insert("capability".into(), json!(row.capability));
        vmap.insert("case_id".into(), json!(row.case_id));
        if let Some(a) = &row.agent {
            vmap.insert("agent".into(), json!(a));
        }
        if let Some(t) = &row.mcp_tool {
            vmap.insert("mcp_tool".into(), json!(t));
        }
        if let Some(c) = row.confidence {
            vmap.insert("confidence".into(), json!(c));
        }
        if let Some(cf) = row.conformant {
            vmap.insert("conformant".into(), json!(cf));
        }
        if let Some(sr) = &row.scan_run_id {
            vmap.insert("scan_run_id".into(), json!(sr));
        }

        events.insert(
            row.id.clone(),
            json!({
                "ocel:activity":  row.activity,
                "ocel:timestamp": row.timestamp,
                "ocel:omap":      [cap_iri, file_iri],
                "ocel:vmap":      Value::Object(vmap),
            }),
        );
    }

    let ocel = json!({
        "ocel:global-log": {
            "ocel:attribute-names": attr_names,
            "ocel:version": "2.0",
            "ocel:ordering": "timestamp"
        },
        // pm4py classic importer requires these global-event / global-object stanzas
        "ocel:global-event": {
            "ocel:activity": "__UNDEFINED__"
        },
        "ocel:global-object": {
            "ocel:type": "__UNDEFINED__"
        },
        "ocel:events":  Value::Object(events),
        "ocel:objects": Value::Object(objects),
    });

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json_str = serde_json::to_string_pretty(&ocel)?;
    std::fs::write(out, &json_str)
        .with_context(|| format!("Cannot write OCEL file: {}", out.display()))?;

    println!(
        "OCEL 2.0 export: {} events, {} objects → {}",
        rows.len(),
        // objects is consumed; count from the serialised map
        ocel["ocel:objects"].as_object().map_or(0, |m| m.len()),
        out.display()
    );
    Ok(())
}

/// Synthesise OCEL rows from the capabilities table (one event per capability hit).
/// Used when ocel_events is empty (normal after a plain `computer discover` run).
fn synthesise_from_capabilities(conn: &Connection) -> Result<Vec<OcelRow>> {
    let mut stmt = conn.prepare(
        "SELECT file_path, capability, matched_term, classification, \
                evidence_type, confidence, rowid \
         FROM capabilities ORDER BY rowid ASC",
    )?;
    let rows: Vec<OcelRow> = stmt
        .query_map([], |r| {
            let rowid: i64 = r.get(6)?;
            Ok(OcelRow {
                id: format!("synth-{}", rowid),
                case_id: "scan-0".to_owned(),
                timestamp: chrono::Utc::now().to_rfc3339(),
                activity: r
                    .get::<_, Option<String>>(3)?
                    .unwrap_or_else(|| "Detect".to_owned()),
                capability: r.get(1)?,
                agent: None,
                mcp_tool: None,
                file_path: r.get(0)?,
                confidence: r.get(5)?,
                conformant: Some(1),
                fitness: None,
                scan_run_id: None,
            })
        })?
        .filter_map(|r| r.ok())
        .collect();
    Ok(rows)
}

// ─── conformance / replay ────────────────────────────────────────────────────

/// Result of a pm4py conformance run.
#[derive(Debug)]
pub struct FitnessResult {
    pub fitness: f64,
    pub precision: f64,
    /// Per-capability fitness extracted from per-activity breakdown.
    pub capability_fitness: HashMap<String, f64>,
}

/// Shell out to python3, load the OCEL JSON with pm4py, discover a POWL model,
/// run token-based replay conformance, write scores back to SQLite, and emit
/// a triple to the open-ontologies graph store.
pub fn replay_fitness(ocel_path: &Path, db: &Path) -> Result<FitnessResult> {
    // ── 1. Build inline Python script ────────────────────────────────────────
    let ocel_path_str = ocel_path
        .to_str()
        .context("OCEL path is not valid UTF-8")?;

    let python_script = format!(
        r#"
import json, sys, warnings
warnings.filterwarnings("ignore")

import pm4py

ocel_path = {ocel_path_json}

# ── Load OCEL ────────────────────────────────────────────────────────────────
try:
    ocel = pm4py.read_ocel_json(ocel_path)
except Exception as e:
    print(json.dumps({{"error": str(e), "fitness": 0.0, "precision": 0.0,
                       "capability_fitness": {{}}}}))
    sys.exit(0)

# ── Flatten to event log for conformance (use activity attribute) ────────────
try:
    log = pm4py.ocel_flattening(ocel, "Capability")
except Exception:
    # fallback: convert OCEL events directly to a flat log
    try:
        df = pm4py.convert_to_dataframe(ocel)
    except Exception:
        import pandas as pd
        rows = []
        for eid, ev in ocel.events.items() if hasattr(ocel, 'events') else []:
            rows.append({{"case:concept:name": "case-0",
                         "concept:name": ev.get("ocel:activity", "Unknown"),
                         "time:timestamp": ev.get("ocel:timestamp", "1970-01-01T00:00:00Z")}})
        df = pd.DataFrame(rows)
    log = pm4py.convert_to_event_log(df)

# ── Discover POWL then convert to Petri net for token-based replay ───────────
fitness_val = 0.0
precision_val = 0.0
cap_fitness = {{}}

try:
    powl = pm4py.discover_powl(log)
    net, im, fm = pm4py.convert_to_petri_net(powl)
    tbr = pm4py.fitness_token_based_replay(log, net, im, fm)
    fitness_val   = tbr.get("average_trace_fitness", 0.0)
    precision_val = pm4py.precision_token_based_replay(log, net, im, fm)
except Exception as ex_powl:
    # fallback: alpha miner
    try:
        net, im, fm = pm4py.discover_petri_net_alpha(log)
        tbr = pm4py.fitness_token_based_replay(log, net, im, fm)
        fitness_val   = tbr.get("average_trace_fitness", 0.0)
        precision_val = pm4py.precision_token_based_replay(log, net, im, fm)
    except Exception:
        pass

# ── Per-capability breakdown ─────────────────────────────────────────────────
# Break down by activity label first (standard pm4py approach)
try:
    activities = pm4py.get_activity_labels(log)
    for act in activities:
        sub = pm4py.filter_event_attribute_values(log, "concept:name", {{act}})
        try:
            tbr_sub = pm4py.fitness_token_based_replay(sub, net, im, fm)
            cap_fitness[act] = tbr_sub.get("average_trace_fitness", fitness_val)
        except Exception:
            cap_fitness[act] = fitness_val
except Exception:
    pass

# Also break down by the "capability" vmap attribute if present
# This gives per-capability-name fitness even when all events share one activity.
try:
    import pandas as pd
    if isinstance(log, pd.DataFrame):
        log_df = log
    else:
        log_df = pm4py.convert_to_dataframe(log)
    if "capability" in log_df.columns:
        for cap_val in log_df["capability"].dropna().unique():
            sub_df = log_df[log_df["capability"] == cap_val]
            try:
                sub_log = pm4py.convert_to_event_log(sub_df)
                tbr_cap = pm4py.fitness_token_based_replay(sub_log, net, im, fm)
                cap_fitness[cap_val] = tbr_cap.get("average_trace_fitness", fitness_val)
            except Exception:
                cap_fitness[cap_val] = fitness_val
except Exception:
    pass

print(json.dumps({{
    "fitness": fitness_val,
    "precision": precision_val,
    "capability_fitness": cap_fitness
}}))
"#,
        ocel_path_json = serde_json::to_string(ocel_path_str)?
    );

    // ── 2. Run the script ────────────────────────────────────────────────────
    let output = std::process::Command::new("python3")
        .arg("-c")
        .arg(&python_script)
        .output()
        .context("Failed to launch python3")?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if !output.status.success() && stdout.trim().is_empty() {
        anyhow::bail!(
            "pm4py conformance script failed (exit {:?}):\n{}",
            output.status.code(),
            stderr
        );
    }

    // Find the last JSON object in stdout (Python may emit warnings before it)
    let json_line = stdout
        .lines()
        .filter(|l| l.trim_start().starts_with('{'))
        .last()
        .unwrap_or("{}");

    let result: Value = serde_json::from_str(json_line)
        .with_context(|| format!("pm4py returned invalid JSON: {}", json_line))?;

    if let Some(err) = result.get("error") {
        eprintln!("pm4py warning: {}", err);
    }

    let fitness = result["fitness"].as_f64().unwrap_or(0.0);
    let precision = result["precision"].as_f64().unwrap_or(0.0);
    let capability_fitness: HashMap<String, f64> = result["capability_fitness"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f)))
                .collect()
        })
        .unwrap_or_default();

    println!("Conformance: fitness={:.4}  precision={:.4}", fitness, precision);
    for (cap, f) in &capability_fitness {
        println!("  {:<24} fitness={:.4}", cap, f);
    }

    // ── 3. Write fitness scores back to SQLite ───────────────────────────────
    {
        let conn = Connection::open(db)
            .with_context(|| format!("Cannot open SQLite for fitness update: {}", db.display()))?;

        // Write global fitness to all rows (the activity-level breakdown maps
        // "capability_detected" → fitness, which matches the activity column,
        // not the capability column; so we apply the global score to all rows
        // and then refine by capability name where we have a direct match).
        conn.execute(
            "UPDATE ocel_events SET fitness = ?1",
            rusqlite::params![fitness],
        )?;

        // Per-capability fitness — key is activity name from pm4py.
        // Try matching against both `activity` and `capability` columns.
        for (act_or_cap, f) in &capability_fitness {
            conn.execute(
                "UPDATE ocel_events SET fitness = ?1 WHERE activity = ?2 OR capability = ?2",
                rusqlite::params![f, act_or_cap],
            )?;
        }
    }

    // ── 4. Emit fitness triples to open-ontologies (best-effort) ────────────
    emit_fitness_triples(&capability_fitness, fitness);

    Ok(FitnessResult {
        fitness,
        precision,
        capability_fitness,
    })
}

/// Emit per-capability fitness as RDF triples via the open-ontologies CLI.
/// Failures here are non-fatal (best-effort telemetry).
fn emit_fitness_triples(capability_fitness: &HashMap<String, f64>, global_fitness: f64) {
    // Build a SPARQL INSERT DATA statement.
    let mut triples = String::new();
    if capability_fitness.is_empty() {
        // Emit a single global triple
        triples.push_str(&format!(
            "<urn:cpmp:capability:Global> <urn:cpmp:fitnessScore> \"{}\"^^<http://www.w3.org/2001/XMLSchema#decimal> .\n",
            global_fitness
        ));
    } else {
        for (cap, f) in capability_fitness {
            triples.push_str(&format!(
                "<urn:cpmp:capability:{}> <urn:cpmp:fitnessScore> \"{}\"^^<http://www.w3.org/2001/XMLSchema#decimal> .\n",
                cap, f
            ));
        }
    }
    let sparql = format!("INSERT DATA {{ {} }}", triples);

    let result = std::process::Command::new("open-ontologies")
        .args(["ontology", "sparql", "--sparql_query", &sparql])
        .output();

    match result {
        Ok(out) if out.status.success() => {
            println!("open-ontologies: fitness triples written.");
        }
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            // SPARQL Update may not be supported — log and continue
            eprintln!(
                "open-ontologies sparql INSERT non-zero exit ({}): {}",
                out.status, err.trim()
            );
        }
        Err(e) => {
            eprintln!("open-ontologies not reachable: {}", e);
        }
    }
}

/// Convenience: export then replay in one call.
pub fn export_and_replay(db: &Path, out: &Path) -> Result<FitnessResult> {
    export_ocel(db, out)?;
    replay_fitness(out, db)
}
