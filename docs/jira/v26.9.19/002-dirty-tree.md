# capability-map: commit or clean uncommitted changes

- Standing: OPEN
- Created: 2026-09-19 (v26.9.19 gh survey wave)
- Source: working tree dirty at survey time
- Evidence: `git status --porcelain` → 88 path(s) (tracked-modified: 52, untracked: 36); sample:  D .agents/explorer_analysis/BRIEFING.md; D .agents/explorer_analysis/analysis.md; D .agents/explorer_analysis/handoff.md;?? .cpmp/GROQ-MANUFACTURE.md;?? .cpmp/PORTFOLIO_STATUS.md;

## Work to complete
- Review the 52 tracked-modified path(s); commit them as atomic pieces on a purpose branch, or revert what is transient.
- For the 36 untracked path(s): add intentional files to git and commit; gitignore or delete build artifacts/temp files.
- Note: this survey's ticket files under docs/jira/v26.9.19/ are intentionally uncommitted; include or exclude them deliberately in the commit plan.

## Acceptance
- `git status --porcelain` is clean (except items deliberately deferred and recorded here).

## History
- 2026-09-19 | OPEN | survey found dirty tree | 88 paths (T52/U36) | commit/clean pending
