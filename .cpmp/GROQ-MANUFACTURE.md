# cpmp v30.1.1 — Groq Manufacture System

This directory contains the configuration and prompts for driving cpmp v30.1.1 implementation through the Groq API using openai/gpt-oss-20b.

## Architecture

```
cpmp-manufacture.sh (orchestrator)
  ↓
  ├─ Phase Discovery (portfolio scanning)
  │   cpmp computer discover ~/{100+ projects}
  │   └─ Output: Master receipt chain + capability inventory
  │
  └─ Phases 0-4 (cpmp v30.1.1 implementation)
      └─ scripts/gemini-invoke.sh (Groq API wrapper)
          └─ Groq API (https://api.groq.com/openai/v1/chat/completions)
              ├─ All phases: openai/gpt-oss-20b (consistent, fast)
              └─ Fallback: openai/gpt-oss-20b (same model, retry on failure)
```

## Quick Start

### Prerequisites

Add to `~/.env` or `~/.env.local`:
```bash
GROQ_API_KEY=gsk_YOUR_KEY_HERE
```

### Portfolio Discovery (prerequisite)

```bash
chmod +x scripts/*.sh
scripts/cpmp-manufacture.sh --phase phase-discovery-portfolio
```

This scans ~/100+ projects and builds a master capability inventory. Output:
- `.cpmp/portfolio-manifest.json` — list of all projects scanned
- `.cpmp/portfolio-receipt-chain.toml` — master receipt with no-deletion verification
- `.cpmp/PORTFOLIO_CAPABILITY_INVENTORY.md` — human-readable inventory
- `.cpmp/capability-index.json` — machine-readable capability index
- `.cpmp/PORTFOLIO_STATUS.md` — summary statistics

This creates the portfolio-wide **Silent Loss Detection** baseline.

### Phase 0 (Foundation)

```bash
scripts/cpmp-manufacture.sh --phase phase-0
```

Runs Foundation phase (compilation fixes). Output goes to `.cpmp/groq-outputs/`.

Verify with:
```bash
cargo check   # should produce 0 errors
cargo test    # may still fail on integration tests
```

### All Phases (Discovery + cpmp v30.1.1)

```bash
scripts/cpmp-manufacture.sh --all
```

Runs: Discovery → Phase 0 → 1 → 2 → 3 → 4 sequentially.

### cpmp v30.1.1 Only (skip discovery)

```bash
scripts/cpmp-manufacture.sh --all-cpmp
```

Runs Phase 0 → 1 → 2 → 3 → 4 (skips portfolio discovery).

### Dry Run

```bash
CPMP_GEMINI_DRY_RUN=1 scripts/cpmp-manufacture.sh --phase phase-0
```

Shows what would be run without invoking Groq.

## Model Routing

All phases use `openai/gpt-oss-20b` via Groq's OpenAI-compatible endpoint:

| Phase | Model | Reason |
|-------|-------|--------|
| Discovery: Portfolio | openai/gpt-oss-20b | Portfolio manifest + batched scanning orchestration |
| 0: Foundation | openai/gpt-oss-20b | Compilation fixes, straightforward code changes |
| 1: Canon Registry | openai/gpt-oss-20b | Structured data, static registry definition |
| 2: Receipts/Checkpoints | openai/gpt-oss-20b | Crypto hashes, moderate complexity |
| 3: GALL-CAP | openai/gpt-oss-20b | 10-layer evaluator, architectural logic |
| 4: Manifolds | openai/gpt-oss-20b | Graph construction, deterministic algorithm |

Fallback is always `openai/gpt-oss-20b` if primary fails or produces empty output.

## Prompts

Each phase has a detailed prompt file in `.cpmp/prompts/`:

- `phase-0-foundation.txt` — 9 sub-tasks for compilation
- `phase-1-canon.txt` — Frozen canon registry with 29 terms
- `phase-2-receipt.txt` — 7 crypto hash fields + 5 Gall Checkpoints
- `phase-3-gall-cap.txt` — 10-layer GALL-CAP evaluator
- `phase-4-manifold.txt` — Consequence manifold topology

Each prompt includes:
- Exact file changes required
- Line-by-line modifications
- Success criteria
- Implementation notes

## Outputs

All Groq responses are written to `.cpmp/groq-outputs/`:

```
groq-outputs/
  phase-0-foundation/
    phase-0-output.md     (Groq response)
    phase-0-stderr.txt    (invocation log + raw API response)
  phase-1-canon/
    ...
  manufacture.log         (overall progress log)
```

Review these to understand how each phase was implemented, or to troubleshoot if the model's code needs adjustment.

## Integration with Plan

The plan file at `/Users/sac/.claude/plans/cpmp-v30-1-1-sharded-steele.md` is the authoritative source for what each phase should accomplish. The prompts are derived from it.

If you need to modify a phase:
1. Update the plan file first
2. Update the corresponding prompt
3. Re-run that phase

## Post-Implementation

After all phases complete:

```bash
cargo test                # 10 tests should pass
cargo run -- computer discover fixtures/tiny-repo --out /tmp/test-cpmp
cargo run -- graph validate /tmp/test-cpmp/catalog/cpmp-catalog.ttl
cargo run -- policy check --catalog /tmp/test-cpmp/catalog
```

Verify all 13 v30.1.1 Definition of Done gates pass (documented in the plan).

## Token Budget

### Discovery Phase
- Portfolio scanning orchestration: ~2K-4K tokens
- Manifest generation + batching strategy: ~1K tokens
- Receipt merging + portfolio reporting: ~1K tokens
- **Discovery total: ~4K-6K tokens**

### cpmp v30.1.1 Implementation
- Phase 0 (compilation): ~3K-5K tokens
- Phase 1 (canon): ~2K-3K tokens
- Phase 2 (receipts): ~2K-3K tokens
- Phase 3 (GALL-CAP): ~5K-8K tokens
- Phase 4 (manifold): ~2K-3K tokens
- **Implementation total: ~14K-22K tokens**

**Grand total: ~20K-30K tokens for discovery + full v30.1.1 implementation.**

This includes:
- Scanning 100+ projects for capabilities (using cpmp's own scanning engine)
- Building a master receipt chain across the portfolio
- Implementing full cpmp v30.1.1 with all 13 DoD gates

Groq's API returns token usage in every response (`prompt_tokens`, `completion_tokens`).

## Environment Variables

```bash
CPMP_GEMINI_DRY_RUN=1           # Simulate without calling Groq
CPMP_GROQ_MODEL=...             # Override model (default: openai/gpt-oss-20b)
CPMP_GROQ_FALLBACK=...          # Override fallback model (default: openai/gpt-oss-20b)
GROQ_API_KEY=...                # Groq API key (required)
```

## API Details

- **Endpoint:** `https://api.groq.com/openai/v1/chat/completions`
- **Auth:** `Authorization: Bearer $GROQ_API_KEY`
- **Request format:** OpenAI-compatible JSON (role/content messages)
- **Response format:** OpenAI-compatible JSON with usage metrics
- **Timeout:** 600 seconds per request

## References

- Plan: `/Users/sac/.claude/plans/cpmp-v30-1-1-sharded-steele.md`
- Orchestrator: `scripts/cpmp-manufacture.sh`
- API wrapper: `scripts/gemini-invoke.sh` (now uses Groq)
- Config: `.mcp.json`
