#!/usr/bin/env bash
# Publishes the results of `pipeline.sh run-plan` (content-author.yml):
# pushes each challenge's branch to the reference repository and to this
# repository, and opens or updates its pull request.
#
#   passed   a ready pull request labeled `content-pipeline`, set to
#            squash-merge automatically once `ci` and `content-gates` pass
#   failed   a draft pull request labeled `content-pipeline` and
#   / cap    `needs-attention`, plus a spoiler-free issue naming the failing
#            gates; the next run resumes from the branch
#
# Environment: HF_REPO, HF_REFERENCE, HF_OUT (as for pipeline.sh),
# GH_TOKEN (the bot token, so the pull request triggers the gates),
# GITHUB_REPOSITORY, REFERENCE_SSH_KEY_FILE (a write deploy key), RUN_URL.
#
# `publish.sh blocked TITLE` instead opens or updates the issue for a plan
# that stopped at a missing harness kind (GH_TOKEN, GITHUB_REPOSITORY and
# RUN_URL only).
set -euo pipefail

: "${GH_TOKEN:?}" "${GITHUB_REPOSITORY:?}"
# The working directory is not a checkout, so gh needs the repository named.
export GH_REPO="${GH_REPO:-$GITHUB_REPOSITORY}"
here="$(cd "$(dirname "$0")" && pwd)"
RUN_URL="${RUN_URL:-}"
log() { printf '[publish] %s\n' "$*"; }

ensure_labels() {
  gh label create content-pipeline --color 0e8a16 --description "Written by the content pipeline" --force > /dev/null
  gh label create needs-attention --color d93f0b --description "The content pipeline could not finish this" --force > /dev/null
  gh label create needs-maintainer --color b60205 --description "Changes outside the challenge; review by hand" --force > /dev/null
  gh label create pipeline-blocked --color 5319e7 --description "The content pipeline is waiting on a tool change" --force > /dev/null
}

# Tests push to local repositories: HF_PUSH_URL replaces the GitHub URL,
# and HF_REFERENCE_PUSH_PLAIN=1 pushes the reference without a deploy key.
push_reference() { # BRANCH
  if [ -n "${REFERENCE_SSH_KEY_FILE:-}" ]; then
    GIT_SSH_COMMAND="ssh -i $REFERENCE_SSH_KEY_FILE -o IdentitiesOnly=yes -o StrictHostKeyChecking=accept-new" \
      git -C "$HF_REFERENCE" push -q origin "refs/heads/$1:refs/heads/$1"
  elif [ "${HF_REFERENCE_PUSH_PLAIN:-}" = 1 ]; then
    git -C "$HF_REFERENCE" push -q origin "refs/heads/$1:refs/heads/$1"
  else
    log "no reference deploy key; the reference branch is not pushed"
    return 1
  fi
}

push_content() { # BRANCH
  local url="${HF_PUSH_URL:-https://x-access-token:${GH_TOKEN}@github.com/${GITHUB_REPOSITORY}.git}"
  git -C "$HF_REPO" push -q "$url" "refs/heads/$1:refs/heads/$1"
}

# open_issue TITLE BODY: opens it, or comments on the open issue with that title.
open_issue() {
  local title="$1" body="$2" n
  n="$(gh issue list --state open --search "in:title \"$title\"" --json number,title \
    --jq "map(select(.title == \"$title\")) | .[0].number // empty")"
  if [ -n "$n" ]; then
    gh issue comment "$n" --body "$body" > /dev/null
    log "updated issue #$n"
  else
    gh issue create --title "$title" --body "$body" --label needs-attention > /dev/null
    log "opened issue: $title"
  fi
}

