# The content pipeline

handforge's challenges are written ahead of the learner by a scheduled GitHub Actions pipeline (design D20). An AI agent writes each challenge. Checks that use no AI decide whether it is accepted, and an independent AI review grades it against [the rubric](authoring-rubric.md). Accepted challenges merge and ship as content releases without a human reading them, because the maintainer is also the learner.

handforge itself never calls an AI service. The pipeline's AI steps live in `.github/scripts/pipeline.sh`, which runs [Claude Code](https://code.claude.com/docs/en/overview) headless between handforge's deterministic commands.

```mermaid
flowchart LR
  cron["Sunday 03:00 UTC<br/>or a dispatch"] --> plan["author plan<br/>(no AI)"]
  plan --> loop["author → gate → review<br/>≤ max_attempts, ≤ cap"]
  loop -->|passes| pr["pull request<br/>auto-merge"]
  loop -->|fails| draft["draft PR + needs-attention<br/>+ issue"]
  pr --> gates["content-gates<br/>(gate job without AI,<br/>fresh review)"]
  gates -->|status content-gates ✓| merge["squash merge"]
  merge --> merged["content-merged:<br/>merge reference, tag content-vX.Y+1.0"]
  merged --> release["content.yml:<br/>publish the bundle"]
  release --> tick["learner's handforge tick<br/>installs it"]
```

## Pieces

