#!/usr/bin/env bash
# The part of a local content-pipeline run (pipeline-local.sh) that runs in
# the container: build handforge from main, plan, write the planned
# challenges with pipeline.sh, and bundle the branches for publishing. It
# holds an AI credential and no GitHub credentials; pipeline-local.sh
# publishes the bundles from your machine afterwards.
#
# Environment (pipeline-local.sh sets it):
#   HF_MODE        run, fixture or check
#   HF_PLAN_ARGS   `author plan` arguments, one per line
#   FIXTURE_MODE   for fixture: the fake agent's scenario (see fake-claude.sh),
#                  or blocked-harness
#   HF_SCRIPTS, HF_WORK, HF_CACHE, HF_SRC
#                  the mounts (default /scripts, /work, /cache, /src)
#   HF_SKIP_BUILD=1  use the handforge already on PATH (tests)
#   OPENROUTER_API_KEY, ANTHROPIC_API_KEY or CLAUDE_CODE_OAUTH_TOKEN
#
# Results: $HF_WORK/out (as for pipeline.sh), plus handforge.bundle and
# reference.bundle with the written branches.
set -euo pipefail

scripts="${HF_SCRIPTS:-/scripts}"
work="${HF_WORK:-/work}"
cache="${HF_CACHE:-/cache}"
mode="${HF_MODE:?}"
out="$work/out"
mkdir -p "$out" "$cache"
log() { printf '[container] %s\n' "$*"; }

export CARGO_HOME="${CARGO_HOME_OVERRIDE:-$cache/cargo}"
export CLAUDE_CONFIG_DIR="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"
mkdir -p "$CLAUDE_CONFIG_DIR"

build_handforge() { # SRC
  if [ "${HF_SKIP_BUILD:-}" = 1 ]; then return; fi
  log "building handforge from $(git -C "$1" rev-parse --short HEAD)"
  CARGO_TARGET_DIR="$cache/target" cargo build -q --release --locked -p handforge-cli \
    --manifest-path "$1/Cargo.toml"
  # A private copy: the agent's cargo commands can't replace the one in use.
  mkdir -p /tmp/hf-bin
  install -m 755 "$cache/target/release/handforge" /tmp/hf-bin/handforge
  export PATH="/tmp/hf-bin:$PATH"
}

plan_args=()
while IFS= read -r a; do
  [ -n "$a" ] && plan_args+=("$a")
done <<< "${HF_PLAN_ARGS:-}"

case "$mode" in
  check)
    HF_OUT="$out" bash "$scripts/pipeline.sh" check "${HF_CHECK_MODEL:?}"
    exit
    ;;
  fixture)
    build_handforge "${HF_SRC:-/src}"
    harness=cli
    [ "${FIXTURE_MODE:-good}" = blocked-harness ] && harness=udp
    FIXTURE_HARNESS="$harness" bash "$scripts/pipeline-fixture.sh" "$work/fx" > /dev/null
    repo="$work/fx/handforge"
    ref="$work/fx/handforge-reference"
    plan_args+=(--today 2027-01-04)
    export CLAUDE_BIN="$scripts/fake-claude.sh"
    export FAKE_PACKAGE="$work/fx/package" FAKE_REFERENCE="$work/fx/reference-double"
    export FAKE_CLAUDE_MODE="${FIXTURE_MODE:-good}"
    ;;
  run)
    repo="$work/handforge"
    ref="$work/handforge-reference"
    build_handforge "$repo"
    ;;
  *)
    echo "pipeline-container.sh: unknown HF_MODE $mode" >&2
    exit 2
    ;;
esac

(cd "$repo" && handforge author plan "${plan_args[@]}")
(cd "$repo" && handforge author plan "${plan_args[@]}" --json) > "$out/plan.json"
if [ "$(jq '.plan.challenges | length' "$out/plan.json")" = 0 ]; then
  log "nothing to write"
  exit 0
fi

HF_REPO="$repo" HF_REFERENCE="$ref" HF_OUT="$out" bash "$scripts/pipeline.sh" run-plan "$out/plan.json"

# Bundle the written branches; pipeline-local.sh pushes them from clean
# repositories, so nothing the agent touched runs with GitHub credentials.
bundle() { # REPO NAME BRANCH...
  local dir="$1" name="$2"
  shift 2
  local present=()
  for b in "$@"; do
    git -C "$dir" rev-parse -q --verify "refs/heads/$b" > /dev/null && present+=("refs/heads/$b")
  done
  if [ ${#present[@]} -gt 0 ]; then
    git -C "$dir" bundle create -q "$out/$name.bundle" "${present[@]}"
  fi
}
branches=()
while read -r id; do
  [ -f "$out/$id/result.json" ] && branches+=("$(jq -r .branch "$out/$id/result.json")")
done < "$out/challenges"
if [ ${#branches[@]} -gt 0 ]; then
  bundle "$repo" handforge "${branches[@]}"
  bundle "$ref" reference "${branches[@]}"
fi
log "done: $(wc -l < "$out/challenges") challenge(s) written"
