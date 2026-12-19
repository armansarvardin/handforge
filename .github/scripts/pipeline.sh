#!/usr/bin/env bash
# The content pipeline's driver (design D20). handforge itself never calls an
# AI service; this script, run by content-author.yml and content-gates.yml,
# runs Claude Code headless between handforge's deterministic steps.
#
#   pipeline.sh run-plan PLAN_JSON
#       Writes every challenge of an `author plan --json` document in order:
#       for each, up to max_attempts rounds of authoring, `author gate` and an
#       independent review, within the run's spending cap. It stops at the
#       first challenge that doesn't pass. Results go to $HF_OUT/<id>/.
#   pipeline.sh review ID VERDICT_PATH
#       One independent review of the checked-out challenge; then
#       `author verify-review` (exit 0 only for a valid passing verdict).
#   pipeline.sh check MODEL
#       One tiny call ("reply OK"): proves the credential and the model, and
#       shows whether Claude Code can price the model (the spending cap
#       depends on it). With OpenRouter it also shows the key's credit limit.
#
# Environment:
#   HF_REPO        the handforge checkout (default: the current directory)
#   HF_REFERENCE   the handforge-reference checkout (default: ../handforge-reference)
#   HF_OUT         where results go (default: $RUNNER_TEMP/handforge-pipeline)
#   HF_BASE        the gate base ref (default: origin/main)
#   HF_GATE_ARGS   extra `author gate` arguments (tests pass --local)
#   CLAUDE_BIN     the Claude Code CLI (default: claude; tests use fake-claude.sh)
#   ANTHROPIC_API_KEY or CLAUDE_CODE_OAUTH_TOKEN   the Claude credential, or
#   OPENROUTER_API_KEY   an OpenRouter key: Claude Code then talks to
#                  OpenRouter's Anthropic-compatible endpoint, and model ids
#                  like claude-opus-5-5 become anthropic/claude-opus-5.5
#   HF_PROVIDER    anthropic or openrouter (default: openrouter when only
#                  OPENROUTER_API_KEY is set)
#
# Logs and $HF_OUT/<id>/{gate,review}.json, usage.jsonl and result.json are
# spoiler-free. Agent transcripts, gate details and review findings stay in
# $HF_OUT/<id>/private/, which is never printed or uploaded.
set -euo pipefail

HF_REPO="$(cd "${HF_REPO:-$PWD}" && pwd)"
HF_REFERENCE="${HF_REFERENCE:-$HF_REPO/../handforge-reference}"
HF_OUT="${HF_OUT:-${RUNNER_TEMP:-/tmp}/handforge-pipeline}"
HF_BASE="${HF_BASE:-origin/main}"
HF_GATE_ARGS="${HF_GATE_ARGS:-}"
CLAUDE_BIN="${CLAUDE_BIN:-claude}"
mkdir -p "$HF_OUT"
HF_OUT="$(cd "$HF_OUT" && pwd)"
if [ -d "$HF_REFERENCE" ]; then HF_REFERENCE="$(cd "$HF_REFERENCE" && pwd)"; fi
export HANDFORGE_REFERENCE="$HF_REFERENCE"
export GIT_AUTHOR_NAME="${GIT_AUTHOR_NAME:-handforge content pipeline}"
export GIT_AUTHOR_EMAIL="${GIT_AUTHOR_EMAIL:-content-pipeline@users.noreply.github.com}"
export GIT_COMMITTER_NAME="${GIT_COMMITTER_NAME:-$GIT_AUTHOR_NAME}"
export GIT_COMMITTER_EMAIL="${GIT_COMMITTER_EMAIL:-$GIT_AUTHOR_EMAIL}"

log() { printf '[pipeline] %s\n' "$*"; }

# handforge's own steps never see an AI credential: they build and run
# agent-written code.
CREDENTIAL_VARS=(ANTHROPIC_API_KEY CLAUDE_CODE_OAUTH_TOKEN ANTHROPIC_AUTH_TOKEN ANTHROPIC_BASE_URL OPENROUTER_API_KEY)
hf() { env "${CREDENTIAL_VARS[@]/#/-u}" handforge "$@"; }

