#!/usr/bin/env bash
# Runs the content pipeline on your own machine instead of in GitHub Actions
# (docs/content-pipeline.md, "Running it on your machine").
#
#   pipeline-local.sh --check               one tiny AI call: the key, the model, cost reporting
#   pipeline-local.sh --fixture [MODE]      the test fixture with the fake agent (no AI, no GitHub)
#   pipeline-local.sh [--dry-run] [PLAN ARGS...]
#       Plans like content-author.yml, writes the planned challenges, and
#       publishes them: branches pushed, auto-merging pull requests opened
#       (or drafts with an issue). PLAN ARGS go to `handforge author plan`,
#       for example `--manual --id jq-lite`, `--manual --count 1` or
#       `--revise jq-lite --issue 12`. --dry-run publishes nothing.
#
# Authoring, gates and reviews run in a podman (or docker) container built
# from .github/pipeline/Containerfile. The container gets the AI credential
# and fresh clones of handforge and handforge-reference, but no GitHub
# credentials and no network remotes. Afterwards the written branches come
# out as git bundles, and this script pushes them from clean repositories
# with your own git and gh logins. The work directory, which holds reference
# solutions and agent transcripts, is deleted at the end, so nothing that
# spoils a challenge stays on your machine. Nothing is printed but ids, gate
# results and usage.
#
# The AI credential comes from $HF_PIPELINE_ENV (default
# ~/.config/handforge/pipeline.env, readable only by you), for example:
#   OPENROUTER_API_KEY=sk-or-...
# or ANTHROPIC_API_KEY / CLAUDE_CODE_OAUTH_TOKEN. Optional settings there:
# HF_MODEL, HF_REVIEW_MODEL, HF_BUDGET_USD, HF_MAX_TURNS, HF_EFFORT.
#
# Other environment: HF_CONTAINER (podman or docker), HF_GITHUB_REPO
# (owner/handforge; default: this checkout's origin), HF_CACHE_DIR (default
# ~/.cache/handforge-pipeline), HF_KEEP_WORK=1 (keep the work directory;
# it contains spoilers), HF_LOCAL_NO_CONTAINER=1 (tests only).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
src="$(cd "$here/../.." && pwd)"
log() { printf '[local] %s\n' "$*"; }
die() { printf '[local] error: %s\n' "$*" >&2; exit 1; }

mode=run dry=false fixture_mode=good
plan_args=()
while [ $# -gt 0 ]; do
  case "$1" in
    --check) mode=check; shift ;;
    --fixture)
      mode=fixture dry=true; shift
      if [ $# -gt 0 ] && [[ "$1" != --* ]]; then fixture_mode="$1"; shift; fi
      ;;
    --dry-run) dry=true; shift ;;
    -h | --help) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) plan_args+=("$1"); shift ;;
  esac
done
case "$fixture_mode" in
  good | review-fail | broken-oracle | cap | blocked-harness) ;;
  *) die "unknown fixture mode $fixture_mode (good, review-fail, broken-oracle, cap, blocked-harness)" ;;
esac

