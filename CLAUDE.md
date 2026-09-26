# CLAUDE.md

This file provides guidance to Claude Code when working with code in this repository.

---

# capability-map (cpmp) — Portfolio Capability Intelligence Layer

`cpmp` is the capability intelligence CLI for the speckit-ralph portfolio OS. It scans 30+ repos under `/Users/sac/`, extracts capabilities, symbols, and dependencies, loads them into an Oxigraph RDF graph store (via `open-ontologies`), and surfaces conformance, gaps, and obligations back to the portfolio kernel. It is a T2 cell in `.portfolio/registry.yaml`.

Current size: ~20,000+ lines of Rust, 20+ top-level commands.

---

## Build & Install

```bash
cargo build                              # debug (used by smoke.sh)
cargo build --release                    # release
cp target/release/cpmp ~/.local/bin/cpmp # install
cargo run -- self-update                 # build release + install in one step
```

**Always run before committing:**
```bash
bash scripts/smoke.sh                    # 7 checks: build, scan, outputs, caps, receipt, no-deletion, enterprise doctor
cargo test                               # unit + integration tests (fixture: fixtures/tiny-repo/)
```

---

## Architecture: Key Modules

| Module | Purpose |
|---|---|
| `scanner.rs` | Filesystem walk (`ignore` crate, respects `.gitignore`), BLAKE3 hashing, binary skip, incremental mode, OCEL emission, graph store load |
| `capability.rs` | Keyword detection from static taxonomy + optional Groq LLM augmentation (`GROQ_API_KEY`) |
| `rdf.rs` | Oxigraph triple emission: SPDX files, SKOS capabilities, PROV-O scan activity. Contains `CAPABILITY_TAXONOMY` static slice and `file_iri()` |
| `mem.rs` | `open-ontologies` CLI wrapper: `load_ttl()`, `sparql()`, `bindings()`, `stats()`, `default_data_dir()` |
| `db.rs` | SQLite (`rusqlite` bundled): 11 tables — `files`, `symbols`, `capabilities`, `scan_runs`, `receipts`, `repositories`, `capability_transitions`, `ocel_events`, `dependencies`, `tests`, `docs`, `patterns`, `classifications` |
| `chain_mine.rs` | speckit-ralph `chain.json` → OCEL 2.0 JSON → pm4py conformance |
| `conformance.rs` | pm4py POWL discovery + token-based replay via Python subprocess; writes fitness scores back to SQLite + graph store |
| `cpk.rs` | DfLSS Cpk indices: USL=1.0, LSL=0.5; sigma_level = 3×Cpk; capable = Cpk ≥ 1.33 |
| `search.rs` | Groq semantic search over capability graph; keyword fallback when `GROQ_API_KEY` absent |
| `ci.rs` | CI gate: 5 checks (freshness, regression, conformance, gaps, lost caps) → exit 0/1 |
| `obligation.rs` | `portfolio.obligation.v2` JSON writer → speckit-ralph queue |
| `recommend.rs` | 5-rule ranked recommendations: gaps, missing replay, stale scans, capped repos, missing cells |
| `dashboard.rs` | Single-command portfolio overview: graph stats, scan quality, top capabilities, co-occurrence |
| `watch.rs` | mtime polling auto-rescan with optional `--groq` augmentation |
| `export.rs` | CSV/JSONL/JSON export: `capabilities | portfolio | ocel` |
| `receipt.rs` / `report.rs` | BLAKE3 receipt generation, no-deletion verification, Markdown reports |
| `cpk.rs` | DfLSS Cpk process capability indices |
| `cmds/` | Subcommand handlers: `computer`, `graph`, `capability`, `summary`, `report`, `enterprise`, `portfolio`, `serve` (MCP server, stdio + HTTP) |

---

## Command Surface (20+ commands)

```
cpmp computer discover <paths> [--out .cpmp] [--groq] [--incremental] [--max-files N]
cpmp receipt <args>            # list, verify-no-deletion
cpmp graph <args>              # validate, load, query, version, drift
cpmp capability <args>         # detect, audit, gap, taxonomy
cpmp summary <args>            # catalog statistics
cpmp report <args>             # Markdown generation
cpmp enterprise <args>         # doctor, health checks
cpmp portfolio <args>          # cross-repo operations
cpmp serve [--http] [--port N] # MCP server (JSON-RPC 2.0)
cpmp search "<query>" [--files] [--limit N]
cpmp watch <path> [--groq]
cpmp export capabilities|portfolio|ocel [--format csv|jsonl|json]
cpmp self-update               # cargo build --release + install
cpmp scan-quality [--manifest .cpmp/portfolio.toml]
cpmp chain-mine <chain.json> [--replay] [--check-declared] [--verbose]
cpmp recommend [--high-only]
cpmp dashboard
cpmp graph-refresh [--include-fitness-placeholders]
cpmp obligation-push gaps|conformance|recommend|all [--dry-run]
cpmp ci <path> [--min-conformance 70] [--strict] [--chain <path>]
```

