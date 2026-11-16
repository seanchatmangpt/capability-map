//! MCP (Model Context Protocol) stdio server for cpmp.
//!
//! Reads JSON-RPC 2.0 from stdin, writes responses to stdout.
//! Implements the MCP protocol subset needed for tool use:
//!   initialize → server capabilities
//!   tools/list → available tools
//!   tools/call → execute a tool
//!   notifications/initialized → no-op (no response)

use anyhow::Result;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use uuid::Uuid;

// ── tool definitions ─────────────────────────────────────────────────────────

fn tool_definitions() -> Value {
    json!([
        {
            "name": "cpmp_sparql",
            "description": "Run a SPARQL SELECT query against the cpmp capability graph (open-ontologies store).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "SPARQL SELECT query string"
                    }
                },
                "required": ["query"]
            }
        },
        {
            "name": "cpmp_find_capability",
            "description": "Find files and agents implementing a named capability (case-insensitive substring match).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Capability name to search for (e.g. \"Receipt\", \"SPARQL\", \"RDF\")"
                    },
                    "db": {
                        "type": "string",
                        "description": "Path to workspace.sqlite (default: .cpmp/workspace.sqlite)",
                        "default": ".cpmp/workspace.sqlite"
                    }
                },
                "required": ["name"]
            }
        },
        {
            "name": "cpmp_routing_manifest",
            "description": "Return the full capability routing manifest: all capabilities with agent, MCP tool, A2A verb, and description.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "cpmp_graph_stats",
            "description": "Return statistics about the open-ontologies graph store (triple count, classes, individuals).",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "cpmp_discover",
            "description": "Scan a filesystem path, build the capability catalog, and return a receipt summary.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": {
                        "type": "string",
                        "description": "Absolute path to scan"
                    },
                    "groq": {
                        "type": "boolean",
                        "description": "Augment detection with Groq LLM (requires GROQ_API_KEY)",
                        "default": false
                    }
                },
                "required": ["path"]
            }
        },
        {
            "name": "cpmp_ocel_export",
            "description": "Export the OCEL 2.0 event log from a cpmp catalog for pm4py conformance replay.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "db": {
                        "type": "string",
                        "description": "Path to workspace.sqlite catalog (default: .cpmp/workspace.sqlite)",
                        "default": ".cpmp/workspace.sqlite"
                    },
                    "out": {
                        "type": "string",
                        "description": "Output path for the OCEL 2.0 JSON file (default: /tmp/events.jsonocel)",
                        "default": "/tmp/events.jsonocel"
                    }
                }
            }
        }
    ])
}

// ── tool implementations ─────────────────────────────────────────────────────

