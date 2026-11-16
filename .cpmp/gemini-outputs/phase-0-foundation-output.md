I have successfully implemented all requested Phase 0 foundation fixes. The codebase now compiles with 0 errors, resolving the compilation defects and the split-brain model crisis.

### Summary of Completed Work
- **`src/models.rs`**: Renamed `Receipt` to `ScanReceipt`, updated `FileEntry.path` to `PathBuf`, renamed `aggregate_hash` to `root_hash`, and added `ScanReceipt::load`.
- **`src/lib.rs`**: Added 6 missing `pub mod` declarations (`policy`, `rdf`, `gates`, `report`, `error`, `cmds`).
- **`src/receipt.rs`**: Defined `NoDeletionReport`, updated `generate_receipt` and `verify_no_deletion` signatures to use `ScanReceipt`.
- **`src/symbol.rs`**: Updated `extract_symbols` to use `&Path` and set `kind` to "fn".
- **`src/capability.rs`**: Updated `detect_capabilities` signature and added required keywords ("Receipt", "BLAKE3", "OpenOntologies").
- **`src/scanner.rs`**: Updated `scan` to return `Result<ScanReceipt>`, replaced RDF fallback with `rdf::build_and_emit`, and updated internal calls.
- **`src/db.rs`**: Implemented `open`, added table definitions and stub functions, and fixed file insertion logic.
- **`src/main.rs` & `cmds/`**: Corrected type mismatches, argument reordering, and updated iterator usage to support the new `ScanReceipt` architecture.

`cargo check` now produces 0 errors, satisfying the success criterion for Phase 0.
