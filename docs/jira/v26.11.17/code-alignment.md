# code-alignment — capability-map v26.11.17

Standing: PASS

## Identity
- Path: `/Users/sac/capability-map`
- Branch at generation: main
- HEAD: 1566af681c4e42b5805ceef22d795168641ac9c7
- Tracked files: 279
- Tracked docs markdown: 18

## Build manifests (tracked at the commit above)
- `Cargo.toml`
- `Justfile`
- `CLAUDE.md`
- `README.md`

## Top-level layout (tracked file counts)
- `.`: 11
- `.agents`: 25
- `.chatmangpt`: 1
- `.claude`: 1
- `.cpmp`: 160
- `docs`: 18
- `fixtures`: 21
- `scripts`: 3
- `src`: 38
- `tests`: 1

## Prior doc waves
- `docs/jira/v26.9.19`
- `docs/jira/v26.11.16`

## Falsifiers
- Any tracked path above absent at HEAD, or a count differing from `git ls-files`.
- HEAD sha not equal to or an ancestor of the live HEAD.

## Acceptance
```bash
python3 ~/zcode-cli/scripts/docs_v261117.py validate /Users/sac/capability-map
```
Expected: exit 0 and `PASS`.

## See Also
- `~/zcode-cli/scripts/docs_v261117.py`