---

## Hard Invariants

1. **Never write `chain.json` directly** — pipe through `chain-append.sh` in speckit-ralph.
2. **`--groq` requires `GROQ_API_KEY`** — read from environment (no auto-load from `~/.env`; caller must export it). Falls back to keyword search if absent.
3. **Graph store path uses absolute HOME expansion** — always call `mem::default_data_dir()` or `mem::expand_data_dir()`, never pass raw `~/.open-ontologies`.
4. **Binary files are skipped** — `is_likely_binary(path, &first_bytes)` in `scanner.rs` must remain the gate; never remove it.
5. **All `file://` IRIs must use `file_iri()`** — percent-encodes spaces and special chars in `rdf.rs:326`.
6. **`mem::sparql()` returns custom open-ontologies format** — use `mem::bindings()` to parse, not raw JSON indexing. Handles both custom `{"results":[...]}` and SPARQL 1.1 `{"results":{"bindings":[...]}}`.
7. **Non-deletion**: scanner is read-only; no writes to scanned directories.
8. **Public vocabulary only**: RDF predicates use PROV-O, DCAT, SPDX, SKOS, DCTerms, DOAP.

---

## Common Development Patterns

**Add a new command:**
1. Add variant to `Commands` enum in `src/main.rs`
2. Add dispatch arm in `main()`
3. Implement in `src/cmds/<name>.rs` or `src/<name>.rs`
4. If new module under `src/`: add `pub mod name;` to `src/lib.rs`

**Add a capability to the taxonomy:**
1. Add a `CapabilityHint` entry to `CAPABILITY_TAXONOMY` in `src/rdf.rs` — all 6 fields required: `name`, `description`, `agent_hint`, `mcp_tool`, `a2a_verb`, plus keyword list
2. Run `cpmp graph-refresh` to push routing triples to the graph store
3. Re-scan affected repos: `cpmp computer discover <path>`

**Debug graph store queries:**
```bash
cpmp graph-store-status                                  # path, existence, triple count
open-ontologies ontology sparql \
  --data_dir "$HOME/.open-ontologies" \
  --sparql_query "SELECT ?s ?p ?o WHERE { ?s ?p ?o } LIMIT 5"
```

**Debug a failing scan:**
```bash
cargo run -- computer discover fixtures/tiny-repo --out /tmp/cpmp-debug
cat /tmp/cpmp-debug/reports/capability_inventory.json | python3 -m json.tool | head -40
```

**Run conformance replay manually:**
```bash
cpmp chain-mine /Users/sac/speckit-ralph/.portfolio/chain.json \
  --out /tmp/chain-events.jsonocel --replay --verbose
```

---

## Graph Store

- **Location:** `~/.open-ontologies/oxigraph/`
- **Managed by:** `open-ontologies` CLI at `~/.local/bin/open-ontologies` (v5.6.2+)
- **Queries:** `cpmp` shells out to `open-ontologies ontology sparql --data_dir <abs-path>`
- **Load:** each `cpmp computer discover` run calls `mem::load_ttl()` to accumulate triples cross-session
- **Current scale:** ~1.1M triples from 10 portfolio repos

---

## Portfolio Integration

- **Adapter:** `/Users/sac/speckit-ralph/adapters/capability-map.sh`
- **Registry:** T2 cell — `id: capability-map` in `.portfolio/registry.yaml`
- **Push obligations:** `cpmp obligation-push conformance --queue-dir /Users/sac/speckit-ralph/.portfolio/queue/pending`
- **CI gate:** `cpmp ci /path/to/repo --chain /Users/sac/speckit-ralph/.portfolio/chain.json`

---

## Testing

```bash
bash scripts/smoke.sh        # 7-step integration smoke (uses fixtures/tiny-repo/)
cargo test                   # unit + integration tests
cargo test -- --nocapture    # verbose test output
```

Tests use `tempfile::TempDir` for isolation. Fixture at `fixtures/tiny-repo/` contains real code with Receipt and Refusal patterns that smoke.sh checks for.

---

## Key Files

| File | Role |
|---|---|
| `src/main.rs` | CLI dispatcher; all `Commands` variants and dispatch arms |
| `src/lib.rs` | Public module declarations |
| `src/scanner.rs` | Core scan pipeline orchestrator |
| `src/rdf.rs` | `CAPABILITY_TAXONOMY`, `file_iri()`, all RDF emission |
| `src/mem.rs` | open-ontologies integration, `bindings()` parser |
| `src/db.rs` | SQLite schema (11 tables), `ocel_events` Jidoka conformance table |
| `src/conformance.rs` | pm4py POWL replay subprocess |
| `src/cpk.rs` | DfLSS Cpk with USL=1.0, LSL=0.5 |
| `fixtures/tiny-repo/` | Smoke + integration test fixture |
| `scripts/smoke.sh` | Pre-commit gate (run before every commit) |