fn tool_cpmp_sparql(params: &Value) -> Value {
    let query = match params["query"].as_str() {
        Some(q) => q,
        None => return json!({"error": "missing required parameter: query"}),
    };

    match crate::mem::sparql(query, None) {
        Ok(rows) => {
            let result_rows: Vec<Value> = rows.iter().map(|row| {
                let obj: serde_json::Map<String, Value> = row.iter()
                    .map(|(k, v)| (k.clone(), json!(v)))
                    .collect();
                Value::Object(obj)
            }).collect();
            json!({
                "rows": result_rows,
                "count": result_rows.len()
            })
        }
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn tool_cpmp_find_capability(params: &Value) -> Value {
    let name = match params["name"].as_str() {
        Some(n) => n,
        None => return json!({"error": "missing required parameter: name"}),
    };

    let query = crate::mem::q_find_capability(name);

    match crate::mem::sparql(&query, None) {
        Ok(rows) => {
            let results: Vec<Value> = rows.iter().map(|row| {
                json!({
                    "file":       row.get("file").map(|s| s.trim_start_matches("file://")).unwrap_or(""),
                    "capability": row.get("cap").map(String::as_str).unwrap_or(""),
                    "agent":      row.get("agent").map(String::as_str).unwrap_or(""),
                    "mcp_tool":   row.get("tool").map(String::as_str).unwrap_or(""),
                    "confidence": row.get("confidence").map(String::as_str).unwrap_or("")
                })
            }).collect();
            json!({
                "capability": name,
                "results": results,
                "count": results.len(),
                "source": "graph"
            })
        }
        Err(_) => {
            // SQLite fallback
            let db_path = params["db"].as_str().unwrap_or(".cpmp/workspace.sqlite");
            let db = std::path::Path::new(db_path);
            if !db.exists() {
                return json!({
                    "capability": name,
                    "results": [],
                    "count": 0,
                    "note": "graph store unavailable and no SQLite catalog found"
                });
            }
            match crate::db::open(db).and_then(|conn| crate::db::query_capability(&conn, name)) {
                Ok(hits) => {
                    let results: Vec<Value> = hits.iter().map(|h| {
                        json!({
                            "file":       h.file_path,
                            "capability": h.capability,
                            "agent":      "",
                            "mcp_tool":   "",
                            "confidence": ""
                        })
                    }).collect();
                    json!({
                        "capability": name,
                        "results": results,
                        "count": results.len(),
                        "source": "sqlite"
                    })
                }
                Err(e) => json!({"error": e.to_string()}),
            }
        }
    }
}

fn tool_cpmp_routing_manifest(_params: &Value) -> Value {
    // Try graph first
    match crate::mem::sparql(crate::mem::Q_ROUTING_MANIFEST, None) {
        Ok(rows) if !rows.is_empty() => {
            let manifest: Vec<Value> = rows.iter().map(|row| {
                json!({
                    "capability":   row.get("cap").map(String::as_str).unwrap_or(""),
                    "agent":        row.get("agent").map(String::as_str).unwrap_or(""),
                    "mcp_tool":     row.get("tool").map(String::as_str).unwrap_or(""),
                    "a2a_verb":     row.get("a2aVerb").map(String::as_str).unwrap_or(""),
                    "description":  row.get("description").map(String::as_str).unwrap_or("")
                })
            }).collect();
            json!({
                "manifest": manifest,
                "count": manifest.len(),
                "source": "graph"
            })
        }
        _ => {
            // Static taxonomy fallback
            let manifest: Vec<Value> = crate::rdf::CAPABILITY_TAXONOMY.iter().map(|h| {
                json!({
                    "capability":  h.name,
                    "agent":       h.agent_hint,
                    "mcp_tool":    h.mcp_tool,
                    "a2a_verb":    h.a2a_verb,
                    "description": h.description
                })
            }).collect();
            json!({
                "manifest": manifest,
                "count": manifest.len(),
                "source": "static-taxonomy"
            })
        }
    }
}

fn tool_cpmp_graph_stats(_params: &Value) -> Value {
    match crate::mem::stats(None) {
        Ok(stats) => {
            // Normalise into a consistent shape regardless of open-ontologies version
            json!({
                "triples":     stats["triples"].as_u64().or_else(|| stats["triple_count"].as_u64()).unwrap_or(0),
                "classes":     stats["classes"].as_u64().unwrap_or(0),
                "individuals": stats["individuals"].as_u64().unwrap_or(0),
                "raw":         stats
            })
        }
        Err(e) => json!({"error": e.to_string()}),
    }
}

fn tool_cpmp_discover(params: &Value) -> Value {
    let path = match params["path"].as_str() {
        Some(p) => p,
        None => return json!({"error": "missing required parameter: path"}),
    };
    let groq = params["groq"].as_bool().unwrap_or(false);

    let out_dir = format!("/tmp/cpmp-mcp-{}", Uuid::new_v4());

    let mut cmd = std::process::Command::new(
        std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("cpmp"))
    );
    cmd.args(["computer", "discover", path, "--out", &out_dir]);
    if groq {
        cmd.arg("--groq");
    }

    match cmd.output() {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();

            if !output.status.success() {
                return json!({
                    "error": "cpmp computer discover failed",
                    "stderr": stderr,
                    "stdout": stdout
                });
            }

            // Parse key metrics from stdout
            let files_scanned  = parse_metric(&stdout, "files:");
            let capabilities   = parse_metric(&stdout, "capabilities:");
            let receipt_id     = parse_receipt_id(&out_dir);

            json!({
                "files_scanned":       files_scanned,
                "capabilities_found":  capabilities,
                "triples_added":       0,  // not reported by current scanner
                "receipt_id":          receipt_id,
                "out_dir":             out_dir,
                "stdout":              stdout
            })
        }
        Err(e) => json!({"error": format!("failed to launch cpmp: {}", e)}),
    }
}

