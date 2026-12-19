//! `handforge hint [--milestone <id>] [--challenge <id>] [--list] [--yes]`:
//! progressive hints. Each reveal is confirmed first and recorded as a
//! `hint_revealed` event; `--list` shows only hints already revealed.

use std::process::ExitCode;

use anyhow::{Context, Result};
use handforge_content::lint::{hint_files, parse_milestone_heading};
use handforge_content::load::LoadedChallenge;
use handforge_content::markdown::Document;
use handforge_content::render::terminal;
use handforge_core::events::EventKind;
use handforge_core::model::Milestone;
use handforge_core::progress::ChallengeProgress;

use crate::cli::{Global, HintArgs};
use crate::exit::{refused, usage};
use crate::prompt;
use crate::session::Session;

pub fn run(g: &Global, a: HintArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let id = s.unlocked_challenge(a.challenge.as_deref())?;
    let progress = s.progress();
    let cp = progress
        .get(&id)
        .context("unlocked challenge has progress")?;
    let ch = s.content.get(&id).with_context(|| {
        format!("`{id}` is not in the installed content; run `handforge update`")
    })?;
    let milestone = match &a.milestone {
        Some(m) => ch
            .manifest
            .milestones
            .iter()
            .find(|ms| ms.id == *m)
            .ok_or_else(|| {
                let ids: Vec<&str> = ch
                    .manifest
                    .milestones
                    .iter()
                    .map(|m| m.id.as_str())
                    .collect();
                usage(format!(
                    "`{id}` has no milestone `{m}`; its milestones are {}",
                    ids.join(", ")
                ))
            })?,
        None => {
            current_milestone(ch, cp).ok_or_else(|| refused(format!("`{id}` has no milestones")))?
        }
    };

    if a.list {
        let milestones: Vec<&Milestone> = match &a.milestone {
            Some(_) => vec![milestone],
            None => ch.manifest.milestones.iter().collect(),
        };
        list(ch, cp, &milestones);
        return Ok(ExitCode::SUCCESS);
    }

    let m = &milestone.id;
    let available = hint_files(ch).get(m).cloned().unwrap_or_default();
    let revealed = cp.hints.get(m).copied().unwrap_or(0);
    let next = revealed + 1;
    if !available.contains(&next) {
        let seen = if revealed == 0 {
            "this milestone has no hints".to_string()
        } else {
            format!("you have seen all {revealed}")
        };
        println!(
            "no hints remain for milestone `{m}` ({}): {seen}.",
            milestone.title
        );
        println!(
            "The Pitfalls section of the guide for this milestone covers the common mistakes: {}",
            pitfalls_ref(ch, milestone)
        );
        println!("Read it with `handforge open guide --challenge {id}`.");
        return Ok(ExitCode::SUCCESS);
    }
    let total = available.len();
    let question = format!(
        "Reveal hint {next} of {total} for milestone `{m}` ({}) of `{id}`?",
        milestone.title
    );
    if !prompt::confirm(&question, a.yes)? {
        println!("no hint revealed");
        return Ok(ExitCode::SUCCESS);
    }
    let text = read_hint(ch, m, next)?;
    let mut shown = heading(next, total, milestone);
    shown.push_str(&render(ch, &text));
    let remaining = total.saturating_sub(next as usize);
    if remaining > 0 {
        shown.push_str(&format!(
            "\n{remaining} more hint(s) for `{m}`: `handforge hint --milestone {m}`\n"
        ));
    }
    let m = m.clone();
    s.append(vec![EventKind::HintRevealed {
        challenge: id.clone(),
        milestone: m,
        hint: next,
    }])?;
    print!("{shown}");
    Ok(ExitCode::SUCCESS)
}

/// The first core milestone not passed yet, then the first optional one, else
/// the last milestone.
fn current_milestone<'a>(ch: &'a LoadedChallenge, cp: &ChallengeProgress) -> Option<&'a Milestone> {
    let passed =
        |m: &Milestone| cp.local_passes.contains(&m.id) || cp.verified_passes.contains(&m.id);
    let ms = &ch.manifest.milestones;
    ms.iter()
        .find(|m| m.core && !passed(m))
        .or_else(|| ms.iter().find(|m| !passed(m)))
        .or_else(|| ms.last())
}

fn list(ch: &LoadedChallenge, cp: &ChallengeProgress, milestones: &[&Milestone]) {
    let files = hint_files(ch);
    let mut shown = 0;
    for ms in milestones {
        let revealed = cp.hints.get(&ms.id).copied().unwrap_or(0);
        let total = files.get(&ms.id).map_or(0, Vec::len);
        for n in 1..=revealed {
            match read_hint(ch, &ms.id, n) {
                Ok(text) => {
                    if shown > 0 {
                        println!();
                    }
                    print!("{}", heading(n, total, ms));
                    print!("{}", render(ch, &text));
                    shown += 1;
                }
                Err(e) => eprintln!("warning: {e:#}"),
            }
        }
    }
    if shown == 0 {
        println!(
            "no hints revealed yet for `{}`; reveal one with `handforge hint`",
            ch.manifest.id
        );
    }
}

fn read_hint(ch: &LoadedChallenge, milestone: &str, n: u32) -> Result<String> {
    let path = ch.dir.join("hints").join(format!("{milestone}-{n}.md"));
    std::fs::read_to_string(&path)
        .with_context(|| format!("cannot read hint {n} of `{milestone}`; run `handforge update`"))
}

fn heading(n: u32, total: usize, ms: &Milestone) -> String {
    format!("── Hint {n} of {total} · {} ({}) ──\n\n", ms.id, ms.title)
}

fn render(ch: &LoadedChallenge, text: &str) -> String {
    let mut opts = terminal::TerminalOptions::new(&ch.dir);
    opts.width = terminal::detect_width();
    terminal::render(&Document::parse(text), &opts)
}

/// `…/guide.md#<anchor>` of the milestone's Pitfalls subsection, or of the
/// milestone section when it has none.
fn pitfalls_ref(ch: &LoadedChallenge, ms: &Milestone) -> String {
    let path = ch.dir.join("guide.md");
    let n = ch
        .manifest
        .milestones
        .iter()
        .position(|m| m.id == ms.id)
        .map_or(0, |i| i + 1);
    let anchor = std::fs::read_to_string(&path).ok().and_then(|text| {
        let doc = Document::parse(&text);
        let mut in_milestone = false;
        let mut section = None;
        for h in doc.headings() {
            if h.level <= 2 {
                in_milestone = h.level == 2 && parse_milestone_heading(&h.text) == Some(n);
                if in_milestone {
                    section = Some(h.anchor.clone());
                }
            } else if in_milestone && h.level == 3 && h.text.trim() == "Pitfalls" {
                return Some(h.anchor.clone());
            }
        }
        section
    });
    match anchor {
        Some(a) => format!("{}#{a}", path.display()),
        None => path.display().to_string(),
    }
}
