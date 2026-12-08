# capability-map (cpmp)

`capability-map` is the repository for **cpmp**, the Computer Project Mapping Protocol: a local, read-only
surveyor that walks a directory tree, hashes every file with BLAKE3, extracts symbols and capability
keywords, and writes a scan receipt, a SQLite cache, two Markdown report stubs and a Turtle catalog under an
output directory. The crate manifest describes it as "Computer Project Mapping Protocol — local
project/capability surveyor backed by Open Ontologies" (`Cargo.toml`, `[package]`, version 0.1.0, MIT).
The CLI entry point names itself `cpmp` (`src/main.rs`, `Cli`, `Commands`).

The repository is early and partially wired. The binary described by `Cargo.toml` exposes two commands; the
enterprise, graph, policy and portfolio commands described under `docs/enterprise/` exist only as source
files that are not compiled at HEAD; the tenant and audit commands appear only in the docs and have no
source at HEAD (see "What is compiled at HEAD" below).

## Install

Install the binary from the checkout into `~/.cargo/bin` with cargo's `install --path .`.

The integration test `test_catalog_ttl_validates_with_open_ontologies` shells out to an
`open-ontologies` binary and panics if it is absent (`tests/integration_tests.rs`), so install that tool
separately if you intend to run the full test file.

## Quick start

The commands below are the complete CLI at HEAD (`src/main.rs`, `enum Commands` and `enum ComputerCommands`).

```bash
# Scan one or more paths (read-only); output defaults to ./.cpmp
cpmp computer discover ~/my-projects --out ~/.cpmp

# Compare two scan receipts and fail if any path present in --before is missing from --after
cpmp verify-no-deletion --before ~/.cpmp/receipts/scan_<id>.toml --after ~/.cpmp/receipts/scan_<id2>.toml
```

`scanner::scan` (`src/scanner.rs`) never writes inside the scanned paths; it writes only under `--out`.
Each file is hashed with `blake3::hash` over its bytes, and `receipt::generate_receipt` (`src/receipt.rs`)
aggregates the per-file hashes into `aggregate_hash`.

## Output written per scan

Paths are relative to the `--out` directory. The list is what `src/scanner.rs` and `src/projection.rs`
write at HEAD; the earlier README revision listed more files than the code produces.

| Path | Written by | Content at HEAD |
|------|------------|-----------------|
| `receipts/scan_<uuid>.toml` | `receipt::generate_receipt` | TOML `Receipt`: id, timestamp, aggregate_hash, file_count, total_bytes, per-file entries |
| `workspace.sqlite` | `db::init_db`, `db::insert_*` | Tables `files`, `symbols`, `capabilities` |
| `reports/CAPABILITY_INVENTORY.md` | `projection::generate_reports` | Header line only |
| `reports/PROJECT_ATLAS.md` | `projection::generate_reports` | Header line only |
| `catalog/cpmp-catalog.ttl` | `projection::generate_rdf_fallback` | Minimal Turtle: a `prov:Activity` for the scan id |

Not written at HEAD: `cpmp-catalog.nq`, `cpmp-shapes.ttl`, `PATTERN_ATLAS.md`, `capability_inventory.json`,
`symbol_index.json`, `file_inventory.json`. The unwired emitters live in `src/rdf.rs` (`.nq`, shapes),
`src/report.rs` (`PATTERN_ATLAS.md`) and `src/cmds/computer.rs` (`capability_inventory.json`); nothing in
`src/` emits the other two JSON files.

## What is compiled at HEAD

`src/lib.rs` declares eight modules: `scanner`, `receipt`, `symbol`, `capability`, `classification`, `db`,
`projection`, `models`. `src/main.rs` uses `scanner` and `receipt`. The other 28 `.rs` files under `src/`
(including `src/cmds/*` and `src/rdf.rs`) are present in the tree but not reachable from `lib.rs` or
`main.rs`, so they do not compile into the crate. Among them are the implementations the
`docs/enterprise/` set assumes: `gates.rs`, `policy.rs`, `export.rs`, `dashboard.rs`, `watch.rs`,
`cmds/enterprise.rs`, `cmds/graph.rs`, `cmds/portfolio.rs`, `cmds/serve.rs`.

By inspection, `tests/integration_tests.rs` also does not match the compiled crate at HEAD: it imports
`cpmp::rdf` and expects `scanner::scan` to return a `Receipt`, while `src/lib.rs` has no `rdf` module and
`scanner::scan` returns `anyhow::Result<()>`. `PROJECT.md` lists the reconciliation as milestones M1 to M6,
all marked PLANNED at HEAD. This was not verified by running the suite (read-only lane).

`scripts/smoke.sh` exercises `enterprise doctor`, `receipt verify-no-deletion` and
`reports/capability_inventory.json`, none of which exist in the compiled CLI or output set above; expect it
to fail against a HEAD build.

## Build and test

