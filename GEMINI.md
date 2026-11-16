# GROQ.md — cpmp v30.1.1 (LLM Integration)

Working directory: `/Users/sac/capability-map`

## Project

`cpmp` (Computer Project Mapping Protocol) is a Rust CLI that scans codebases and emits RDF graphs, SQLite databases, and BLAKE3 receipts. Build with `cargo build`. Verify with `cargo check` (must produce 0 errors). Never run `cargo clean`.

Manufactured via Groq's `openai/gpt-oss-20b` model (Phase 0-4 implementation).

## First Law

No movable part executes without `canon_basis[]`. Every capability rule must carry doctrinal basis (scripture or AA tradition reference).

## Module Map

| File | Purpose |
|------|---------|
| `src/main.rs` | CLI dispatcher (clap) |
| `src/scanner.rs` | Filesystem traversal; returns `ScanReceipt` |
| `src/models.rs` | All shared types: `FileEntry`, `Symbol`, `DetectedCapability`, `ScanReceipt`, `CapabilityCell` |
| `src/receipt.rs` | BLAKE3 hashing; `generate_receipt`, `finalise_receipt`, `verify_no_deletion` |
| `src/capability.rs` | Keyword detection driven by `CANON_REGISTRY` |
| `src/canon.rs` | `CANON_REGISTRY` — 29 terms with `canon_basis[]` |
| `src/symbol.rs` | Regex symbol extraction; `kind = "fn"` |
| `src/rdf.rs` | RDF graph builder; PROV-O, DCAT, SPDX, SKOS only |
| `src/db.rs` | SQLite; 11+ tables; `open()` creates schema |
| `src/gates.rs` | Gall Checkpoints GL-0..GL-4 |
| `src/gall_cap.rs` | 10-layer GALL-CAP evaluator; `evaluate_cell()` |
| `src/manifold.rs` | Consequence manifold; co-occurrence graph |
| `src/classification.rs` | `Category` enum + `classify()` |
| `src/projection.rs` | Data transformation layer |
| `src/cmds/` | CLI subcommand handlers |

## Key Constraints

- All RDF predicates must use public W3C vocabularies (PROV-O, DCAT, SPDX, SKOS, DCTerms)
- `FileEntry.path` is `PathBuf` — use `.to_string_lossy()` when writing to SQLite/TOML
- `ScanReceipt` (not `Receipt`) — use the canonical name everywhere
- `ScanReceipt.root_hash` (not `aggregate_hash`)
- Symbol kind field must be `"fn"` not `"function"`
- Tests in `tests/integration_tests.rs` use real filesystem + SQLite (no mocks)

## Groq API Integration

- **Model:** `openai/gpt-oss-20b` (fixed, no routing by phase)
- **Endpoint:** `https://api.groq.com/openai/v1/chat/completions`
- **Auth:** Requires `GROQ_API_KEY` in `~/.env` or `~/.env.local`
- **Wrapper:** `scripts/gemini-invoke.sh` (now Groq API client)
- **Timeout:** 600 seconds per phase
- **Retry:** Automatic on empty output or API failure

## Verification

After any change:
```bash
cargo check          # 0 errors required
cargo test           # target: all tests pass
```

See `.cpmp/GROQ-MANUFACTURE.md` for manufacture workflow details.