# The AI credential (not needed for the fixture).
if [ "$mode" != fixture ]; then
  envfile="${HF_PIPELINE_ENV:-${XDG_CONFIG_HOME:-$HOME/.config}/handforge/pipeline.env}"
  [ -f "$envfile" ] || die "no credential file $envfile; see docs/content-pipeline.md"
  perm="$(stat -c %a "$envfile" 2>/dev/null || stat -f %Lp "$envfile")"
  [ $((8#$perm & 077)) -eq 0 ] || die "$envfile is readable by others (mode $perm); run: chmod 600 $envfile"
  set -a
  # shellcheck disable=SC1090
  . "$envfile"
  set +a
  [ -n "${OPENROUTER_API_KEY:-}${ANTHROPIC_API_KEY:-}${CLAUDE_CODE_OAUTH_TOKEN:-}" ] \
    || die "$envfile sets none of OPENROUTER_API_KEY, ANTHROPIC_API_KEY, CLAUDE_CODE_OAUTH_TOKEN"
fi

cache="${HF_CACHE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/handforge-pipeline}"
mkdir -p "$cache/cache"
work="$(mktemp -d "$cache/work.XXXXXX")"
cleanup() {
  if [ "${HF_KEEP_WORK:-}" = 1 ]; then
    log "kept $work (it contains reference solutions and transcripts)"
  else
    rm -rf "$work"
  fi
}
trap cleanup EXIT
mkdir -p "$work/out" "$work/home"

# GitHub: the repository and your logins (not for the fixture or --check).
repo_slug="" origin_url="" reference_url=""
if [ "$mode" = run ]; then
  origin_url="$(git -C "$src" remote get-url origin)"
  repo_slug="${HF_GITHUB_REPO:-$(sed -E 's#^(git@github\.com:|https://github\.com/)##; s#\.git$##' <<<"$origin_url")}"
  [[ "$repo_slug" == */* ]] || die "cannot tell the GitHub repository from $origin_url; set HF_GITHUB_REPO"
  owner="${repo_slug%%/*}"
  case "$origin_url" in
    https://*) reference_url="https://github.com/$owner/handforge-reference.git" ;;
    *) reference_url="git@github.com:$owner/handforge-reference.git" ;;
  esac
  origin_url="${HF_ORIGIN_URL:-$origin_url}"
  push_url="${HF_PUSH_URL:-$origin_url}"
  reference_url="${HF_REFERENCE_URL:-$reference_url}"
  if [ "$dry" != true ]; then
    command -v gh > /dev/null || die "gh is needed to open pull requests"
    gh auth status > /dev/null 2>&1 || die "gh is not logged in (gh auth login)"
  fi
  log "cloning $repo_slug and its reference repository"
  git clone -q "$origin_url" "$work/handforge"
  git clone -q "$reference_url" "$work/handforge-reference" \
    || die "cannot clone $reference_url (it must exist and your git login must reach it)"
  # In the container the clones have no reachable remote; the remote-tracking
  # branches cloned here are what a run resumes from.
  for r in handforge handforge-reference; do
    git -C "$work/$r" remote set-url origin "/nonexistent/$r"
  done
fi

# Run the container part.
container_env=(HF_MODE="$mode" HF_PLAN_ARGS="$(printf '%s\n' "${plan_args[@]+"${plan_args[@]}"}")" FIXTURE_MODE="$fixture_mode")
[ "$mode" = check ] && container_env+=(HF_CHECK_MODEL="${HF_MODEL:-$(sed -n 's/^model *= *"\(.*\)"/\1/p' "$src/curriculum/pipeline.toml")}")
for v in HF_MODEL HF_REVIEW_MODEL HF_BUDGET_USD HF_MAX_TURNS HF_EFFORT HF_MAX_ATTEMPTS HF_PROVIDER HF_GATE_ARGS; do
  [ -n "${!v:-}" ] && container_env+=("$v=${!v}")
done
secrets=(OPENROUTER_API_KEY ANTHROPIC_API_KEY CLAUDE_CODE_OAUTH_TOKEN)

if [ "${HF_LOCAL_NO_CONTAINER:-}" = 1 ]; then
  # Tests: the same steps on this machine, with the tools on PATH.
  env "${container_env[@]}" HF_SCRIPTS="$here" HF_WORK="$work" HF_CACHE="$cache/cache" HF_SRC="$src" \
    HF_SKIP_BUILD=1 HOME="$work/home" bash "$here/pipeline-container.sh"
else
  runtime="${HF_CONTAINER:-$(command -v podman > /dev/null && echo podman || echo docker)}"
  command -v "$runtime" > /dev/null || die "neither podman nor docker is installed"
  image="handforge-pipeline:$(sha256sum "$src/.github/pipeline/Containerfile" | cut -c1-12)"
  if ! "$runtime" image exists "$image" 2> /dev/null && ! "$runtime" image inspect "$image" > /dev/null 2>&1; then
    log "building the pipeline image $image (once; a few minutes)"
    "$runtime" build -q -t "$image" -f "$src/.github/pipeline/Containerfile" "$src/.github/pipeline" > /dev/null
  fi
  args=(run --rm -i --init
    --memory "${HF_CONTAINER_MEMORY:-8g}" --pids-limit 4096
    -v "$here:/scripts:ro" -v "$work:/work" -v "$cache/cache:/cache"
    -e HOME=/work/home -w /work)
  [ "$mode" = fixture ] && args+=(-v "$src:/src:ro" -e HF_SRC=/src)
  if [ "$runtime" = podman ]; then
    args+=(--userns=keep-id)
  else
    args+=(--user "$(id -u):$(id -g)")
  fi
  for e in "${container_env[@]}"; do args+=(-e "$e"); done
  # Secrets by name, so their values never appear on a command line.
  for s in "${secrets[@]}"; do [ -n "${!s:-}" ] && args+=(-e "$s"); done
  "$runtime" "${args[@]}" "$image" bash /scripts/pipeline-container.sh
fi

[ "$mode" = check ] && exit 0
out="$work/out"

# A plan stopped by a missing harness kind.
if [ -f "$out/plan.json" ] && [ "$(jq -r '.plan.stop.kind // empty' "$out/plan.json")" = harness ]; then
  title="$(jq -r .plan.stop.issue_title "$out/plan.json")"
  if [ "$dry" = true ]; then
    log "dry run: would open or update the issue \"$title\""
  else
    GH_TOKEN="$(gh auth token)" GITHUB_REPOSITORY="$repo_slug" bash "$here/publish.sh" blocked "$title"
  fi
fi
[ -s "$out/challenges" ] || exit 0

while read -r id; do
  [ -f "$out/$id/result.json" ] || continue
  log "$id: $(jq -r '"\(.status) after \(.attempts) attempt(s), $\(.cost_usd)"' "$out/$id/result.json")"
done < "$out/challenges"

if [ "$dry" = true ]; then
  log "dry run: nothing was pushed"
  [ -z "${HF_SUMMARY_OUT:-}" ] || cat "$out"/*/summary.md > "$HF_SUMMARY_OUT"
  exit 0
fi

# Publish from clean repositories filled from the bundles.
clean="$work/clean"
mkdir -p "$clean"
git init -q --bare "$clean/handforge.git"
git init -q --bare "$clean/handforge-reference.git"
[ -f "$out/handforge.bundle" ] && git -C "$clean/handforge.git" fetch -q "$out/handforge.bundle" 'refs/heads/*:refs/heads/*'
[ -f "$out/reference.bundle" ] && git -C "$clean/handforge-reference.git" fetch -q "$out/reference.bundle" 'refs/heads/*:refs/heads/*'
git -C "$clean/handforge-reference.git" remote add origin "$reference_url"
# Pushes use your own git login; gh's token only opens pull requests and issues.
HF_REPO="$clean/handforge.git" HF_REFERENCE="$clean/handforge-reference.git" HF_OUT="$out" \
  GH_TOKEN="$(gh auth token)" GITHUB_REPOSITORY="$repo_slug" HF_REFERENCE_PUSH_PLAIN=1 \
  HF_PUSH_URL="$push_url" bash "$here/publish.sh"