Recipes in the `Justfile` at HEAD: `build`, `build-release`, `test`, `test-full` (`--all-features`),
`polish` (fmt, then clippy with `-D warnings`), `doc` (`--no-deps`), `clean`, and `ci` (which runs
`polish` then `test-full`). Every recipe except `ci` runs cargo subcommands (`polish` runs `fmt` then
`clippy`); `ci` only chains the other two recipes. Invoke them through `just` with the recipe name.

`tests/integration_tests.rs` holds 8 `#[test]` functions over `fixtures/tiny-repo` (same file,
`grep -c '#\[test\]'` gives 8). Four of them call `scanner::scan`
(`git show HEAD:tests/integration_tests.rs | rg -c 'scanner::scan\('` gives 4) and check the receipt,
catalog files, vocabulary IRIs, open-ontologies validation and policy checks; the other four build
receipts directly through `receipt::generate_receipt` to test no-deletion verify, or call
`symbol::extract_symbols` and `capability::detect_capabilities` directly.

## Hard laws (design intent)

From `CLAUDE.md` and `docs/enterprise/ENTERPRISE_DEFINITION_OF_DONE.md`; non-deletion and real hashes are
enforced by the compiled code, the rest by modules that are not yet wired in.

1. Non-deletion: scan commands write only under `--out`, never inside scanned directories.
2. Public vocabulary only: RDF predicates come from PROV-O, DCAT, SPDX, SKOS, DCTerms or similar.
3. Real hashes: every checksum is BLAKE3 of the file's bytes.
4. Gate admission: data reaches the graph store only through validate, load, SHACL, version.
5. Receipt evidence: every scan produces a receipt with an aggregate BLAKE3 hash.

## Dependencies

From `Cargo.toml` `[dependencies]`: `blake3` (hashing), `ignore` and `walkdir` (traversal), `rusqlite` with
`bundled` (local cache), `oxigraph` (RDF; used by the unwired `src/rdf.rs`), `clap` with `derive` (CLI),
`serde` / `serde_json` / `toml` (serialization), `chrono`, `uuid`, `regex`, `comfy-table`, `sha2`, `hex`,
`anyhow`, `thiserror`. Dev dependencies: `tempfile`, `assert_cmd`, `predicates`.

## Layout

| Path | Content |
|------|---------|
| `src/main.rs`, `src/lib.rs` | Compiled CLI and library surface |
| `src/scanner.rs`, `src/receipt.rs`, `src/db.rs`, `src/projection.rs` | Compiled scan pipeline |
| `src/cmds/`, `src/rdf.rs`, `src/gates.rs`, `src/policy.rs` and others | Source not declared in `lib.rs` at HEAD |
| `tests/integration_tests.rs` | 8 integration tests over `fixtures/tiny-repo` |
| `fixtures/tiny-repo/` | Minimal fixture repository scanned by the tests |
| `docs/enterprise/` | 12 design documents: architecture, policy packs, tenancy, authz, audit, retention, DoD |
| `docs/dev/GALL_CAP_ARCHITECTURE.md` | Capability admissibility layer notes |
| `docs/jira/`, `docs/swarm/` | Migration notes and a swarm receipt |
| `.cpmp/` | Committed scan output from earlier runs (catalogs, receipts, prompts, Gemini logs) |
| `.agents/`, `.chatmangpt/namespace.toml`, `.mcp.json` | Agent run notes, namespace binding, MCP server config |
| `PROJECT.md`, `CLAUDE.md`, `GEMINI.md`, `MANUFACTURE-START.md` | Plan, agent guidance, and manufacture-driver notes |

`.cpmp/` holds 160 of the 280 tracked files (`git ls-tree -r --name-only HEAD | grep -c '^\.cpmp/'`), which
is why Turtle and TOML dominate any raw line count of the tree.

## Repository status

| Field | Value |
|-------|-------|
| As-of commit | `e72995e68e` (`git -C /Users/sac/capability-map rev-parse HEAD` gives e72995e68e94b15947ca80d1544dbce1eb2cbb03) |
| Branch | `main` |
| Primary language | Rust: 10063 lines in `.rs` (`git ls-files '*.rs' \| grep -v '^fixtures/' \| grep -v '^.cpmp/' \| xargs wc -l \| tail -1`) |
| Active source lines | 10063 `.rs` (same command); next: 1603 `.py` lines (1388 under `.agents/`, 215 under `.cpmp/`; `git ls-tree -r --name-only HEAD \| grep '\.py$'` blobs piped through `wc -l`); 329 `.sh` lines under `scripts/` (same method, 3 files) |
| Data lines, not source | `.ttl` 560278 and `.toml` 375543 lines (`git ls-files '*.<ext>' \| xargs wc -l`); every `.ttl` and all but 757 `.toml` lines sit under `.cpmp/` |
| Last commit | 2026-12-05T21:53:21-08:00 (`git log -1 --format=%cI`); `README.md` last changed 2026-05-27 |
| Status | active |
| Evidence | HEAD is 3 days before 2026-12-08; 6 commits total (`git rev-list --count HEAD`); HEAD subject is "chore: preserve in-flight work (sweep 2026-12-05)" |