fn tool_cpmp_ocel_export(params: &Value) -> Value {
    let db  = params["db"].as_str().unwrap_or(".cpmp/workspace.sqlite");
    let out = params["out"].as_str().unwrap_or("/tmp/events.jsonocel");

    let mut cmd = std::process::Command::new(
        std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("cpmp"))
    );
    cmd.args(["capability", "export-ocel", "--db", db, "--out", out]);

    match cmd.output() {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout).to_string();
            let stderr = String::from_utf8_lossy(&output.stderr).to_string();

            if !output.status.success() {
                return json!({
                    "ok":     false,
                    "error":  "cpmp capability export-ocel failed",
                    "stderr": stderr,
                    "stdout": stdout
                });
            }

            // Try to count events in the output file
            let events: u64 = std::fs::read_to_string(out)
                .ok()
                .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                .and_then(|v| {
                    v["ocel:events"].as_object().map(|m| m.len() as u64)
                        .or_else(|| v["events"].as_array().map(|a| a.len() as u64))
                })
                .unwrap_or(0);

            json!({
                "ok":     true,
                "events": events,
                "path":   out,
                "stdout": stdout
            })
        }
        Err(e) => json!({
            "ok":    false,
            "error": format!("failed to launch cpmp: {}", e)
        }),
    }
}

/// Extract an integer metric line like "  files:   42" → 42
fn parse_metric(text: &str, prefix: &str) -> u64 {
    text.lines()
        .find(|l| l.trim_start().starts_with(prefix))
        .and_then(|l| l.split(':').nth(1))
        .and_then(|v| v.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

/// Find the most recent receipt file in <out_dir>/receipts/ and return its id.
fn parse_receipt_id(out_dir: &str) -> String {
    let receipts = std::path::Path::new(out_dir).join("receipts");
    std::fs::read_dir(&receipts)
        .ok()
        .and_then(|mut dir| {
            let mut files: Vec<_> = dir.by_ref()
                .filter_map(|e| e.ok())
                .collect();
            files.sort_by_key(|e| e.file_name());
            files.last().map(|e| e.file_name().to_string_lossy().to_string())
        })
        .unwrap_or_default()
}

// ── JSON-RPC response builders ────────────────────────────────────────────────

fn ok_response(id: &Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id":      id,
        "result":  result
    })
}

fn err_response(id: &Value, code: i64, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id":      id,
        "error": {
            "code":    code,
            "message": message
        }
    })
}

// ── message dispatcher (shared by stdio and HTTP transports) ─────────────────