publish_one() { # ID
  local id="$1" r="$HF_OUT/$1/result.json"
  local branch status title week issue failing attempts
  branch="$(jq -r .branch "$r")"
  status="$(jq -r .status "$r")"
  title="$(jq -r .title "$r")"
  week="$(jq -r .week "$r")"
  issue="$(jq -r '.issue // empty' "$r")"
  failing="$(jq -r '.failing | map("`\(.)`") | join(", ")' "$r")"
  local gates_word=gate
  [ "$(jq '.failing | length' "$r")" -gt 1 ] && gates_word=gates
  attempts="$(jq -r .attempts "$r")"

  push_reference "$branch" || true
  push_content "$branch"
  local pr_title body pr
  if [ -n "$issue" ]; then
    pr_title="content: revise $id — $title (#$issue)"
  else
    pr_title="content: author $id — $title"
  fi
  if [ -f "$HF_OUT/$id/summary.md" ]; then
    body="$(cat "$HF_OUT/$id/summary.md")"
  else
    body="$(HF_OUT="$HF_OUT" bash "$here/pipeline.sh" summary "$id")"
  fi
  pr="$(gh pr list --head "$branch" --state open --json number --jq '.[0].number // empty')"
  if [ "$status" = passed ]; then
    if [ -n "$pr" ]; then
      gh pr edit "$pr" --title "$pr_title" --body "$body" --remove-label needs-attention > /dev/null
      gh pr ready "$pr" > /dev/null 2>&1 || true
    else
      gh pr create --head "$branch" --base main --title "$pr_title" --body "$body" --label content-pipeline > /dev/null
      pr="$(gh pr list --head "$branch" --state open --json number --jq '.[0].number')"
    fi
    # content-merged.yml finds the pull request from the "(#N)" in this subject.
    if ! gh pr merge "$pr" --auto --squash --subject "$pr_title (#$pr)" > /dev/null; then
      log "auto-merge could not be enabled for #$pr; allow auto-merge and protect main (docs/content-pipeline.md)"
      gh pr edit "$pr" --add-label needs-maintainer > /dev/null
    fi
    log "$id: pull request #$pr, merging automatically once the checks pass"
  else
    if [ -n "$pr" ]; then
      gh pr edit "$pr" --title "$pr_title" --body "$body" --add-label needs-attention > /dev/null
      gh pr ready "$pr" --undo > /dev/null 2>&1 || true
    else
      gh pr create --draft --head "$branch" --base main --title "$pr_title" --body "$body" \
        --label content-pipeline --label needs-attention > /dev/null
      pr="$(gh pr list --head "$branch" --state open --json number --jq '.[0].number')"
    fi
    local what
    if [ "$status" = cap ]; then
      what="stopped at the run's spending cap"
    else
      what="failed the $gates_word ${failing:-?} after $attempts attempt(s)"
    fi
    open_issue "Content pipeline: \`$id\` needs attention" \
      "\`$id\` (week $week, $title) $what${RUN_URL:+ in [this run]($RUN_URL)}. Draft pull request: #$pr. The next scheduled run retries from the branch \`$branch\`.

This issue names the challenge and its gates only; it contains no challenge text."
    log "$id: draft pull request #$pr ($status)"
  fi
}

if [ "${1:-}" = blocked ]; then
  title="${2:?usage: publish.sh blocked TITLE}"
  gh label create pipeline-blocked --color 5319e7 --description "The content pipeline is waiting on a tool change" --force > /dev/null
  body="The next planned challenge needs a check-harness kind this handforge can't run yet, so the pipeline writes nothing at or after it. Add the harness (a tool change, so reviewing it spoils nothing) and the next run continues.${RUN_URL:+ Last checked in [this run]($RUN_URL).}"
  n="$(gh issue list --state open --search "in:title \"$title\"" --json number,title \
    --jq "map(select(.title == \"$title\")) | .[0].number // empty")"
  if [ -n "$n" ]; then
    gh issue edit "$n" --body "$body" > /dev/null
    log "updated issue #$n"
  else
    gh issue create --title "$title" --body "$body" --label pipeline-blocked > /dev/null
    log "opened issue: $title"
  fi
  exit 0
fi

: "${HF_REPO:?}" "${HF_REFERENCE:?}" "${HF_OUT:?}"
ensure_labels
while read -r id; do
  [ -n "$id" ] && [ -f "$HF_OUT/$id/result.json" ] && publish_one "$id"
done < "$HF_OUT/challenges"
