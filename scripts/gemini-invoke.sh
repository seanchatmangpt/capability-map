#!/usr/bin/env bash
# gemini-invoke.sh — cpmp v30.1.1 actuation via Groq API
# All phases use openai/gpt-oss-20b via Groq's OpenAI-compatible endpoint
# Requires: GROQ_API_KEY in environment or ~/.env

set -euo pipefail

GROQ_MODEL="${CPMP_GROQ_MODEL:-openai/gpt-oss-20b}"
GROQ_API_URL="https://api.groq.com/openai/v1/chat/completions"
FALLBACK_MODEL="${CPMP_GROQ_FALLBACK:-openai/gpt-oss-20b}"

prompt_file=""
output_file=""
phase=""
model=""
stderr_file=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --prompt-file) prompt_file="$2"; shift 2;;
    --output-file) output_file="$2"; shift 2;;
    --phase) phase="$2"; shift 2;;
    --model) model="$2"; shift 2;;
    --stderr-file) stderr_file="$2"; shift 2;;
    *) echo "gemini-invoke: unknown arg $1" >&2; exit 2;;
  esac
done

[[ -n "$prompt_file" && -n "$output_file" ]] || { echo "gemini-invoke: prompt/output required" >&2; exit 2; }

# Load GROQ_API_KEY from ~/.env or ~/.env.local if not already set
for _envfile in "$HOME/.env" "$HOME/.env.local"; do
  if [[ -z "${GROQ_API_KEY:-}" && -f "$_envfile" ]]; then
    set -a; source "$_envfile"; set +a
  fi
done

[[ -n "${GROQ_API_KEY:-}" ]] || { echo "gemini-invoke: GROQ_API_KEY not set" >&2; exit 1; }

[[ -z "$model" ]] && model="$GROQ_MODEL"

prompt_text=$(cat "$prompt_file")

run_with_model() {
  local m="$1"

  if [[ -n "$stderr_file" ]]; then
    mkdir -p "$(dirname "$stderr_file")"
  fi

  # Construct JSON payload (escape newlines in prompt)
  local escaped_prompt
  escaped_prompt=$(echo "$prompt_text" | jq -Rs .)

  # Call Groq API (non-streaming, 50K tokens)
  timeout 600 curl -s -X POST \
    -H "Content-Type: application/json" \
    -H "Authorization: Bearer $GROQ_API_KEY" \
    -d "{
      \"messages\": [{\"role\": \"user\", \"content\": $escaped_prompt}],
      \"model\": \"$m\",
      \"temperature\": 1,
      \"max_completion_tokens\": 50000,
      \"top_p\": 1,
      \"stream\": false,
      \"reasoning_effort\": \"medium\",
      \"stop\": null
    }" \
    "$GROQ_API_URL" \
    2>>"${stderr_file:-/dev/stderr}" \
    | jq -r '.choices[0].message.content // empty' \
    > "$output_file" || true

  [[ -s "$output_file" ]]
}

if [[ "${CPMP_GEMINI_DRY_RUN:-0}" == "1" ]]; then
  printf '%s\n' "DRY_RUN groq-invoke phase=$phase model=$model"
  exit 0
fi

if [[ -n "$stderr_file" ]]; then mkdir -p "$(dirname "$stderr_file")"; : >"$stderr_file"; fi

if run_with_model "$model" && [[ -s "$output_file" ]]; then
  exit 0
fi

[[ -n "$stderr_file" ]] && printf '\n[groq-invoke] %s phase failed or empty; retrying on %s\n' "$phase" "$FALLBACK_MODEL" >>"$stderr_file"
run_with_model "$FALLBACK_MODEL"