if [ -z "${HF_PROVIDER:-}" ]; then
  if [ -n "${OPENROUTER_API_KEY:-}" ] && [ -z "${ANTHROPIC_API_KEY:-}${CLAUDE_CODE_OAUTH_TOKEN:-}" ]; then
    HF_PROVIDER=openrouter
  else
    HF_PROVIDER=anthropic
  fi
fi

# model_id ID: the id to pass to Claude Code for this provider.
model_id() {
  if [ "$HF_PROVIDER" = openrouter ] && [[ "$1" != */* ]]; then
    printf 'anthropic/%s\n' "$(sed -E 's/^(claude-[a-z]+-[0-9]+)-([0-9]+)$/\1.\2/' <<<"$1")"
  else
    printf '%s\n' "$1"
  fi
}

# agent_cli ARGS...: Claude Code with the provider's credential and nothing else.
agent_cli() {
  if [ "$HF_PROVIDER" = openrouter ]; then
    # https://openrouter.ai/docs/guides/coding-agents/claude-code-integration
    env -u OPENROUTER_API_KEY -u CLAUDE_CODE_OAUTH_TOKEN \
      ANTHROPIC_BASE_URL=https://openrouter.ai/api \
      ANTHROPIC_AUTH_TOKEN="${OPENROUTER_API_KEY:?OPENROUTER_API_KEY is not set}" \
      ANTHROPIC_API_KEY= \
      ANTHROPIC_DEFAULT_HAIKU_MODEL="${HF_BACKGROUND_MODEL:-~anthropic/claude-haiku-latest}" \
      "$CLAUDE_BIN" "$@"
  else
    env -u OPENROUTER_API_KEY -u ANTHROPIC_AUTH_TOKEN -u ANTHROPIC_BASE_URL "$CLAUDE_BIN" "$@"
  fi
}

# Arithmetic on dollar amounts.
calc() { awk "BEGIN { printf \"%.4f\", $1 }"; }
gt() { awk "BEGIN { exit !($1 > $2) }"; }

spent_file() { echo "$HF_OUT/spent"; }
spent() { cat "$(spent_file)" 2>/dev/null || echo 0; }
add_spent() { calc "$(spent) + ${1:-0}" > "$(spent_file).tmp" && mv "$(spent_file).tmp" "$(spent_file)"; }

# record_usage STEP ATTEMPT MODEL RESULT_JSON USAGE_FILE
record_usage() {
  local step="$1" attempt="$2" model="$3" json="$4" usage="$5" line
  if line="$(jq -ce --arg step "$step" --argjson attempt "$attempt" --arg model "$model" '
      select(type == "object") | {
        step: $step, attempt: $attempt, model: $model,
        turns: (.num_turns // 0),
        input_tokens: (.usage.input_tokens // 0),
        output_tokens: (.usage.output_tokens // 0),
        cache_tokens: ((.usage.cache_read_input_tokens // 0) + (.usage.cache_creation_input_tokens // 0)),
        cost_usd: (.total_cost_usd // 0),
        subtype: (if .is_error == true then "api_error" else (.subtype // "unknown") end)
      }' "$json" 2>/dev/null)"; then
    :
  else
    line="$(jq -cn --arg step "$step" --argjson attempt "$attempt" --arg model "$model" \
      '{step: $step, attempt: $attempt, model: $model, turns: 0, input_tokens: 0, output_tokens: 0, cache_tokens: 0, cost_usd: 0, subtype: "error_during_execution"}')"
  fi
  printf '%s\n' "$line" >> "$usage"
  add_spent "$(jq -r '.cost_usd' <<<"$line")"
  jq -r '.subtype' <<<"$line"
}

# run_claude OUT_JSON MODEL BUDGET PROMPT [extra args…]
run_claude() {
  local out="$1" model="$2" budget="$3" prompt="$4"
  shift 4
  local rc=0
  agent_cli -p "$prompt" \
    --model "$model" \
    --effort "$HF_EFFORT" \
    --max-turns "$HF_MAX_TURNS" \
    --max-budget-usd "$budget" \
    --output-format json \
    --permission-mode dontAsk \
    "$@" > "$out" 2> "${out%.json}.stderr" < /dev/null || rc=$?
  return 0 # the result JSON, not the exit code, says what happened
}

author_tools() {
  local id="$1" track="$2"
  local allow=(
    "Edit(/curriculum/$track/challenges/$id/**)"
    "Edit(/curriculum/$track/topics.toml)"
    "Edit(/$HF_REFERENCE/$track/$id/**)"
    "Bash(handforge author:*)" "Bash(handforge --version)"
    "Bash(cargo build:*)" "Bash(cargo test:*)" "Bash(cargo run:*)" "Bash(cargo check:*)"
    "Bash(cargo fmt:*)" "Bash(cargo clippy:*)" "Bash(cargo metadata:*)" "Bash(cargo tree:*)"
    "Bash(git status:*)" "Bash(git diff:*)" "Bash(git log:*)" "Bash(git show:*)"
    "Bash(git add:*)" "Bash(git commit:*)" "Bash(git branch --show-current)"
    "Bash(cd:*)" "Bash(ls:*)" "Bash(mkdir:*)" "Bash(cp:*)" "Bash(mv:*)" "Bash(rm:*)" "Bash(chmod:*)"
    "Bash(cat:*)" "Bash(head:*)" "Bash(tail:*)" "Bash(wc:*)" "Bash(sort:*)" "Bash(diff:*)"
    "Bash(echo:*)" "Bash(printf:*)" "Bash(od:*)" "Bash(xxd:*)" "Bash(file:*)" "Bash(timeout:*)"
    "Bash(typst:*)" "Bash(dot:*)" "Bash(mmdc:*)" "Bash(jq:*)" "Bash(grep:*)" "Bash(gzip:*)" "Bash(gunzip:*)"
    "WebSearch" "WebFetch"
  )
  # The pipeline works only on this repository and the reference checkout
  # (content-pipeline spec): no pushing, no other repositories.
  local deny=(
    "Bash(git push:*)" "Bash(git fetch:*)" "Bash(git pull:*)" "Bash(git clone:*)" "Bash(git remote:*)"
    "Bash(git -C:*)" "Bash(gh:*)" "Bash(curl:*)" "Bash(wget:*)"
    "WebFetch(domain:github.com)" "WebFetch(domain:raw.githubusercontent.com)"
    "WebFetch(domain:codeload.github.com)" "WebFetch(domain:gitlab.com)" "WebFetch(domain:bitbucket.org)"
  )
  printf '%s\n' --add-dir "$HF_REFERENCE" --allowedTools "${allow[@]}" --disallowedTools "${deny[@]}"
}

review_tools() {
  local verdict="$1"
  local allow=(
    "Edit(/$verdict)"
    "Bash(handforge author verify-review:*)" "Bash(handforge author lint:*)"
    "Bash(git diff:*)" "Bash(git log:*)" "Bash(git show:*)" "Bash(ls:*)"
  )
  local deny=("Bash(git push:*)" "Bash(gh:*)" "Bash(curl:*)" "Bash(wget:*)" "WebFetch" "WebSearch")
  printf '%s\n' --add-dir "$(dirname "$verdict")" --allowedTools "${allow[@]}" --disallowedTools "${deny[@]}"
}

# review ID VERDICT_PATH USAGE_FILE ATTEMPT -> writes $(dirname USAGE)/review.json
review_once() {
  local id="$1" verdict="$2" usage="$3" attempt="$4"
  local dir
  dir="$(dirname "$usage")"
  mkdir -p "$(dirname "$verdict")"
  rm -f "$verdict"
  local budget
  budget="$(calc "$HF_BUDGET_USD - $(spent)")"
  if ! gt "$budget" 0.01; then
    echo cap
    return
  fi
  local prompt
  prompt="$(printf '/handforge-review-challenge %s\nverdict: %s\n\nGrade the committed challenge on this branch against docs/authoring-rubric.md. Write the verdict JSON to the path above, then run `handforge author verify-review` on it. End with one line: the verdict and the lowest score. Do not print challenge content.' "$id" "$verdict")"
  local tools=()
  mapfile -t tools < <(review_tools "$verdict")
  (cd "$HF_REPO" && run_claude "$dir/private/review-$attempt.json" "$HF_REVIEW_MODEL" "$budget" "$prompt" "${tools[@]}")
  local subtype
  subtype="$(record_usage review "$attempt" "$HF_REVIEW_MODEL" "$dir/private/review-$attempt.json" "$usage")"
  if [ "$subtype" = error_max_budget_usd ]; then
    echo cap
    return
  fi
  if [ ! -f "$verdict" ]; then
    printf 'not json\n' > "$verdict"
  fi
  (cd "$HF_REPO" && hf author verify-review "$verdict" --challenge "$id" --json > "$dir/review.json") || true
  if jq -e '.valid and .verdict == "pass"' "$dir/review.json" > /dev/null 2>&1; then
    echo pass
  else
    echo fail
  fi
}

commit_all() { # DIR MESSAGE
  if [ -d "$1/.git" ] && [ -n "$(git -C "$1" status --porcelain)" ]; then
    git -C "$1" add -A
    git -C "$1" commit -q -m "$2"
  fi
}

# Checks out BRANCH in DIR: from origin when it exists (resume), else new from main.
checkout_branch() { # DIR BRANCH -> prints "resumed" or "new"
  local dir="$1" branch="$2"
  git -C "$dir" fetch -q origin 2>/dev/null || true
  if git -C "$dir" rev-parse -q --verify "refs/remotes/origin/$branch" > /dev/null; then
    git -C "$dir" checkout -q -B "$branch" "origin/$branch"
    echo resumed
  else
    git -C "$dir" checkout -q -B "$branch" "${HF_BASE}"
    echo new
  fi
}

write_result() { # OUT_DIR ID BRANCH WEEK TITLE ISSUE STATUS FAILING ATTEMPTS RESUMED
  jq -n --arg id "$2" --arg branch "$3" --argjson week "$4" --arg title "$5" --arg issue "$6" \
    --arg status "$7" --arg failing "$8" --argjson attempts "$9" --arg resumed "${10}" \
    --argjson cost "$(jq -s 'map(.cost_usd) | add // 0' "$1/usage.jsonl" 2>/dev/null || echo 0)" \
    '{id: $id, branch: $branch, week: $week, title: $title,
      issue: (if $issue == "" then null else ($issue | tonumber) end),
      status: $status, failing: ($failing | split(",") | map(select(. != ""))),
      attempts: $attempts, resumed: ($resumed == "resumed"), cost_usd: $cost}' > "$1/result.json"
}

author_one() { # ID BRANCH WEEK TITLE ISSUE TRACK
  local id="$1" branch="$2" week="$3" title="$4" issue="$5" track="$6"
  local out="$HF_OUT/$id"
  rm -rf "$out"
  mkdir -p "$out/private"
  local usage="$out/usage.jsonl"
  : > "$usage"
  local resumed
  resumed="$(checkout_branch "$HF_REPO" "$branch")"
  if [ -d "$HF_REFERENCE/.git" ]; then checkout_branch "$HF_REFERENCE" "$branch" > /dev/null; fi
  log "$id (week $week): $resumed branch $branch"

  local status=failed failing="" attempt=0 feedback=""
  local tools=()
  mapfile -t tools < <(author_tools "$id" "$track")
  while [ "$attempt" -lt "$HF_MAX_ATTEMPTS" ]; do
    attempt=$((attempt + 1))
    local budget
    budget="$(calc "$HF_BUDGET_USD - $(spent)")"
    if ! gt "$budget" 0.01; then
      status=cap failing="spending-cap"
      log "$id attempt $attempt: the run's spending cap is reached"
      break
    fi
    local prompt
    prompt="/handforge-author-challenge $id"$'\n\n'"Content pipeline run, attempt $attempt of $HF_MAX_ATTEMPTS."
    prompt+=$'\n'"- This repository is on branch \`$branch\`; the reference checkout \`$HF_REFERENCE\` is on the same branch."
    if [ -n "$issue" ]; then
      prompt+=$'\n'"- This is a revision for issue #$issue. The learner's report is in \`$HF_OUT/issues/$issue.md\`."
    fi
    if [ "$resumed" = resumed ] && [ "$attempt" = 1 ]; then
      prompt+=$'\n'"- The branch holds an earlier unfinished attempt: build on it."
    fi
    if [ -n "$feedback" ]; then
      prompt+=$'\n'"- The previous attempt failed. Read \`$feedback\` and fix every problem it lists."
    fi
    prompt+=$'\n'"- Commit in both checkouts when the gates pass. Don't push: the workflow pushes and opens the pull request."
    prompt+=$'\n'"- End with one line: the \`handforge author gate --local\` status. Never print challenge content."

    (cd "$HF_REPO" && run_claude "$out/private/author-$attempt.json" "$HF_MODEL" "$budget" "$prompt" "${tools[@]}")
    local subtype
    subtype="$(record_usage author "$attempt" "$HF_MODEL" "$out/private/author-$attempt.json" "$usage")"
    commit_all "$HF_REPO" "content: author $id (attempt $attempt)"
    commit_all "$HF_REFERENCE" "reference: $id (attempt $attempt)"
    case "$subtype" in
      error_max_budget_usd)
        status=cap failing="spending-cap"
        log "$id attempt $attempt: stopped by the spending cap"
        break
        ;;
      api_error)
        status=failed failing="agent-error"
        log "$id attempt $attempt: the agent could not run (check the Claude credential)"
        break
        ;;
    esac

    local gate_rc=0
    # shellcheck disable=SC2086
    (cd "$HF_REPO" && hf author gate --base "$HF_BASE" --challenge "$id" --reference "$HF_REFERENCE" --json $HF_GATE_ARGS > "$out/gate.json") || gate_rc=$?
    if [ "$gate_rc" -ne 0 ]; then
      failing="$(jq -r '[.gates[]? | select(.status == "fail") | .gate] | join(",")' "$out/gate.json" 2>/dev/null || echo gate)"
      [ -n "$failing" ] || failing=gate
      log "$id attempt $attempt: gates failed: ${failing//,/, } (agent stop: $subtype)"
      feedback="$out/private/feedback-$attempt.txt"
      # shellcheck disable=SC2086
      (cd "$HF_REPO" && hf author gate --base "$HF_BASE" --challenge "$id" --reference "$HF_REFERENCE" --details $HF_GATE_ARGS > "$feedback" 2>&1) || true
      continue
    fi
    log "$id attempt $attempt: every gate passes; reviewing"
    rm -f "$out/review.json"
    local review
    review="$(review_once "$id" "$out/private/verdict-$attempt.json" "$usage" "$attempt")"
    case "$review" in
      pass)
        status=passed failing=""
        log "$id attempt $attempt: the review passes"
        break
        ;;
      cap)
        status=cap failing="spending-cap"
        log "$id attempt $attempt: the spending cap stopped the review"
        break
        ;;
      *)
        failing=review
        feedback="$out/private/verdict-$attempt.json"
        log "$id attempt $attempt: the review fails ($(jq -r '"\(.issues) issues, \(.blockers) blockers"' "$out/review.json" 2>/dev/null || echo malformed))"
        ;;
    esac
  done
  if [ "$status" = failed ] && [ -z "$failing" ]; then failing=gate; fi
  write_result "$out" "$id" "$branch" "$week" "$title" "$issue" "$status" "$failing" "$attempt" "$resumed"
  log "$id: $status after $attempt attempt(s); spent \$$(spent) of \$$HF_BUDGET_USD this run"
}

summary() { # ID
  local out="$HF_OUT/$1" args=()
  local r="$out/result.json"
  args+=(--challenge "$1" --title "$(jq -r .title "$r")" --week "$(jq -r .week "$r")" --branch "$(jq -r .branch "$r")")
  [ "$(jq -r '.issue // empty' "$r")" = "" ] || args+=(--issue "$(jq -r .issue "$r")")
  [ -f "$out/gate.json" ] && args+=(--gate "$out/gate.json")
  [ -f "$out/review.json" ] && args+=(--review "$out/review.json")
  args+=(--usage "$out/usage.jsonl")
  case "$(jq -r .status "$r")" in
    passed) args+=(--outcome "Every gate and the review pass.") ;;
    cap) args+=(--outcome "The run's spending cap was reached; the challenge counts as a failed attempt.") ;;
    *) args+=(--outcome "Not finished after $(jq -r .attempts "$r") attempt(s); failing: $(jq -r '.failing | join(", ")' "$r").") ;;
  esac
  hf author pr-body "${args[@]}"
}

run_plan() {
  local plan="$1"
  HF_MODEL="$(model_id "${HF_MODEL:-$(jq -r .config.model "$plan")}")"
  HF_REVIEW_MODEL="$(model_id "${HF_REVIEW_MODEL:-$(jq -r .config.review_model "$plan")}")"
  HF_EFFORT="${HF_EFFORT:-$(jq -r .config.effort "$plan")}"
  HF_MAX_ATTEMPTS="${HF_MAX_ATTEMPTS:-$(jq -r .config.max_attempts "$plan")}"
  HF_MAX_TURNS="${HF_MAX_TURNS:-$(jq -r .config.max_turns "$plan")}"
  HF_BUDGET_USD="${HF_BUDGET_USD:-$(jq -r .config.max_cost_usd "$plan")}"
  local track
  track="$(jq -r .track "$plan")"
  echo 0 > "$(spent_file)"
  : > "$HF_OUT/challenges"
  local n
  n="$(jq '.plan.challenges | length' "$plan")"
  log "plan: $n challenge(s); model $HF_MODEL, review $HF_REVIEW_MODEL, effort $HF_EFFORT, $HF_MAX_ATTEMPTS attempt(s), cap \$$HF_BUDGET_USD"
  local i
  for ((i = 0; i < n; i++)); do
    local c
    c="$(jq -c ".plan.challenges[$i]" "$plan")"
    local id
    id="$(jq -r .id <<<"$c")"
    echo "$id" >> "$HF_OUT/challenges"
    author_one "$id" "$(jq -r .branch <<<"$c")" "$(jq -r .week <<<"$c")" "$(jq -r .title <<<"$c")" \
      "$(jq -r '.issue // empty' <<<"$c")" "$track"
    # The spoiler-free pull request description (publish.sh uses it).
    summary "$id" > "$HF_OUT/$id/summary.md"
    if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
      cat "$HF_OUT/$id/summary.md" >> "$GITHUB_STEP_SUMMARY"
    fi
    git -C "$HF_REPO" checkout -q --detach
    [ -d "$HF_REFERENCE/.git" ] && git -C "$HF_REFERENCE" checkout -q --detach
    if [ "$(jq -r .status "$HF_OUT/$id/result.json")" != passed ]; then
      if [ $((i + 1)) -lt "$n" ]; then
        log "later planned challenges are not written in this run"
      fi
      break
    fi
  done
}

cmd="${1:-}"
case "$cmd" in
  run-plan)
    log "provider: $HF_PROVIDER"
    run_plan "${2:?usage: pipeline.sh run-plan PLAN_JSON}"
    ;;
  summary)
    summary "${2:?usage: pipeline.sh summary ID}"
    ;;
  review)
    id="${2:?usage: pipeline.sh review ID VERDICT_PATH}"
    verdict="${3:?usage: pipeline.sh review ID VERDICT_PATH}"
    HF_REVIEW_MODEL="$(model_id "${HF_REVIEW_MODEL:?}")" HF_EFFORT="${HF_EFFORT:?}" HF_MAX_TURNS="${HF_MAX_TURNS:?}"
    HF_BUDGET_USD="${HF_BUDGET_USD:?}"
    mkdir -p "$HF_OUT/$id/private"
    echo 0 > "$(spent_file)"
    : > "$HF_OUT/$id/usage.jsonl"
    r="$(review_once "$id" "$verdict" "$HF_OUT/$id/usage.jsonl" 1)"
    log "review of $id: $r"
    [ "$r" = pass ]
    ;;
  check)
    model="$(model_id "${2:?usage: pipeline.sh check MODEL}")"
    log "provider: $HF_PROVIDER, model: $model"
    openrouter_key() { # prints the key's limit and usage as JSON, or nothing
      [ "$HF_PROVIDER" = openrouter ] || return 0
      printf 'Authorization: Bearer %s\n' "$OPENROUTER_API_KEY" \
        | curl -fsS --max-time 20 -H @- https://openrouter.ai/api/v1/key 2>/dev/null \
        | jq -c '.data | {limit, limit_remaining, usage}' 2>/dev/null || true
    }
    before="$(openrouter_key)"
    agent_cli -p "Reply with the single word OK." --model "$model" --max-turns 1 \
      --max-budget-usd 0.5 --output-format json --permission-mode dontAsk \
      > "$HF_OUT/check.json" 2> "$HF_OUT/check.stderr" < /dev/null || true
    if ! jq -e 'type == "object"' "$HF_OUT/check.json" > /dev/null 2>&1; then
      log "Claude Code returned no result; its first error lines:"
      head -n 20 "$HF_OUT/check.stderr" | sed 's/^/    /'
      exit 1
    fi
    jq -r '"reply: \((.result // "") | tostring | .[0:60])",
           "stop: \(.subtype // "?"), error: \(.is_error // false)",
           "tokens: \(.usage.input_tokens // 0) in, \(.usage.output_tokens // 0) out",
           "cost as Claude Code counts it: $\(.total_cost_usd // 0)"' "$HF_OUT/check.json" | sed 's/^/[pipeline]   /'
    ok=true
    jq -e '.is_error != true and (.result // "" | test("OK"))' "$HF_OUT/check.json" > /dev/null || ok=false
    if [ "$(jq -r '.total_cost_usd // 0' "$HF_OUT/check.json")" = 0 ]; then
      log "warning: Claude Code reports no cost for $model, so --max-budget-usd can't stop a long call; rely on the provider's credit limit"
    fi
    if [ "$HF_PROVIDER" = openrouter ]; then
      sleep 5
      after="$(openrouter_key)"
      if [ -z "$after" ]; then
        log "could not read the key's limit from OpenRouter"
      else
        log "OpenRouter key: limit $(jq -r '.limit // "none"' <<<"$after"), remaining $(jq -r '.limit_remaining // "unlimited"' <<<"$after"), used $(jq -r '.usage' <<<"$after") (this call: $(jq -rn --argjson a "$after" --argjson b "${before:-null}" 'if $b == null then "?" else ($a.usage - $b.usage) end'))"
        if [ "$(jq -r '.limit' <<<"$after")" = null ]; then
          log "warning: the key has no credit limit; set one at https://openrouter.ai/settings/keys"
        fi
      fi
    fi
    [ "$ok" = true ] && log "check passed" || { log "check failed"; exit 1; }
    ;;
  *)
    echo "usage: pipeline.sh run-plan PLAN_JSON | summary ID | review ID VERDICT_PATH | check MODEL" >&2
    exit 2
    ;;
esac
