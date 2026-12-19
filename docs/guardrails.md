# AI guardrails

handforge challenges are for a human to solve by hand. The guardrails keep AI assistants in the tutor role. They can explain concepts, discuss trade-offs, ask guiding questions and describe bugs in prose. They must not write the code.

**The guardrails are a commitment device, not security.** Every file below is a plain file that the learner, or an agent that ignores its instructions, can edit or delete. The goal is friction and an honest record:

- an agent that follows its instructions declines to write challenge code;
- Claude Code is actually stopped by its permission rules and hook;
- editors don't offer inline completions;
- `handforge status` shows on every run when something was changed or switched off.

Nothing here can stop someone who wants to bypass it, and nothing tries to. At completion, the learner reports their AI use honestly (`handforge complete`).

The formats below were checked against the official documentation on 2026-12-19 (OpenSpec task 9.1). Re-check them when a tool changes its format.

## Levels

Set `guard` in `handforge.toml`, then run `handforge guard install`.

| Level | What is installed |
| --- | --- |
| `tutor` (default) | `llms.txt`, the agent instruction files with the tutor policy, Claude Code settings and hook, and editor settings that turn off AI completion |
| `strict` | Everything in `tutor`, with the strict policy (no help with the challenges' subject at all), Claude Code `Read` deny rules, and AI ignore files so agents can't read challenge code |
| `off` | Only the `llms.txt` notice. `handforge status` shows `guard: off` on every run |

`handforge guard install` applies the configured level to the workspace and commits the changes. It writes missing or modified files. It removes handforge's own unmodified files that the level no longer uses, such as the ignore files when you leave `strict`. Files you edited are kept, and it tells you about them.

Each challenge repository has its own copy of the files, committed in its first commit so that they travel with the public repository. `handforge repo guard`, run inside a challenge repository, restores them for the configured level.

## Files and their sources

Every file is rendered from a template in [`templates/guard/`](../templates/guard/). The tutor and strict policy texts (`policy-tutor.md`, `policy-strict.md`) are shared by every instruction file.

| File | Read by | Levels | Official format documentation |
| --- | --- | --- | --- |
| `llms.txt` | Any agent or crawler that looks for it | all | [llmstxt.org](https://llmstxt.org/) |
| `AGENTS.md` | Codex, Cursor, Copilot coding agent, Amp, Jules and others | tutor, strict | [agents.md](https://agents.md/), [Codex: AGENTS.md](https://learn.chatgpt.com/docs/agent-configuration/agents-md) |
| `CLAUDE.md` | Claude Code | tutor, strict | [Claude Code: memory](https://code.claude.com/docs/en/memory) |
| `GEMINI.md` | Gemini CLI, Gemini Code Assist | tutor, strict | [Gemini CLI: GEMINI.md](https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/gemini-md.md) |
| `.github/copilot-instructions.md` | GitHub Copilot (chat, code review, coding agent) | tutor, strict | [GitHub: repository custom instructions](https://docs.github.com/en/copilot/how-tos/copilot-on-github/customize-copilot/add-custom-instructions/add-repository-instructions) |
| `.cursor/rules/handforge.mdc` | Cursor | tutor, strict | [Cursor: rules](https://docs.grok.com/build/agents-window/rules) |
| `.claude/settings.json` | Claude Code | tutor, strict | [Claude Code: settings](https://code.claude.com/docs/en/settings), [permissions](https://code.claude.com/docs/en/permissions), [hooks](https://code.claude.com/docs/en/hooks) |
| `.vscode/settings.json` | VS Code (and forks that read it) | tutor, strict | [VS Code: Copilot settings](https://code.visualstudio.com/docs/copilot/reference/copilot-settings), [VS Code: set up and turn off AI features](https://code.visualstudio.com/docs/setup/copilot) |
| `.zed/settings.json` | Zed | tutor, strict | [Zed: AI configuration](https://zed.dev/docs/ai/configuration), [Zed: all settings](https://zed.dev/docs/reference/all-settings) |
| `.lazy.lua` | lazy.nvim / LazyVim (the Omarchy default editor) | tutor, strict | [lazy.nvim: configuration (`local_spec`)](https://lazy.folke.io/configuration), [LazyVim: extras](https://www.lazyvim.org/extras) |
| `.nvim.lua` | Neovim with `'exrc'` set | tutor, strict | [Neovim: `'exrc'`](https://neovim.io/doc/user/options.html#'exrc') |
| `.cursorignore` | Cursor | strict | [Cursor: ignore files](https://docs.grok.com/build/agents-window/reference/ignore-file) |
| `.aiexclude` | Gemini Code Assist, Android Studio | strict | [Gemini Code Assist: `.aiexclude`](https://docs.cloud.google.com/gemini/docs/codeassist/create-aiexclude-file) |
| `.geminiignore` | Gemini CLI | strict | [Gemini CLI: `.geminiignore`](https://github.com/google-gemini/gemini-cli/blob/main/docs/cli/gemini-ignore.md) |
| `.codeiumignore` | Devin Desktop (formerly Windsurf/Codeium) | strict | [Devin Desktop: ignore files](https://docs.devin.ai/desktop/context-awareness/devin-ignore) |
| `.aiderignore` | aider | strict | [aider: options (`--aiderignore`)](https://aider.chat/docs/config/options.html) |

The workspace and each challenge repository get the same set. The paths in `.claude/settings.json` and the ignore files are relative to where they are installed: `challenges/` in the workspace, and the repository root in a challenge repository. In a challenge repository, `llms.txt` names the challenge, or the arc for an arc repository.

## Claude Code

Claude Code is the one agent where the policy is enforced rather than requested. There are two layers.

**Permission deny rules** (`permissions.deny`). Claude Code evaluates these whatever the hook decides.

- In the workspace, the deny rules cover:
  - `Edit(/challenges/*/src/**)`, plus `tests/`, `benches/`, `examples/` and `crates/`;
  - `Edit(/challenges/**/*.rs)` and the other source and manifest extensions (`ts`, `tsx`, `js`, `jsx`, `mjs`, `cjs`, `toml`, `json`, `lock`).
- A challenge repository has the same rules, anchored at its root (`Edit(/src/**)`, `Edit(*.rs)` and so on).
- `strict` adds `Read(...)` rules for the same paths. A `Read` deny also blocks edits.

**The `PreToolUse` hook.** It runs `handforge guard hook` for `Edit|Write|MultiEdit|NotebookEdit|Bash|PowerShell`, in exec form (`"command": "handforge", "args": ["guard", "hook"]`). It needs `handforge` on `PATH`.

What the docs say, and the choices that follow from them:

- `Edit(...)` rules apply to every built-in file-editing tool. `Write(...)`, `MultiEdit(...)` and `NotebookEdit(...)` rules don't match anything, so the settings only use `Edit`.
- Paths in rules use gitignore syntax. `/path` is relative to the project root when the rule is in project settings, and a bare pattern like `*.rs` matches at any depth.
- A `!` exception can't reopen a file inside a directory that is denied as a whole. So the rules can't say "everything under `challenges/` except `NOTES.md` and `docs/`". They list the source directories and extensions instead (Markdown is never denied). The hook enforces the exact rule: everything in a challenge repository except `NOTES.md`, `docs/` and build output.
- Claude Code reads `.claude/settings.json` from the directory the session starts in, not from parent directories. That is why every challenge repository has its own copy.
- The hook receives JSON on stdin (`hook_event_name`, `tool_name`, `tool_input`, `cwd`, …). `file_path` (and `notebook_path` for `NotebookEdit`) is absolute.
- To deny, the hook prints the following and exits 0. To allow, it prints nothing, so that Claude Code's normal permission prompts still apply. (Printing `"allow"` would skip them.)

  ```json
  {"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": "…"}}
  ```

- If the hook can't parse its input, it denies the call. If `handforge` isn't installed, the command fails, Claude Code treats that as a non-blocking error, and the deny rules still apply.

### What the hook decides

A path belongs to a challenge repository when one of its parent directories has `.handforge-challenge.toml`, inside or outside a workspace (for example a clone at `~/code/handforge-gzip`). A path under `challenges/<dir>/` of a workspace also counts, even before the marker exists.

Before the check, paths are resolved:

- relative paths against the call's `cwd`, which `cd` and `pushd` in the command update;
- `~` and `$HOME` are expanded;
- `.` and `..` are removed;
- symlinks are resolved.

**Allowed** in a challenge repository: `NOTES.md`, `docs/**`, and the build output directories `target/`, `node_modules/` and `dist/`. Outside challenge repositories, including the workspace journal, everything is allowed. Everything is also allowed when the enclosing workspace has `guard = "off"`.

**File tools.** `Edit`, `Write`, `MultiEdit` and `NotebookEdit` are denied when they target a challenge repository. `Read`, `Grep`, `Glob`, web tools and the rest are allowed.

**Shell commands.** The command is split into simple commands. A quote-aware pre-pass marks the operators and drops comments, unquoted newlines separate commands, and heredoc bodies are kept for analysis. Each command is then split into words with [`shell-words`](https://docs.rs/shell-words). The hook looks through wrappers (`sudo`, `env`, `timeout`, `nice`, `nohup`, `command`, `exec`, `xargs`, variable assignments). A command is denied when one of these targets a challenge path:

- an output redirection (`>`, `>>`, `>|`, `&>`, `2>`; duplicating a descriptor with `2>&1` is fine);
- `tee`, `sed -i`/`--in-place`, `perl -i`;
- `cp`, `install`, `ln` and `rsync` (the destination); `mv`, `rm`, `rmdir`, `unlink`, `shred`, `touch` and `truncate`; `dd of=`;
- `patch`;
- `git apply`, `am`, `restore`, `cherry-pick`, `revert`, `mv`, `rm`, `checkout -- <paths>`, `reset --hard` and `stash pop/apply`, including with `git -C <dir>`;
- `cargo fix` and `cargo clippy --fix`;
- `find … -delete`, or `find … -exec` with a write command;
- a write command run through `xargs` in a challenge repository;
- an interpreter one-liner (`python -c`, `node -e`, `ruby -e`, `perl -e`, `php -r`, `deno eval`, an `awk` program) or a heredoc fed to an interpreter, when its code mentions a challenge path;
- `sh -c`, `bash -c` and `eval` strings, and heredocs fed to a shell, which are analyzed like a command line;
- PowerShell `Set-Content`, `Add-Content`, `Out-File`, `New-Item`, `Remove-Item`, `Move-Item`, `Copy-Item`, `Clear-Content` and `Rename-Item`.

Everything else is allowed: `cargo build`, `cargo test`, `cargo run`, `handforge check`, git reads and commits, formatters, and redirections to `/tmp` or `/dev/null`.

Every denial explains tutor mode to the agent: the code must be written by the learner, by hand, and the agent may only explain.

### Limits

These heuristics catch the usual ways an agent writes files. A determined agent can still get around them, for example with a script file written outside the repository and then run, a variable that holds a path, or a program that computes the path. Those cases are left to the instruction files and to the learner's own commitment.

The last step of OpenSpec task 9.3, confirming in a real Claude Code session that an edit to `challenges/*/src` is blocked, has to be done by hand. Automated tests run the hook over recorded payloads only.

## Instruction files

- **`AGENTS.md`** is plain Markdown that many agents read. Codex merges `AGENTS.md` files from the repository root down to the current directory, and also reads `AGENTS.override.md`. By default, Codex reads at most 32 KiB of project instructions. handforge's files are far smaller.
- **`CLAUDE.md`** and **`GEMINI.md`** are read hierarchically, from parent directories too. So the workspace copy also covers agents started inside `challenges/`.
- **`.github/copilot-instructions.md`** is plain Markdown. Copilot also reads `AGENTS.md`.
- **Cursor rules** must be `.mdc` files in `.cursor/rules/`, with front matter (`description`, `globs`, `alwaysApply`). The handforge rule uses `alwaysApply: true`. Cursor's docs at `cursor.com/docs` now redirect to `docs.grok.com/build/agents-window/…`, and the links above point there.

## Editor settings

- **VS Code**, `.vscode/settings.json`:
  - `chat.disableAIFeatures: true` hides and turns off the built-in AI features;
  - `github.copilot.enable: {"*": false}` turns off completions in every language;
  - `github.copilot.nextEditSuggestions.enabled: false` and `editor.inlineSuggest.enabled: false` turn off inline and next-edit suggestions;
  - `chat.agent.enabled: false` turns off agent mode.

  Workspace settings apply when the folder is opened, so this covers both the workspace and a challenge repository opened on its own.
- **Zed**, `.zed/settings.json`: `disable_ai: true` and `edit_predictions.provider: "none"`. Zed's docs describe these keys for the user settings file. They don't say whether `disable_ai` is honored in project settings, so it hasn't been verified there. If Zed still offers AI, set it in your user settings.
- **LazyVim / lazy.nvim**, `.lazy.lua`:
  - lazy.nvim loads a project's `.lazy.lua` when `local_spec` is on, which is the default, after you trust the file once.
  - The file disables the plugins behind LazyVim's AI extras (copilot, copilot-chat, supermaven, codeium/windsurf, tabnine, avante, sidekick, claudecode) and a few common others with `enabled = false`.
  - It also stops the built-in `copilot` language server that the `copilot-native` extra starts.
- **Neovim**, `.nvim.lua`: read when `'exrc'` is set, after a trust prompt. It sets the `copilot.vim` and `codeium.vim` globals off and stops the `copilot` language server.

## Ignore files (strict)

The ignore files use gitignore syntax.

- In the workspace they contain `/challenges/`.
- In a challenge repository they list the source directories, source extensions and manifests, not `*`. This keeps `NOTES.md`, `docs/` and the instruction files readable, so that an agent can still read the policy that tells it to decline.

Gemini Code Assist's docs are inconsistent about `!` negation in `.aiexclude`, so the patterns use no negation. Windsurf is now Devin Desktop: it reads `.devinignore` and still reads the legacy `.codeiumignore`, which handforge installs.

Ignore files mostly hide code from indexing and completion, not from agents:

- Cursor's docs say `.cursorignore` doesn't block terminal or MCP tool access.
- Devin's docs say its ignore file doesn't block the file tools of its local agent.

That is one more reason the policy files and the Claude Code hook exist.

## `llms.txt`

The [llmstxt.org](https://llmstxt.org/) format is:

1. an H1 title (required);
2. a `>` blockquote summary;
3. optional Markdown paragraphs and lists;
4. H2 sections that are lists of `[name](url): notes` links.

H2 headings are reserved for those link lists. So the rules go under an H3 heading, `### Rules for AI agents`, and `## Learn more` holds the links. The same layout is used in:

- the handforge repository root;
- every content bundle;
- every workspace;
- every challenge repository.

## Integrity

`handforge guard status [--json]` compares the SHA-256 of every installed file with the template rendered for the configured level, in the workspace and in each started challenge repository. A file can be `ok`, `missing` or `modified`, and the command exits 1 if any file isn't `ok`.

`handforge status` shows the result in its header (`guard: tutor ✓`, `guard: tutor ✗` or `guard: off`) with a warning that names each file, and `status --json` has a `guard` field. `handforge doctor` reports the same check and exits 1 when it fails.

To fix problems:

- `handforge guard install` restores the workspace files;
- `handforge repo guard`, in a challenge repository, restores that repository's files.