| File | What it does |
|---|---|
| `curriculum/pipeline.toml` | The configuration (below). |
| `.github/workflows/content-author.yml` | Plans the run, writes the challenges, then pushes branches and opens pull requests. |
| `.github/workflows/content-gates.yml` | On pull requests labeled `content-pipeline`, runs `author gate` in a job without AI, runs a fresh review, and reports the commit status `content-gates`. Other pull requests get a passing status right away. |
| `.github/workflows/content-merged.yml` | After a merge: merges the reference branch, pushes the next `content-v*` tag, closes a revision's issue, and starts the next run while the pipeline is behind its target. |
| `.github/workflows/content.yml` | On `content-v*` tags: lint, `author oracle --ready`, PDFs, the bundle and the release. |
| `.github/scripts/pipeline.sh` | The driver: the authoring loop and the review. |
| `.github/scripts/publish.sh` | Pushes branches, and opens or updates the pull request and issue. |
| `.github/scripts/pipeline-fixture.sh`, `fake-claude.sh` | A throwaway fixture and a fake agent for tests and `fixture` dispatches. |
| `.github/scripts/pipeline-local.sh`, `pipeline-container.sh`, `.github/pipeline/Containerfile` | Runs the authoring part on your own machine, in a container ([below](#running-it-on-your-machine)). |
| `.agents/skills/handforge-author-challenge`, `handforge-review-challenge` | The agent instructions. |

handforge commands used along the way: `author plan`, `author gate`, `author verify-review`, `author pr-body`, `author oracle --ready`, `author bundle`. See [authoring.md](authoring.md).

## Configuration

`curriculum/pipeline.toml`:

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `true` | Scheduled runs write nothing when `false`. Manual runs still work. |
| `track` | `"systems"` | The track directory under `curriculum/`. |
| `schedule_start` | required | The learner's week 1 Monday: the date of `handforge init`. |
| `lead_weeks` | `6` | Keep `current week + lead_weeks` challenges ready. |
| `max_per_run` | `2` | At most this many challenges per run. |
| `model`, `review_model` | `claude-opus-5-5` | The authoring and review models. |
| `effort` | `high` | Claude Code `--effort`. |
| `max_attempts` | `3` | Rounds of authoring and revision per challenge per run. |
| `max_turns` | `150` | Claude Code `--max-turns` for each call. |
| `max_cost_usd` | `25.0` | The spending cap for each run, across all its AI calls. |

`handforge author plan [--today DATE] [--json]` shows what the next run writes. A plan stops early at a challenge that needs a check-harness kind this handforge can't run (and opens or updates a "Content pipeline blocked" issue), at a `draft`, or at a challenge whose prerequisites or earlier arc parts aren't merged yet (a later run writes it).

## One-time setup

The pipeline needs the following. Create them yourself, because they are credentials:

1. **The private reference repository** `handforge-reference`, with two deploy keys: a read-only key for the gates and releases, and a write key for the pipeline.
   ```sh
   gh repo create handforge-reference --private
   ssh-keygen -t ed25519 -N '' -C handforge-reference-read  -f /tmp/hf-ref-read
   ssh-keygen -t ed25519 -N '' -C handforge-reference-write -f /tmp/hf-ref-write
   gh repo deploy-key add /tmp/hf-ref-read.pub  -R <owner>/handforge-reference -t content-gates
   gh repo deploy-key add /tmp/hf-ref-write.pub -R <owner>/handforge-reference -t content-pipeline -w
   gh secret set REFERENCE_DEPLOY_KEY -R <owner>/handforge < /tmp/hf-ref-read
   gh secret set REFERENCE_WRITE_KEY  -R <owner>/handforge < /tmp/hf-ref-write
   rm /tmp/hf-ref-read* /tmp/hf-ref-write*
   ```
2. **An AI credential**, as `ANTHROPIC_API_KEY` (billed to your Anthropic Console account), `CLAUDE_CODE_OAUTH_TOKEN` (from `claude setup-token`, for subscription plans) or `OPENROUTER_API_KEY` (an [OpenRouter](https://openrouter.ai) key; Claude Code then talks to OpenRouter's Anthropic-compatible endpoint, and `claude-opus-5-5` becomes `anthropic/claude-opus-5.5`). An Anthropic credential wins over OpenRouter. `content-gates` needs it for the review even when you write challenges on your own machine.
   ```sh
   gh secret set OPENROUTER_API_KEY -R <owner>/handforge
   ```
3. **A bot token**, `CONTENT_BOT_TOKEN`, only for writing challenges in Actions: a fine-grained personal access token (or a GitHub App token) for this repository only, with *Contents*, *Pull requests* and *Issues* read and write. Events created with the default `GITHUB_TOKEN` don't start other workflows, so the pipeline's pull requests and auto-merges need this token to start `ci` (and with it `content-gates`) and `content-merged`. Runs on your machine use your own `gh` login instead, and `content-merged` starts `content.yml` itself.
   ```sh
   gh secret set CONTENT_BOT_TOKEN -R <owner>/handforge
   ```
4. **Branch protection on `main`**, requiring the checks `ci (linux)` and `content-gates`, with auto-merge allowed. Leave *Do not allow bypassing* off, so you can still push to `main` directly.
   ```sh
   gh repo edit <owner>/handforge --enable-auto-merge --enable-squash-merge --delete-branch-on-merge
   gh api -X PUT repos/<owner>/handforge/branches/main/protection --input - <<'EOF'
   {"required_status_checks": {"strict": false, "contexts": ["ci (linux)", "content-gates"]},
    "enforce_admins": false, "required_pull_request_reviews": null, "restrictions": null}
   EOF
   ```

Check with `gh secret list` (names only) and `gh api repos/<owner>/handforge/branches/main/protection`.

**As the learner**, set this repository's notifications to *Custom → Issues and Releases* (Watch menu), so pull request diffs never reach your inbox. Pipeline issues and release notes contain no challenge text.

## Running it

- **Schedule.** Every Sunday at 03:00 UTC, when `enabled = true`.
- **Manual.** Run *content-author* from the Actions tab (or `gh workflow run content-author.yml`). The inputs:
  - `challenge`: write this one (it must be the next planned challenge).
  - `count`: write this many, ignoring the target.
  - `revise` with `issue`: a revision run (below).
  - `dry_run`: author and gate, but push nothing.
  - `fixture`: run the whole loop against the test fixture with the fake agent. It uses no AI and no secrets, and pushes nothing. It is the quickest check that the pipeline itself works.
  - `fixture_mode`, with `fixture`: the scenario. `good` and `review-fail` (the review sends the challenge back, then attempts run out), `broken-oracle` (attempts run out on the oracle gate), `cap` (the spending cap stops the run) and `blocked-harness` (the plan stops at an unsupported harness kind). The run passes when the scenario ends as it should.
- **Catching up.** After each merge, `content-merged` starts another run while the plan is behind its target, so a fresh schedule fills up without waiting for Sundays.
- **Revisions.** `handforge report <id> "<message>"` opens an issue labeled `content-issue`. When someone with write access applies that label, a revision run revises that ready challenge on `content/<id>-fix-<n>`, under the same gates, review and scope rules. On merge the issue is closed with a comment that names the new content version. Labels from users without write access start nothing: the workflow checks the actor's permission.

## Running it on your machine

`.github/scripts/pipeline-local.sh` does what `content-author` does, on your computer. It is useful when you have no AI credential in the repository's secrets, or want to watch a run. The loop and the gates are the same:

- **A container.** The agent, the gates and the review run in a podman (or docker) container built from `.github/pipeline/Containerfile`. It has the same tools as the CI runner and a pinned Claude Code, so agent-written code builds and runs in there, not on your machine. The container gets the AI credential and fresh clones of both repositories, but no GitHub credentials and no reachable remotes.
- **Publishing from clean clones.** Afterwards the written branches come out as git bundles. The script pushes them from fresh repositories with your own git login, and opens the pull requests and issues with your `gh` login. Nothing the agent touched runs with your credentials.
- **No spoilers left behind.** The work directory holds reference solutions and transcripts, and is deleted at the end. Output shows ids, gate results and usage only.

You need podman (or docker), and `gh` logged in with access to both repositories. Put the AI credential in `~/.config/handforge/pipeline.env`, readable only by you. Use an editor, so the key stays out of your shell history:

```sh
mkdir -p ~/.config/handforge && touch ~/.config/handforge/pipeline.env && chmod 600 ~/.config/handforge/pipeline.env
"${EDITOR:-nano}" ~/.config/handforge/pipeline.env   # add: OPENROUTER_API_KEY=sk-or-...
```

The file may also set `HF_MODEL`, `HF_REVIEW_MODEL`, `HF_BUDGET_USD`, `HF_MAX_TURNS` and `HF_EFFORT`, which override `pipeline.toml`. Then:

```sh
.github/scripts/pipeline-local.sh --fixture            # the fake agent: no AI, no GitHub (scenarios as for fixture_mode)
.github/scripts/pipeline-local.sh --check              # one tiny AI call: key, model, cost reporting, the key's credit limit
.github/scripts/pipeline-local.sh                      # plan like the Sunday run, write, publish
.github/scripts/pipeline-local.sh --manual --count 1   # or: --manual --id jq-lite, --revise jq-lite --issue 12
.github/scripts/pipeline-local.sh --dry-run            # write and gate, publish nothing
```

The first run builds the container image, which takes a few minutes. Published pull requests go through `content-gates` and merge as usual, so the repository still needs an AI credential secret for the review. `content-merged` releases the merged content. It starts the next authoring run only when Actions can write challenges, and otherwise leaves a notice to run the script again.

**Through OpenRouter, set a credit limit on the key** ([openrouter.ai/settings/keys](https://openrouter.ai/settings/keys)). `--max-budget-usd` and the run's cap rely on Claude Code's own cost count, and `--check` shows whether that works for your model. The key's limit is the hard stop.

## When something fails

- **Attempts exhausted, or the spending cap reached.** The pull request stays open as a draft labeled `needs-attention`. An issue "Content pipeline: `<id>` needs attention" names the failing gates. Later planned challenges are not written in that run. The next run resumes from the branch.
- **content-gates fails on a pull request.** The pull request gets `needs-attention` and doesn't merge. A change outside the challenge also gets `needs-maintainer`.
- **Blocked by a harness kind.** The issue "Content pipeline blocked: harness kind `…` needed for week N" stays open until the harness exists. Harnesses are tool changes, so working on them spoils nothing.

None of these show challenge text. Pull request titles are `content: author <id> — <catalog title>`, and descriptions are tables of gate results and usage made by `handforge author pr-body`.

## Safety

- **Spoilers.** Agent transcripts, gate details and review findings stay in a private directory on the runner and are never printed or uploaded. Gate and review results leave their jobs only as names, statuses, one-line summaries and counts.
- **Two separate checks.** `content-author` runs the gates and the review in its loop, to give the agent feedback. The acceptance check is `content-gates`: a separate workflow that starts when `ci` finishes on the pull request (`workflow_run`), so its file always comes from `main` and a pull request can't change its own gates. handforge is built from `main` in a job that never touches pull request content. The agent's own claims don't count as gate results.
- **Secrets per job.** The Claude credential is only in the steps that run Claude. The bot token and the reference write key are only in the publish and post-merge steps, never while the agent runs. The read-only reference key is used only to check out. Jobs that build pull request content (starters, references) hold no write token and don't save build caches.
- **Agent permissions.** Claude Code runs with `--permission-mode dontAsk` and an allowlist:
  - It may edit only the challenge directory, `topics.toml` and the challenge's directory in the reference checkout.
  - It may run only handforge's `author` commands, cargo builds and tests, read-only git commands and local commits, and a few file and diagram tools.
  - It is denied `git push`/`fetch`/`clone`/`remote`, `gh`, `curl`, `wget` and fetches from code hosts, so it can't reach learner repositories.
  - The reviewer can write only its verdict file.
- **Scope.** The scope gate fails any change outside the challenge directory and additions to `topics.toml`. That includes the tool, workflows, lint rules, other challenges, catalog fields and reference code.

## Costs

Every AI call gets `--max-budget-usd` set to what is left of the run's `max_cost_usd`. Once that is spent, no more AI calls start, and the unfinished challenge counts as a failed attempt. The cap is Claude Code's client-side estimate: it can overshoot by one response, and it is not a bill. The run summary and the pull request show the model, turns, tokens and estimated cost of each step.

## Why the Claude Code CLI and not claude-code-action

The plan called for [`anthropics/claude-code-action`](https://github.com/anthropics/claude-code-action). The pipeline runs the CLI directly instead, for four reasons:
- The attempt loop needs a variable number of authoring and review rounds within one budget.
- It needs per-call `--max-budget-usd` and the JSON result's `total_cost_usd`, `num_turns` and `usage` for the summary.
- It needs full control over what reaches public logs.
- The same driver runs in tests with a fake agent.

The action's automation mode has the same effect with less control. The flags were checked against the Claude Code documentation:

- [CLI reference](https://code.claude.com/docs/en/cli-reference.md): `-p`, `--model`, `--effort`, `--max-turns`, `--max-budget-usd`, `--output-format json`, `--permission-mode`, `--allowedTools`, `--disallowedTools`, `--add-dir`
- [Headless mode](https://code.claude.com/docs/en/headless.md): print mode, skills invoked as `/skill-name`, the JSON result fields
- [Permissions](https://code.claude.com/docs/en/permissions.md): rule syntax and evaluation order (deny, then ask, then allow)
- [Authentication](https://code.claude.com/docs/en/authentication.md): `ANTHROPIC_API_KEY` and `CLAUDE_CODE_OAUTH_TOKEN`
- [Model configuration](https://code.claude.com/docs/en/model-config.md): models and effort levels
- [GitHub Actions](https://code.claude.com/docs/en/github-actions.md) and the [action](https://github.com/anthropics/claude-code-action)
- [OpenRouter: Claude Code integration](https://openrouter.ai/docs/guides/coding-agents/claude-code-integration): `ANTHROPIC_BASE_URL`, `ANTHROPIC_AUTH_TOKEN`, an empty `ANTHROPIC_API_KEY`, and the model ids
- [Events that trigger workflows](https://docs.github.com/en/actions/writing-workflows/choosing-when-your-workflow-runs/events-that-trigger-workflows): `workflow_run`, and why `GITHUB_TOKEN` events start no workflows

The Claude Code version is pinned in `.github/actions/pipeline-tools/action.yml`. Raise it deliberately.