/// Process a single JSON-RPC 2.0 message string.
/// Returns `Some(response_json)` for requests, `None` for notifications.
pub fn handle_message(raw: &str) -> Option<String> {
    let msg: Value = match serde_json::from_str(raw.trim()) {
        Ok(v)  => v,
        Err(e) => {
            let resp = json!({
                "jsonrpc": "2.0",
                "id":      null,
                "error": {"code": -32700, "message": format!("Parse error: {}", e)}
            });
            return Some(resp.to_string());
        }
    };

    let id     = &msg["id"];
    let method = msg["method"].as_str().unwrap_or("");

    let response_opt: Option<Value> = match method {
        "initialize" => Some(ok_response(id, json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {
                "tools": {}
            },
            "serverInfo": {
                "name":    "cpmp",
                "version": env!("CARGO_PKG_VERSION")
            },
            "instructions": "cpmp: Computer Project Mapping Protocol. Query the capability graph store (~/.open-ontologies/oxigraph/) with SPARQL. Use cpmp_routing_manifest to discover which agent (alphastar/mustar/groq/human) handles each capability. Use cpmp_find_capability to locate files implementing a named capability. Use cpmp_discover to scan a new repo and add it to the persistent memory. Use cpmp_ocel_export to export the OCEL 2.0 event log for pm4py conformance replay."
        }))),

        "notifications/initialized" => {
            // Notification — no response required
            None
        }

        "tools/list" => Some(ok_response(id, json!({
            "tools": tool_definitions()
        }))),

        "tools/call" => {
            let tool_name = msg["params"]["name"].as_str().unwrap_or("");
            let arguments = &msg["params"]["arguments"];

            let result = match tool_name {
                "cpmp_sparql"           => tool_cpmp_sparql(arguments),
                "cpmp_find_capability"  => tool_cpmp_find_capability(arguments),
                "cpmp_routing_manifest" => tool_cpmp_routing_manifest(arguments),
                "cpmp_graph_stats"      => tool_cpmp_graph_stats(arguments),
                "cpmp_discover"         => tool_cpmp_discover(arguments),
                "cpmp_ocel_export"      => tool_cpmp_ocel_export(arguments),
                other => json!({"error": format!("unknown tool: {}", other)}),
            };

            Some(ok_response(id, json!({
                "content": [
                    {
                        "type": "text",
                        "text": serde_json::to_string_pretty(&result)
                                    .unwrap_or_else(|_| result.to_string())
                    }
                ]
            })))
        }

        other => Some(err_response(id, -32601, &format!("Method not found: {}", other))),
    };

    response_opt.map(|v| v.to_string())
}

// ── stdio serve loop ──────────────────────────────────────────────────────────

pub fn run() -> Result<()> {
    let stdin  = io::stdin();
    let stdout = io::stdout();

    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }

        if let Some(resp) = handle_message(&line) {
            let mut out = stdout.lock();
            writeln!(out, "{}", resp)?;
            out.flush()?;
        }
    }

    Ok(())
}

// ── HTTP serve loop ───────────────────────────────────────────────────────────

pub fn run_http(port: u16) -> Result<()> {
    use std::net::TcpListener;

    let listener = TcpListener::bind(format!("127.0.0.1:{}", port))?;
    eprintln!("[cpmp serve] HTTP MCP server listening on http://127.0.0.1:{}/mcp", port);
    eprintln!("[cpmp serve] POST JSON-RPC 2.0 to /mcp");

    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                std::thread::spawn(move || {
                    if let Err(e) = handle_http_connection(stream) {
                        eprintln!("[cpmp serve] HTTP error: {}", e);
                    }
                });
            }
            Err(e) => eprintln!("[cpmp serve] accept error: {}", e),
        }
    }
    Ok(())
}

fn handle_http_connection(mut stream: std::net::TcpStream) -> Result<()> {
    use std::io::{Read, Write, BufReader, BufRead};

    let mut reader = BufReader::new(stream.try_clone()?);

    // Read request line (e.g. "POST /mcp HTTP/1.1")
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;

    // Read headers until blank line
    let mut content_length = 0usize;
    loop {
        let mut header = String::new();
        reader.read_line(&mut header)?;
        if header == "\r\n" || header == "\n" || header.is_empty() {
            break;
        }
        if header.to_ascii_lowercase().starts_with("content-length:") {
            content_length = header
                .split(':')
                .nth(1)
                .unwrap_or("0")
                .trim()
                .parse()
                .unwrap_or(0);
        }
    }

    // Read body
    let mut body = vec![0u8; content_length];
    reader.read_exact(&mut body)?;

    // Dispatch through shared JSON-RPC handler
    let response_body = handle_message(&String::from_utf8_lossy(&body))
        .unwrap_or_else(|| {
            r#"{"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}"#
                .to_string()
        });

    // Write HTTP response
    let http_response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n{}",
        response_body.len(),
        response_body
    );
    stream.write_all(http_response.as_bytes())?;
    Ok(())
}
