#!/usr/bin/env bash
# A stand-in for `claude -p … --output-format json` in the content
# pipeline's tests and `fixture` dispatches. It never calls an AI service.
#
# For an authoring prompt (`/handforge-author-challenge <id> …`) it copies
# $FAKE_PACKAGE into the challenge directory and $FAKE_REFERENCE into the
# reference checkout. For a review prompt it writes a passing verdict to the
# path named after `verdict:`. FAKE_CLAUDE_MODE changes that:
#   good           (default) a complete package and a passing review
#   broken-oracle  the reference prints the wrong output, so the oracle fails
#   review-fail    the review verdict fails
#   cap            stops at once, as if the spending cap were reached
#   auth-error     fails like a missing credential
# It records each call in $FAKE_CLAUDE_LOG when set.
set -euo pipefail

prompt=""
model=""
while [ $# -gt 0 ]; do
  case "$1" in
    -p | --print) prompt="$2"; shift 2 ;;
    --model) model="$2"; shift 2 ;;
    *) shift ;;
  esac
done
mode="${FAKE_CLAUDE_MODE:-good}"
[ -n "${FAKE_CLAUDE_LOG:-}" ] && printf '%s\t%s\t%s\n' "$mode" "$model" "${prompt%%$'\n'*}" >> "$FAKE_CLAUDE_LOG"

result() { # subtype is_error turns cost
  printf '{"type":"result","subtype":"%s","is_error":%s,"num_turns":%s,"total_cost_usd":%s,"result":"fake","usage":{"input_tokens":1200,"output_tokens":340,"cache_read_input_tokens":5000,"cache_creation_input_tokens":0}}\n' "$1" "$2" "$3" "$4"
}

if [ "$mode" = auth-error ]; then
  result success true 1 0
  exit 1
fi
if [ "$mode" = cap ]; then
  result error_max_budget_usd false 3 0.75
  exit 1
fi

first="${prompt%%[[:space:]]*}"
rest="${prompt#* }"
id="${rest%%[[:space:]]*}"
case "$first" in
  Reply) # pipeline.sh check
    printf '{"type":"result","subtype":"success","is_error":false,"num_turns":1,"total_cost_usd":0.0012,"result":"OK","usage":{"input_tokens":12,"output_tokens":2}}\n'
    ;;
  /handforge-author-challenge)
    track="${FAKE_TRACK:-systems}"
    dest="curriculum/$track/challenges/$id"
    mkdir -p "$dest"
    cp -R "${FAKE_PACKAGE:?}/." "$dest/"
    ref="${HANDFORGE_REFERENCE:?}/$track/$id"
    mkdir -p "$ref"
    cp -R "${FAKE_REFERENCE:?}/." "$ref/"
    if [ "$mode" = broken-oracle ]; then
      printf '#!/bin/sh\n# HANDFORGE-REFERENCE: broken test double\necho wrong\n' > "$ref/main.sh"
    fi
    result success false 12 0.40
    ;;
  /handforge-review-challenge)
    out="$(printf '%s\n' "$prompt" | sed -n 's/^verdict: //p' | head -n 1)"
    [ -n "$out" ] || { echo "fake claude: the review prompt names no verdict path" >&2; exit 2; }
    if [ "$mode" = review-fail ]; then
      verdict=fail; score=2
    else
      verdict=pass; score=4
    fi
    cat > "$out" <<EOF
{
  "schema": 1,
  "challenge": "$id",
  "verdict": "$verdict",
  "scores": {"correctness": $score, "clarity": 4, "difficulty_fit": 4, "production_examples": 4,
             "no_hidden_solution": 5, "hint_progression": 4, "examples_match_checks": 4},
  "issues": [{"criterion": "correctness", "severity": "minor", "file": "guide.md", "description": "fake issue"}]
}
EOF
    result success false 4 0.10
    ;;
  *)
    echo "fake claude: unexpected prompt" >&2
    exit 2
    ;;
esac
