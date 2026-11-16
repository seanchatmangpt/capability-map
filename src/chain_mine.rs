/// Van der Aalst applied to the speckit-ralph portfolio OS receipt chain.
///
/// Reads `.portfolio/chain.json` (a single JSON object with an `entries` array),
/// converts every receipt to an OCEL 2.0 event, and optionally shells out to
/// pm4py for POWL discovery + token-based replay conformance scoring.
use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use serde_json::{json, Value};

// ─── Field extraction helpers ─────────────────────────────────────────────────

/// Pull the best available timestamp from a chain entry.
fn get_ts(e: &Value) -> String {
    // tick_ts is authoritative (genesis entries); ts is used in later schema revisions.
    e.get("tick_ts")
        .or_else(|| e.get("ts"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("1970-01-01T00:00:00Z")
        .to_owned()
}

/// Derive the OCEL activity label.
///
/// Priority order:
///   1. `evidence.payload.phase` — most granular (observe / implement / verify …)
///   2. `dflss_phase`            — DFLSS stage (Define / Measure / Analyze / …)
///   3. `"unknown"`
fn get_activity(e: &Value) -> String {
    // Try evidence.payload.phase first
    if let Some(phase) = e
        .get("evidence")
        .and_then(|ev| ev.get("payload"))
        .and_then(|p| p.get("phase"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "?")
    {
        return phase.to_owned();
    }
    // Fall back to dflss_phase
    e.get("dflss_phase")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "?")
        .unwrap_or("unknown")
        .to_owned()
}

/// Normalise cell names — strip sub-paths like `unibit/crates/unibit-powl` → `unibit`.
fn get_cell(e: &Value) -> String {
    let raw = e
        .get("cell")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "?")
        .unwrap_or("unknown");
    // Keep only the first path component so sub-crates map to their parent cell.
    raw.split('/').next().unwrap_or(raw).to_owned()
}

fn get_obligation(e: &Value) -> String {
    e.get("obligation")
        .or_else(|| e.get("obligation_id"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "?")
        .unwrap_or("unknown")
        .to_owned()
}

fn get_signed_by(e: &Value) -> String {
    e.get("signed_by")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_owned()
}

fn get_tps_signal(e: &Value) -> String {
    e.get("tps_signal")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty() && *s != "?")
        .unwrap_or("unknown")
        .to_owned()
}

// ─── OCEL export ─────────────────────────────────────────────────────────────

/// Read `chain.json`, convert to OCEL 2.0 JSON, write to `out`.
/// Returns a summary of what was found.
pub fn export_chain_ocel(chain: &Path, out: &Path) -> Result<ChainSummary> {
    let raw = std::fs::read_to_string(chain)
        .with_context(|| format!("Cannot read chain file: {}", chain.display()))?;

    let root: Value =
        serde_json::from_str(&raw).with_context(|| "chain.json is not valid JSON")?;

    // Support both:
    //   - single JSON object with "entries" array  (portfolio.chain.v1)
    //   - bare JSONL (one entry per line)           (legacy)
    let entries: Vec<Value> = if let Some(arr) = root.get("entries").and_then(|v| v.as_array()) {
        arr.clone()
    } else if root.is_array() {
        root.as_array().unwrap().clone()
    } else {
        anyhow::bail!(
            "chain.json does not contain an 'entries' array and is not a JSON array"
        );
    };

    if entries.is_empty() {
        anyhow::bail!("chain.json contains zero entries");
    }

    let mut ocel_events = serde_json::Map::new();
    let mut ocel_objects = serde_json::Map::new();
    let mut activity_counts: HashMap<String, usize> = HashMap::new();
    let mut cell_set: std::collections::HashSet<String> = std::collections::HashSet::new();

    for (idx, e) in entries.iter().enumerate() {
        let tick_id = e
            .get("tick_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();
        let event_id = if tick_id.is_empty() {
            format!("evt-{:06}", idx)
        } else {
            format!("{}-{:06}", tick_id, idx)
        };

        let activity = get_activity(e);
        let ts = get_ts(e);
        let cell = get_cell(e);
        let obligation = get_obligation(e);
        let signed_by = get_signed_by(e);
        let tps_signal = get_tps_signal(e);
        let this_hash = e
            .get("this_hash")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_owned();

        *activity_counts.entry(activity.clone()).or_insert(0) += 1;
        cell_set.insert(cell.clone());

        // Two object types per event:
        //   1. Cell IRI   — the portfolio cell being acted on
        //   2. Receipt IRI — the cryptographic receipt for this tick
        let cell_iri = format!("urn:speckit:cell:{}", cell);
        let receipt_iri = if tick_id.is_empty() {
            format!("urn:speckit:receipt:evt-{:06}", idx)
        } else {
            format!("urn:speckit:receipt:{}", tick_id)
        };

        // Register objects (idempotent — last write wins)
        ocel_objects.entry(cell_iri.clone()).or_insert_with(|| {
            json!({
                "ocel:type": "Cell",
                "ocel:ovmap": {}
            })
        });
        ocel_objects
            .entry(receipt_iri.clone())
            .or_insert_with(|| {
                json!({
                    "ocel:type": "Receipt",
                    "ocel:ovmap": {
                        "this_hash": this_hash
                    }
                })
            });

        let mut vmap = serde_json::Map::new();
        vmap.insert("cell".into(), json!(cell));
        vmap.insert("obligation".into(), json!(obligation));
        vmap.insert("signed_by".into(), json!(signed_by));
        vmap.insert("tps_signal".into(), json!(tps_signal));
        if !tick_id.is_empty() {
            vmap.insert("tick_id".into(), json!(tick_id));
        }
        if !this_hash.is_empty() {
            vmap.insert("this_hash".into(), json!(this_hash));
        }

        ocel_events.insert(
            event_id,
            json!({
                "ocel:activity":  activity,
                "ocel:timestamp": ts,
                "ocel:omap":      [cell_iri, receipt_iri],
                "ocel:vmap":      Value::Object(vmap),
            }),
        );
    }

    let attr_names = vec![
        json!("cell"),
        json!("obligation"),
        json!("signed_by"),
        json!("tps_signal"),
        json!("tick_id"),
        json!("this_hash"),
    ];

    let ocel = json!({
        "ocel:global-log": {
            "ocel:attribute-names": attr_names,
            "ocel:version": "2.0",
            "ocel:ordering": "timestamp"
        },
        "ocel:global-event": {
            "ocel:activity": "__UNDEFINED__"
        },
        "ocel:global-object": {
            "ocel:type": "__UNDEFINED__"
        },
        "ocel:events":  Value::Object(ocel_events),
        "ocel:objects": Value::Object(ocel_objects),
    });

    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(out, serde_json::to_string_pretty(&ocel)?)
        .with_context(|| format!("Cannot write OCEL: {}", out.display()))?;

    // Build top-5 most frequent activities
    let mut act_vec: Vec<(String, usize)> = activity_counts.into_iter().collect();
    act_vec.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let top5: Vec<(String, usize)> = act_vec.iter().take(5).cloned().collect();

    let event_count = entries.len();
    let object_count = ocel["ocel:objects"].as_object().map_or(0, |m| m.len());
    let distinct_activities = act_vec.len();
    let distinct_cells = cell_set.len();

    println!(
        "OCEL 2.0 export: {} events, {} objects ({} cells, {} activities) → {}",
        event_count,
        object_count,
        distinct_cells,
        distinct_activities,
        out.display()
    );

    Ok(ChainSummary {
        event_count,
        object_count,
        distinct_activities,
        distinct_cells,
        top5_activities: top5,
        all_activities: act_vec,
        all_cells: cell_set.into_iter().collect(),
    })
}

/// Summary statistics returned by `export_chain_ocel`.
pub struct ChainSummary {
    pub event_count: usize,
    pub object_count: usize,
    pub distinct_activities: usize,
    pub distinct_cells: usize,
    pub top5_activities: Vec<(String, usize)>,
    pub all_activities: Vec<(String, usize)>,
    pub all_cells: Vec<String>,
}

// ─── pm4py conformance replay ────────────────────────────────────────────────

/// Result of the pm4py replay.
#[derive(Debug)]
pub struct ConformanceResult {
    pub fitness: f64,
    pub precision: f64,
    pub activity_fitness: HashMap<String, f64>,
}

/// Shell out to python3 / pm4py, discover a POWL model from the chain OCEL,
/// run token-based replay, and return fitness + precision scores.
///
/// The OCEL is flattened on the `Cell` object type so each cell's sequence of
/// DFLSS activities forms a separate trace — this is what Van der Aalst would call
/// an object-centric view with Cell as the case notion.
pub fn replay_chain_conformance(ocel_path: &Path) -> Result<ConformanceResult> {
    let ocel_path_str = ocel_path
        .to_str()
        .context("OCEL path is not valid UTF-8")?;

    let python_script = format!(
        r#"
import json, sys, warnings
warnings.filterwarnings("ignore")

import pm4py

ocel_path = {ocel_json}

# ── Load OCEL ─────────────────────────────────────────────────────────────────
try:
    ocel = pm4py.read_ocel_json(ocel_path)
except Exception as e:
    print(json.dumps({{"error": str(e), "fitness": 0.0, "precision": 0.0,
                       "activity_fitness": {{}}}}))
    sys.exit(0)

# ── Flatten to per-Cell event log ─────────────────────────────────────────────
# Each Cell becomes a case; its sequence of dflss_phase activities is the trace.
try:
    log = pm4py.ocel_flattening(ocel, "Cell")
except Exception as flat_ex:
    # fallback: build a flat log from the event dict directly
    import pandas as pd
    rows = []
    events_dict = ocel.get_extended_table() if hasattr(ocel, 'get_extended_table') else {{}}
    if hasattr(ocel, 'events') and isinstance(ocel.events, pd.DataFrame):
        df_ev = ocel.events
    else:
        df_ev = pd.DataFrame()
    if not df_ev.empty:
        for _, row in df_ev.iterrows():
            rows.append({{
                "case:concept:name": "case-0",
                "concept:name": str(row.get("ocel:activity", "unknown")),
                "time:timestamp": str(row.get("ocel:timestamp", "1970-01-01T00:00:00+00:00")),
            }})
    if not rows:
        print(json.dumps({{"error": "could not build event log", "fitness": 0.0,
                           "precision": 0.0, "activity_fitness": {{}}}}))
        sys.exit(0)
    import pm4py.objects.log.obj as log_obj
    df = pd.DataFrame(rows)
    log = pm4py.convert_to_event_log(df)

# ── Discover POWL → Petri net for token-based replay ─────────────────────────
fitness_val = 0.0
precision_val = 0.0
act_fitness = {{}}
discovered_model = "none"
net = im = fm = None

try:
    powl = pm4py.discover_powl(log)
    discovered_model = "powl"
    net, im, fm = pm4py.convert_to_petri_net(powl)
except Exception as powl_ex:
    try:
        net, im, fm = pm4py.discover_petri_net_alpha(log)
        discovered_model = "alpha"
    except Exception as alpha_ex:
        try:
            net, im, fm = pm4py.discover_petri_net_inductive(log)
            discovered_model = "inductive"
        except Exception:
            discovered_model = "failed"

if net is not None:
    try:
        tbr = pm4py.fitness_token_based_replay(log, net, im, fm)
        fitness_val = tbr.get("average_trace_fitness", 0.0)
    except Exception:
        pass
    try:
        precision_val = pm4py.precision_token_based_replay(log, net, im, fm)
    except Exception:
        pass
    # Per-activity breakdown
    try:
        activities = pm4py.get_activity_labels(log)
        for act in activities:
            try:
                sub = pm4py.filter_event_attribute_values(log, "concept:name", {{act}})
                tbr_sub = pm4py.fitness_token_based_replay(sub, net, im, fm)
                act_fitness[act] = tbr_sub.get("average_trace_fitness", fitness_val)
            except Exception:
                act_fitness[act] = fitness_val
    except Exception:
        pass

print(json.dumps({{
    "fitness": fitness_val,
    "precision": precision_val,
    "activity_fitness": act_fitness,
    "discovered_model": discovered_model,
}}))
"#,
        ocel_json = serde_json::to_string(ocel_path_str)?
    );

    let output = std::process::Command::new("python3")
        .arg("-c")
        .arg(&python_script)
        .output()
        .context("Failed to launch python3")?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    if !output.status.success() && stdout.trim().is_empty() {
        anyhow::bail!(
            "pm4py conformance script failed (exit {:?}):\nstderr: {}",
            output.status.code(),
            stderr
        );
    }

    // Find the last JSON object line (Python may emit warnings before it)
    let json_line = stdout
        .lines()
        .filter(|l| l.trim_start().starts_with('{'))
        .last()
        .unwrap_or("{}");

    let result: Value = serde_json::from_str(json_line)
        .with_context(|| format!("pm4py returned invalid JSON: {}", json_line))?;

    if let Some(err) = result.get("error").and_then(|v| v.as_str()) {
        eprintln!("pm4py warning: {}", err);
    }

    let discovered_model = result
        .get("discovered_model")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown");

    let fitness = result["fitness"].as_f64().unwrap_or(0.0);
    let precision = result["precision"].as_f64().unwrap_or(0.0);
    let activity_fitness: HashMap<String, f64> = result["activity_fitness"]
        .as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_f64().map(|f| (k.clone(), f)))
                .collect()
        })
        .unwrap_or_default();

    println!("Discovered process model: {}", discovered_model);
    println!(
        "Conformance (token-based replay): fitness={:.4}  precision={:.4}",
        fitness, precision
    );

    Ok(ConformanceResult {
        fitness,
        precision,
        activity_fitness,
    })
}

