# capability-map migration plan v26.11.16

Standing: UNVERIFIED

## Identity
- Path: /Users/sac/capability-map
- Remote: https://github.com/seanchatmangpt/capability-map.git
- Branch@sha: main@69584b9 (origin/main), last 2026-07-31, 4 commits
- Size: 153 MB
- Languages/build: Rust (Cargo.toml/Cargo.lock), Justfile; GEMINI.md, PROJECT.md
- Nested repos: none

## Observed state
- Dirty 0, untracked 179: all under `.cpmp/` — gemini-outputs/, find_projects*.py,
  generate_manifest.py, portfolio-manifest.json, GROQ-MANUFACTURE.md, PORTFOLIO_STATUS.md, and
  `.cpmp/workspace.sqlite` (local scan database).
- ahead 0 / behind 0, stash 0. Extra branch modep/preserve-20260926T1931Z-capmap (pushed).
- No target/ dir present.

## What it is
cpmp (Computer Project Mapping Protocol): a read-only Rust surveyor that catalogs projects,
symbols and capabilities into RDF + SQLite with BLAKE3 receipts.

## Classification
WARM (census).

## Migration risk
MEDIUM. `.cpmp/` holds 179 untracked files including a portfolio manifest and SQLite workspace
that are machine-specific scan output; the Python helper scripts and Gemini outputs are not
reproducible without re-running.

## Recommended action
COMMIT-PUSH
1. DECISION: is `.cpmp/` output (scan of this machine) worth keeping? If yes, commit scripts +
   markdown; keep `workspace.sqlite` and gemini-outputs/ out via `.gitignore`.
2. `cd /Users/sac/capability-map && git add .cpmp/*.py .cpmp/*.md .cpmp/portfolio-manifest.json`
3. `git commit -m "cpmp: portfolio discovery scripts and manifest" && git push origin main`
4. `rm -rf target` (if present); optionally `rsync -a .cpmp/ <archive>/capability-map-cpmp/`
5. Clone fresh on new machine.

## First commands on the new machine
`cargo check && just --list`

## See Also
- ../v26.9.19/
- /Users/sac/docs/jira/v26.11.16/README.md
