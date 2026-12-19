//! `handforge complete [id] [--ai-use …] [--hand-written] [--no-retro]`:
//! record a completion. It needs a passing evaluation of the public
//! repository, records the evaluated URL and commit with the learner's
//! attestation, and creates the retrospective journal entry.

use std::process::ExitCode;

use anyhow::{Context, Result};
use handforge_core::events::{AiUse, EventKind};

use crate::cli::{CompleteArgs, Global};
use crate::docs;
use crate::exit::{refused, usage};
use crate::prompt;
use crate::session::Session;

/// The learner's attestation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Statement {
    pub ai_use: AiUse,
    /// The learner confirmed writing every line by hand.
    pub hand_written: bool,
}

fn parse_ai_use(s: &str) -> Option<AiUse> {
    match s.trim() {
        "none" => Some(AiUse::None),
        "explanations-only" => Some(AiUse::ExplanationsOnly),
        "generated-code" => Some(AiUse::GeneratedCode),
        _ => None,
    }
}

impl Statement {
    /// Asks interactively: AI use first, then the hand-written confirmation.
    pub fn ask() -> Result<Statement> {
        let ai_use = prompt::ask_valid(
            "How did you use AI for this challenge? none, explanations-only or generated-code",
            "none",
            |s| {
                parse_ai_use(s)
                    .ok_or_else(|| "answer none, explanations-only or generated-code".to_string())
            },
        )?;
        if ai_use == AiUse::GeneratedCode {
            return Ok(Statement {
                ai_use,
                hand_written: false,
            });
        }
        if !prompt::confirm("Did you write every line of the solution by hand?", false)? {
            return Err(refused(
                "if AI wrote any of the code, report it honestly with `--ai-use generated-code`; nothing was recorded",
            ));
        }
        Ok(Statement {
            ai_use,
            hand_written: true,
        })
    }

    fn from_args(a: &CompleteArgs) -> Result<Statement> {
        let Some(raw) = &a.ai_use else {
            if prompt::interactive() {
                return Statement::ask();
            }
            return Err(usage(
                "report your AI use with `--ai-use none|explanations-only|generated-code` (and `--hand-written` to confirm you wrote the code by hand)",
            ));
        };
        let ai_use = parse_ai_use(raw).ok_or_else(|| {
            usage(format!(
                "--ai-use `{raw}` must be none, explanations-only or generated-code"
            ))
        })?;
        if ai_use == AiUse::GeneratedCode {
            return Ok(Statement {
                ai_use,
                hand_written: false,
            });
        }
        let hand_written = a.hand_written
            || prompt::confirm("Did you write every line of the solution by hand?", false)
                .map_err(|_| {
                    usage("confirm that you wrote the code by hand with `--hand-written`, or report `--ai-use generated-code`")
                })?;
        if !hand_written {
            return Err(refused(
                "if AI wrote any of the code, report it honestly with `--ai-use generated-code`; nothing was recorded",
            ));
        }
        Ok(Statement {
            ai_use,
            hand_written,
        })
    }
}

pub fn run(g: &Global, a: CompleteArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let id = s.unlocked_challenge(a.id.as_deref())?;
    check_completable(&s, &id)?;
    let statement = Statement::from_args(&a)?;
    complete(&mut s, &id, &statement, a.no_retro)
}

/// Refuses unless the challenge is active and has a passing evaluation.
fn check_completable(s: &Session, id: &str) -> Result<()> {
    let progress = s.progress();
    let cp = progress
        .get(id)
        .context("unlocked challenge has progress")?;
    if cp.completed.is_some() {
        return Err(refused(format!("`{id}` is already completed")));
    }
    if cp.skipped {
        return Err(refused(format!(
            "`{id}` is skipped; run `handforge unskip {id}` first"
        )));
    }
    if cp.passing_evaluation().is_none() {
        return Err(refused(format!(
            "`{id}` has no passing evaluation. Completion needs a passing `handforge submit` of the public repository; local `handforge check` results are not enough"
        )));
    }
    Ok(())
}

/// Records the completion from the latest passing evaluation, creates the
/// retro, and processes releases the completion frees up.
pub fn complete(
    s: &mut Session,
    id: &str,
    statement: &Statement,
    no_retro: bool,
) -> Result<ExitCode> {
    check_completable(s, id)?;
    let progress = s.progress();
    let cp = progress
        .get(id)
        .context("unlocked challenge has progress")?;
    let eval = cp.passing_evaluation().expect("checked").clone();
    let seq_slug = cp.numbered_slug();
    let title = s.content.title(id);
    s.append(vec![EventKind::ChallengeCompleted {
        challenge: id.to_string(),
        ai_use: statement.ai_use,
        pledge: statement.hand_written,
        repo_url: Some(eval.url.clone()),
        path: eval.path.clone(),
        commit: Some(eval.commit.clone()),
    }])?;
    let short = &eval.commit[..eval.commit.len().min(7)];
    println!("completed {title} (`{id}`): {} at {short}", eval.url);
    if statement.ai_use == AiUse::GeneratedCode {
        println!(
            "recorded honestly as `generated-code`: it counts as completed but not hand-written, and the hand-written streak starts again"
        );
    }

    let rel = format!("journal/{seq_slug}.md");
    let path = s.ws.root.join(&rel);
    if path.exists() {
        println!("kept your existing retro {rel}");
    } else {
        let date = s.format_local(s.now);
        docs::write_file(&path, &retro_template(&title, &date, &eval.url, short))?;
        println!("wrote the retro template {rel}");
    }
    let editor_set = ["VISUAL", "EDITOR"]
        .iter()
        .any(|v| std::env::var(v).is_ok_and(|e| !e.trim().is_empty()));
    if !no_retro && (editor_set || prompt::interactive()) {
        docs::open_in_editor(&path)?;
    }
    s.advance()?;
    // Closes the release issue (and opens one for a release this freed up).
    for w in crate::issues::sync(s) {
        eprintln!("warning: {w}");
    }
    Ok(ExitCode::SUCCESS)
}

fn retro_template(title: &str, date: &str, url: &str, short: &str) -> String {
    format!(
        "# Retro: {title}\n\nCompleted {date} · {url} at {short}\n\n## What I built\n\n\n## What I learned\n\n\n## What was hard\n\n\n## How production systems differ\n\n\n## What I would optimize next\n\n"
    )
}