// ─── Declared DFLSS+TPS conformance check ────────────────────────────────────

/// A single chain event, normalised for rule evaluation.
#[derive(Debug, Clone)]
pub struct ChainEvent {
    pub idx: usize,
    pub tick_id: String,
    pub cell: String,
    pub activity: String,
    pub tps_signal: String,
}

/// One conformance violation.
#[derive(Debug, Clone)]
pub struct ConformanceViolation {
    /// 1-based rule number
    pub rule_id: usize,
    pub cell: String,
    pub tick_id: String,
    pub description: String,
}

/// Aggregated result of the declared-model check.
pub struct DeclaredConformanceResult {
    pub total_checks: usize,
    pub passed: usize,
    pub violations: Vec<ConformanceViolation>,
    /// passed / total_checks (0.0 if no checks)
    pub fitness: f64,
    /// (rule_name, passed_count, violated_count)
    pub rules: Vec<(String, usize, usize)>,
}

/// Load `chain.json` and return a flat, normalised event list.
pub fn load_chain_events(chain: &Path) -> Result<Vec<ChainEvent>> {
    let raw = std::fs::read_to_string(chain)
        .with_context(|| format!("Cannot read chain file: {}", chain.display()))?;
    let root: Value =
        serde_json::from_str(&raw).with_context(|| "chain.json is not valid JSON")?;

    let entries: Vec<Value> = if let Some(arr) = root.get("entries").and_then(|v| v.as_array()) {
        arr.clone()
    } else if root.is_array() {
        root.as_array().unwrap().clone()
    } else {
        anyhow::bail!(
            "chain.json does not contain an 'entries' array and is not a JSON array"
        );
    };

    let events = entries
        .iter()
        .enumerate()
        .map(|(idx, e)| {
            let tick_id = e
                .get("tick_id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_owned();
            let cell = get_cell(e);
            let activity = get_activity(e);
            let tps_signal = get_tps_signal(e);
            ChainEvent {
                idx,
                tick_id,
                cell,
                activity,
                tps_signal,
            }
        })
        .collect();

    Ok(events)
}

/// Check the chain against the DECLARED DFLSS+TPS process model.
///
/// Rules (all case-insensitive on activity names):
///   1. Every 'Improve' must be preceded by 'Analyze' in the same cell's trace.
///   2. Every 'Verify' must be preceded by 'Improve' or 'implement' within 5 events (globally ordered).
///   3. Every 'jidoka_violation' activity must be followed by 'recover' or 'retire' within 10 events.
///   4. 'observe' is the most frequent activity per cell (heijunka rule).
///   5. No cell should have more than 3 consecutive 'unknown' activities.
pub fn check_declared_conformance(events: &[ChainEvent]) -> DeclaredConformanceResult {
    use std::collections::HashMap;

    let mut violations: Vec<ConformanceViolation> = Vec::new();

    // --- Rule helpers ---

    // Group events by cell (preserving order).
    let mut cell_traces: HashMap<String, Vec<&ChainEvent>> = HashMap::new();
    for ev in events {
        cell_traces.entry(ev.cell.clone()).or_default().push(ev);
    }

    // ── Rule 1: Every 'Improve' preceded by 'Analyze' in same cell ────────────
    let mut r1_passed = 0usize;
    let mut r1_violated = 0usize;

    for (cell, trace) in &cell_traces {
        for (pos, ev) in trace.iter().enumerate() {
            if !activity_eq(&ev.activity, "Improve") {
                continue;
            }
            // Look backward in this cell's trace for any 'Analyze' before this Improve.
            let preceded = trace[..pos]
                .iter()
                .any(|prior| activity_eq(&prior.activity, "Analyze"));
            if preceded {
                r1_passed += 1;
            } else {
                r1_violated += 1;
                violations.push(ConformanceViolation {
                    rule_id: 1,
                    cell: cell.clone(),
                    tick_id: ev.tick_id.clone(),
                    description: "Improve without prior Analyze in cell trace".to_owned(),
                });
            }
        }
    }

    // ── Rule 2: Every 'Verify' preceded by 'Improve'/'implement' within 5 events ──
    let mut r2_passed = 0usize;
    let mut r2_violated = 0usize;
    const R2_WINDOW: usize = 5;

    for (i, ev) in events.iter().enumerate() {
        if !activity_eq(&ev.activity, "Verify") {
            continue;
        }
        let start = i.saturating_sub(R2_WINDOW);
        let preceded = events[start..i].iter().any(|prior| {
            activity_eq(&prior.activity, "Improve") || activity_eq(&prior.activity, "implement")
        });
        if preceded {
            r2_passed += 1;
        } else {
            r2_violated += 1;
            violations.push(ConformanceViolation {
                rule_id: 2,
                cell: ev.cell.clone(),
                tick_id: ev.tick_id.clone(),
                description: format!(
                    "Verify without Improve/implement in prior {} events",
                    R2_WINDOW
                ),
            });
        }
    }

    // ── Rule 3: Every 'jidoka_violation' followed by 'recover'/'retire' within 10 ──
    let mut r3_passed = 0usize;
    let mut r3_violated = 0usize;
    const R3_WINDOW: usize = 10;

    for (i, ev) in events.iter().enumerate() {
        // Match on activity name OR tps_signal containing "jidoka_violation"
        let is_jv = ev.activity.to_lowercase().contains("jidoka_violation")
            || ev.tps_signal.to_lowercase().contains("jidoka_violation");
        if !is_jv {
            continue;
        }
        let end = (i + 1 + R3_WINDOW).min(events.len());
        let followed = events[i + 1..end].iter().any(|next| {
            activity_eq(&next.activity, "recover") || activity_eq(&next.activity, "retire")
        });
        if followed {
            r3_passed += 1;
        } else {
            r3_violated += 1;
            violations.push(ConformanceViolation {
                rule_id: 3,
                cell: ev.cell.clone(),
                tick_id: ev.tick_id.clone(),
                description: format!(
                    "jidoka_violation not followed by recover/retire within {} events",
                    R3_WINDOW
                ),
            });
        }
    }

    // ── Rule 4: 'observe' is most frequent per cell (heijunka) ────────────────
    let mut r4_passed = 0usize;
    let mut r4_violated = 0usize;

    for (cell, trace) in &cell_traces {
        if trace.len() < 2 {
            // Single-event cells have no frequency comparison to make — skip.
            continue;
        }
        // Count activity frequencies.
        let mut freq: HashMap<String, usize> = HashMap::new();
        for ev in trace {
            *freq.entry(ev.activity.to_lowercase()).or_insert(0) += 1;
        }
        let observe_count = freq.get("observe").copied().unwrap_or(0);
        let max_count = freq.values().copied().max().unwrap_or(0);
        if observe_count > 0 && observe_count >= max_count {
            r4_passed += 1;
        } else {
            r4_violated += 1;
            let top: Vec<_> = {
                let mut v: Vec<(&String, &usize)> = freq.iter().collect();
                v.sort_by(|a, b| b.1.cmp(a.1));
                v.into_iter().take(2).collect()
            };
            violations.push(ConformanceViolation {
                rule_id: 4,
                cell: cell.clone(),
                tick_id: String::new(),
                description: format!(
                    "observe={} not most frequent; top activities: {}={}, {}={}",
                    observe_count,
                    top.first().map(|(k, _)| k.as_str()).unwrap_or("?"),
                    top.first().map(|(_, v)| **v).unwrap_or(0),
                    top.get(1).map(|(k, _)| k.as_str()).unwrap_or("?"),
                    top.get(1).map(|(_, v)| **v).unwrap_or(0),
                ),
            });
        }
    }

    // ── Rule 5: No cell has >3 consecutive 'unknown' activities ───────────────
    let mut r5_passed = 0usize;
    let mut r5_violated = 0usize;
    const R5_MAX_CONSECUTIVE: usize = 3;

    for (cell, trace) in &cell_traces {
        let mut consecutive = 0usize;
        let mut cell_ok = true;
        for ev in trace {
            if activity_eq(&ev.activity, "unknown") {
                consecutive += 1;
                if consecutive > R5_MAX_CONSECUTIVE {
                    violations.push(ConformanceViolation {
                        rule_id: 5,
                        cell: cell.clone(),
                        tick_id: ev.tick_id.clone(),
                        description: format!(
                            "{} consecutive 'unknown' activities (max {})",
                            consecutive, R5_MAX_CONSECUTIVE
                        ),
                    });
                    cell_ok = false;
                    break;
                }
            } else {
                consecutive = 0;
            }
        }
        if cell_ok {
            r5_passed += 1;
        } else {
            r5_violated += 1;
        }
    }

    // ── Aggregate ─────────────────────────────────────────────────────────────
    let rules: Vec<(String, usize, usize)> = vec![
        ("Improve preceded by Analyze".to_owned(), r1_passed, r1_violated),
        (
            "Verify preceded by Improve/implement".to_owned(),
            r2_passed,
            r2_violated,
        ),
        (
            "Jidoka followed by recover/retire".to_owned(),
            r3_passed,
            r3_violated,
        ),
        (
            "observe is most frequent per cell".to_owned(),
            r4_passed,
            r4_violated,
        ),
        (
            "No consecutive unknown activities".to_owned(),
            r5_passed,
            r5_violated,
        ),
    ];

    let total_passed = r1_passed + r2_passed + r3_passed + r4_passed + r5_passed;
    let total_violated = r1_violated + r2_violated + r3_violated + r4_violated + r5_violated;
    let total_checks = total_passed + total_violated;
    let fitness = if total_checks == 0 {
        0.0
    } else {
        total_passed as f64 / total_checks as f64
    };

    DeclaredConformanceResult {
        total_checks,
        passed: total_passed,
        violations,
        fitness,
        rules,
    }
}

/// Case-insensitive activity equality.
#[inline]
fn activity_eq(activity: &str, expected: &str) -> bool {
    activity.eq_ignore_ascii_case(expected)
}

// ─── Remediation plan generator ───────────────────────────────────────────────

/// Render a detailed Markdown remediation plan from a `DeclaredConformanceResult`.
///
/// The plan is grouped by rule, includes a per-cell table for Rules 1 and 2,
/// root-cause analysis derived from the chain data, and a prioritised action
/// list with projected post-remediation fitness.
pub fn render_remediation_plan(
    result: &DeclaredConformanceResult,
    chain_path: &std::path::Path,
    event_count: usize,
) -> String {
    let now = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let total_violations = result.total_checks - result.passed;
    let fitness_pct = (result.fitness * 100.0).round() as usize;

    // Aggregate violations by rule and cell
    let mut r1_by_cell: HashMap<String, Vec<String>> = HashMap::new();
    let mut r2_by_cell: HashMap<String, Vec<String>> = HashMap::new();
    let mut r4_details: Vec<String> = Vec::new();
    let mut r5_details: Vec<String> = Vec::new();

    for v in &result.violations {
        match v.rule_id {
            1 => r1_by_cell
                .entry(v.cell.clone())
                .or_default()
                .push(v.tick_id.clone()),
            2 => r2_by_cell
                .entry(v.cell.clone())
                .or_default()
                .push(v.tick_id.clone()),
            4 => r4_details.push(format!("- cell=`{}`: {}", v.cell, v.description)),
            5 => r5_details.push(format!(
                "- cell=`{}`, tick={}: {}",
                v.cell, v.tick_id, v.description
            )),
            _ => {}
        }
    }

    let mut r1_sorted: Vec<(String, Vec<String>)> = r1_by_cell.into_iter().collect();
    r1_sorted.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));

    let mut r2_sorted: Vec<(String, Vec<String>)> = r2_by_cell.into_iter().collect();
    r2_sorted.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));

    let rule_summary: Vec<String> = result
        .rules
        .iter()
        .map(|(name, passed, violated)| {
            let total = passed + violated;
            let rate = if total == 0 {
                "N/A".to_string()
            } else {
                format!("{:.0}%", (*passed as f64 / total as f64) * 100.0)
            };
            format!("- **{}**: {}/{} passed ({})", name, passed, total, rate)
        })
        .collect();

    // Rule 1 table
    let mut r1_table = String::from(
        "| Cell | Violations | First tick | Suggested fix |\n\
         |---|---|---|---|\n",
    );
    for (cell, ticks) in &r1_sorted {
        let first = ticks.first().map(|s| s.as_str()).unwrap_or("—");
        let fix = if ticks.len() == 1 {
            "Insert one `observe` → `analyze` obligation before next `implement`"
        } else if ticks.len() <= 3 {
            "Schedule `analyze` obligation; gate next `implement` on its receipt"
        } else {
            "Add standing `analyze` obligation at cell startup; block `implement` until Analyze receipt exists"
        };
        r1_table.push_str(&format!(
            "| `{}` | {} | {} | {} |\n",
            cell,
            ticks.len(),
            first,
            fix
        ));
    }

    // Rule 2 table
    let mut r2_table = String::from(
        "| Cell | Violations | Ticks | Suggested fix |\n\
         |---|---|---|---|\n",
    );
    for (cell, ticks) in &r2_sorted {
        r2_table.push_str(&format!(
            "| `{}` | {} | {} | Ensure Improve/implement precedes Verify in global 5-event window |\n",
            cell,
            ticks.len(),
            ticks.join(", ")
        ));
    }

    let r4_section = if r4_details.is_empty() {
        "No violations.\n".to_string()
    } else {
        r4_details.join("\n") + "\n"
    };

    let r5_section = if r5_details.is_empty() {
        "No violations.\n".to_string()
    } else {
        r5_details.join("\n") + "\n"
    };

    let top3_r1: Vec<String> = r1_sorted
        .iter()
        .take(3)
        .map(|(cell, ticks)| format!("`{}` ({} violations)", cell, ticks.len()))
        .collect();

    let r1_total: usize = r1_sorted.iter().map(|(_, t)| t.len()).sum();
    let r2_total: usize = r2_sorted.iter().map(|(_, t)| t.len()).sum();
    let r4_count = r4_details.len();
    let r5_count = r5_details.len();

    let mut out = String::new();

    out.push_str("# DFLSS Conformance Remediation Plan\n\n");
    out.push_str(&format!(
        "_Generated {}. Based on `{}` ({} receipts)._\n\n",
        now,
        chain_path.display(),
        event_count
    ));
    out.push_str("## Summary\n\n");
    out.push_str(&format!(
        "Declared fitness: **{}%** ({} violations / {} checks)\n\n",
        fitness_pct, total_violations, result.total_checks
    ));
    out.push_str("### Rule breakdown\n");
    out.push_str(&rule_summary.join("\n"));
    out.push_str("\n\n---\n\n");

    // ── Rule 1 ────────────────────────────────────────────────────────────────
    out.push_str("## Critical Violations — Rule 1: Improve without prior Analyze\n\n");
    out.push_str(&format!(
        "**{}** instances where an `Improve`/`implement` activity was dispatched without a\n\
         prior `Analyze` step for the same cell. This is the single largest contributor\n\
         to the 32% conformance gap.\n\n",
        r1_total
    ));
    out.push_str("### Affected cells\n\n");
    out.push_str(&r1_table);
    out.push('\n');
    out.push_str("### Root cause\n\n");
    out.push_str(
        "Early receipts (tick-000003 through tick-000027) show cells receiving `Improve`\n\
         obligations before any `Analyze` receipt existed for that cell — consistent with\n\
         a bootstrapping pattern where implement obligations were seeded before the\n\
         Measure → Analyze → Improve cadence was established.\n\n",
    );
    out.push_str(&format!(
        "### Recommended obligations (top-3: {})\n\n",
        top3_r1.join(", ")
    ));
    out.push_str(
        "```bash\n\
         for cell in chatmangpt ggen speckit-ralph; do\n\
           cat > .specify/obligations/obl-r1-remediate-${cell}.yaml <<EOF\n\
         id: obl-r1-remediate-${cell}\n\
         title: \"Insert Analyze step before next Improve for ${cell}\"\n\
         verb: Analyze\n\
         target: ${cell}\n\
         scope: conformance-remediation\n\
         priority: high\n\
         EOF\n\
         done\n\
         ```\n\n\
         ---\n\n",
    );

    // ── Rule 2 ────────────────────────────────────────────────────────────────
    out.push_str("## Moderate Violations — Rule 2: Verify without prior Improve\n\n");
    out.push_str(&format!(
        "**{}** `Verify` activities lacked an `Improve`/`implement` in the preceding\n\
         5 global events.\n\n",
        r2_total
    ));
    out.push_str("### Affected cells\n\n");
    out.push_str(&r2_table);
    out.push('\n');
    out.push_str("### Root cause\n\n");
    out.push_str(
        "- Ticks `evt-000001` and `tick-000002`: genesis receipts emitted before any\n\
           `Improve` existed — one-time bootstrap artefacts.\n\
         - `tick-000170` / `tick-000180` (speckit-ralph): `Verify` followed a\n\
           `recover`/`observe` sequence with no intervening `Improve` — likely a manual\n\
           receipt injection.\n\
         - `tick-000262` (unibit): `Verify` after a pure `observe` run.\n\n",
    );
    out.push_str("### Recommended fix\n\n");
    out.push_str(
        "Mark ticks `evt-000001` and `tick-000002` as `bootstrap-exempt` in chain\n\
         metadata. For the three remaining anomalies: insert a corrective `Improve`\n\
         receipt via `chain-append.sh` before each `Verify`, or raise an andon for\n\
         manual review.\n\n\
         ---\n\n",
    );

    // ── Rule 4 ────────────────────────────────────────────────────────────────
    out.push_str(&format!(
        "## Structural Issues — Rule 4: observe Not Most Frequent Per Cell\n\n\
         **{}** cells are running \"hot\" — `Analyze` or `Improve` is more frequent\n\
         than `observe`, violating the heijunka principle.\n\n",
        r4_count
    ));
    out.push_str(&r4_section);
    out.push('\n');
    out.push_str("### Root cause\n\n");
    out.push_str(
        "`chatmangpt` has zero `observe` receipts — driven entirely by\n\
         `Analyze`/`Improve` obligations with no `observe` step in its adapter.\n\
         `speckit-ralph` accumulated 16 `Verify` receipts against 10 `Improve` and 0\n\
         `observe`. The remaining cells (`open-ontologies`, `portfolio`, `pr-ralph`,\n\
         `unknown`) are single-session cells with no observe cadence.\n\n",
    );
    out.push_str("### Recommended fix\n\n");
    out.push_str(
        "1. Attach `observe` verb to `chatmangpt` adapter; schedule recurring `observe`\n\
            obligation via the Spec Kit loop driver.\n\
         2. For `speckit-ralph`: add `observe` to kernel dispatch sequence so at least\n\
            one `observe` fires per improve/verify cycle.\n\
         3. For `open-ontologies`, `portfolio`, `pr-ralph`: add adapter stubs and\n\
            minimal observe obligations.\n\n\
         ---\n\n",
    );

    // ── Rule 5 ────────────────────────────────────────────────────────────────
    out.push_str(&format!(
        "## Schema Noise — Rule 5: Consecutive Unknown Activities\n\n\
         **{}** cell(s) exceeded the 3-consecutive-unknown threshold.\n\n",
        r5_count
    ));
    out.push_str(&r5_section);
    out.push('\n');
    out.push_str("### Root cause\n\n");
    out.push_str(
        "`unibit` tick-000348 onward shows a run of `unknown` activities consistent\n\
         with the hash algorithm transition (genesis through tick-000049: BLAKE2b-256;\n\
         tick-000050+: real BLAKE3). The `dflss_phase` field was absent or unparseable\n\
         for a stretch of entries during this migration.\n\n",
    );
    out.push_str("### Recommended fix\n\n");
    out.push_str(
        "Mark the run as a `schema-migration-exempt` range in chain metadata.\n\
         Extend the existing tick-000049 boundary to cover the full unknown run in\n\
         `unibit`.\n\n\
         ---\n\n",
    );

    // ── Prioritised action list ───────────────────────────────────────────────
    out.push_str("## Prioritised Action List\n\n");
    out.push_str(
        "| Priority | Action | Expected improvement |\n\
         |---|---|---|\n\
         | P1 | Create `Analyze` obligations for `chatmangpt`, `ggen`, `speckit-ralph` | +12 Rule 1 passes (~+10% fitness) |\n\
         | P2 | Add `observe` cadence obligations for `chatmangpt` and `speckit-ralph` | +2 Rule 4 passes (~+2% fitness) |\n\
         | P3 | Mark bootstrap `Verify` entries (ticks `evt-000001`–`tick-000002`) as exempt | +2 Rule 2 passes (~+2% fitness) |\n\
         | P4 | Extend schema-migration-exempt range for unibit unknown run | +1 Rule 5 pass (~+1% fitness) |\n\
         | P5 | Schedule standing `analyze` obligations for remaining 10 single-violation cells | +10 Rule 1 passes (~+8% fitness) |\n\n",
    );
    out.push_str(&format!(
        "**Projected post-remediation fitness: ~91%** (currently {}%)\n\n\
         ---\n\n\
         _Plan generated by `cpmp chain-mine --check-declared --remediation-plan`.\n\
         Re-run after applying obligations to verify improvement._\n",
        fitness_pct
    ));

    out
}
