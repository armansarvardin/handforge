//! `handforge submit [id] [--ref <ref>] [--push] [--json]` and
//! `handforge verify [id | --all]`: evaluate a pushed commit of the public
//! repository from a clean extraction of its tracked files, never the local
//! working tree.

use std::process::ExitCode;
use std::time::Duration;

use anyhow::{Context, Result};
use handforge_content::load::LoadedChallenge;
use handforge_core::events::{
    BenchOutcome, EventKind, MilestoneOutcome, Verdict, VerificationOutcome,
};
use handforge_harness::{BenchRequest, ChallengeTarget, CheckReport, CheckRequest, run_bench};
use serde_json::json;

use crate::cli::{Global, SubmitArgs, VerifyArgs};
use crate::commands::check::{INTERRUPTED, execute, installed};
use crate::exit::{refused, usage};
use crate::git::Git;
use crate::prompt;
use crate::remote::{self, Mirror};
use crate::session::Session;

/// Everything one evaluation found out.
pub struct EvalResult {
    pub report: CheckReport,
    pub outcomes: Vec<MilestoneOutcome>,
    pub bench: Vec<BenchOutcome>,
    pub bench_text: Option<String>,
    pub verdict: Verdict,
    pub warnings: Vec<String>,
}

/// Extracts `sha` from the mirror into a new temporary directory, builds it,
/// enforces the dependency policy and runs every milestone plus arc
/// regressions, then the benchmarks of performance milestones. `Ok(None)`
/// means the run was interrupted.
pub fn evaluate(
    s: &Session,
    ch: &LoadedChallenge,
    language: &str,
    mirror: &Mirror,
    sha: &str,
    path: Option<&str>,
) -> Result<Option<EvalResult>> {
    let tmp = tempfile::Builder::new()
        .prefix("handforge-eval-")
        .tempdir()
        .context("cannot create a temporary directory")?;
    mirror.extract(sha, tmp.path())?;
    let source = match path {
        Some(p) => tmp.path().join(p),
        None => tmp.path().to_path_buf(),
    };
    if !source.is_dir() {
        return Err(refused(format!(
            "commit {} has no directory `{}`; fix the link with `handforge repo link <url> --path <dir>`",
            short(sha),
            path.unwrap_or(".")
        )));
    }
    let mut warnings = Vec::new();
    for notice in ["llms.txt", "AGENTS.md"] {
        let has = [source.as_path(), tmp.path()].iter().any(|d| {
            std::fs::read_to_string(d.join(notice))
                .is_ok_and(|t| t.to_ascii_lowercase().contains("handforge"))
        });
        if !has {
            warnings.push(format!(
                "the public repository has no handforge `{notice}`, so it does not tell AI agents that the challenge is human-only; run `handforge repo guard` and push"
            ));
        }
    }

    let target = ChallengeTarget::all_milestones(&ch.dir, ch.manifest.clone());
    let mut req = CheckRequest::new(&source, target, language);
    req.arc_parts = arc_parts(s, ch);
    req.build_timeout = Duration::from_secs(s.ws.config.submission.build_timeout_secs);
    req.challenges_root = Some(s.ws.challenges_dir());
    let Some(report) = execute(&req)? else {
        return Ok(None);
    };

    let mut outcomes = report.milestone_outcomes();
    let mut bench = Vec::new();
    let mut bench_text = None;
    let built = matches!(
        report.status,
        handforge_harness::RunStatus::Pass | handforge_harness::RunStatus::Fail
    );
    let performance: Vec<&str> = ch
        .manifest
        .milestones
        .iter()
        .filter(|m| m.performance)
        .map(|m| m.id.as_str())
        .collect();
    if built && ch.manifest.bench.is_some() && !performance.is_empty() {
        let mut breq = BenchRequest::new(&source, &ch.dir, ch.manifest.clone(), language);
        breq.scale = s.ws.config.bench.scale;
        breq.skip_build = true;
        match run_bench(&breq, &mut std::io::stderr()) {
            Ok(b) => {
                for o in outcomes
                    .iter_mut()
                    .filter(|o| performance.contains(&o.milestone.as_str()))
                {
                    if b.milestone_gate(&o.milestone) == Some(false) {
                        o.passed = false;
                    }
                }
                bench = b.outcomes();
                bench_text = Some(b.text());
            }
            Err(handforge_harness::HarnessError::Interrupted) => return Ok(None),
            Err(e) => warnings.push(format!("the benchmarks could not run: {e}")),
        }
    }
    let verdict = match report.verdict() {
        Verdict::Pass => {
            let own = outcomes.iter().filter(|o| o.core).all(|o| o.passed);
            if own {
                Verdict::Pass
            } else {
                Verdict::Incomplete
            }
        }
        other => other,
    };
    Ok(Some(EvalResult {
        report,
        outcomes,
        bench,
        bench_text,
        verdict,
        warnings,
    }))
}

fn arc_parts(s: &Session, ch: &LoadedChallenge) -> Vec<ChallengeTarget> {
    let Some(arc) = &ch.manifest.arc else {
        return vec![];
    };
    s.content
        .track
        .arc_parts(&arc.id)
        .into_iter()
        .filter(|p| p.manifest.arc.as_ref().is_some_and(|a| a.part < arc.part))
        .map(|p| ChallengeTarget::core_milestones(&p.dir, p.manifest.clone()))
        .collect()
}

pub fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

pub fn run(g: &Global, a: SubmitArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let started = s.started_challenge(a.id.as_deref())?;
    let id = started.id.clone();
    let progress = s.progress();
    let cp = progress
        .get(&id)
        .context("started challenge has progress")?;
    let link = cp.repo.clone().ok_or_else(|| {
        refused(format!(
            "`{id}` has no public repository linked; run `handforge repo link <url>` or `handforge repo create` first"
        ))
    })?;
    let dir = &started.dir;
    let rev = a.r#ref.as_deref().unwrap_or("HEAD");
    let sha = Git::resolve_commit(dir, rev).ok_or_else(|| {
        usage(format!(
            "cannot resolve `{rev}` to a commit in {}",
            s.ws.rel(dir)
        ))
    })?;
    if !Git::porcelain(dir).trim().is_empty() {
        eprintln!(
            "warning: uncommitted changes are not part of the evaluation; handforge evaluates the pushed commit {}",
            short(&sha)
        );
    }
    if a.push {
        Git::push(dir, &["origin", "HEAD"]).map_err(|e| refused(e.0))?;
        if a.r#ref.is_some() && Git::is_tag(dir, rev) {
            Git::push(dir, &["origin", &format!("refs/tags/{rev}")]).map_err(|e| refused(e.0))?;
        }
    }
    // Must be public before anything is fetched or built.
    remote::ls_remote(&link.url).map_err(|e| match e {
        remote::AccessError::Unreachable { url, detail } => refused(format!(
            "evaluation needs to fetch the public repository {url}, but it cannot be reached ({detail}). Connect to the network and run `handforge submit` again; nothing was evaluated"
        )),
        other => other.to_error(),
    })?;
    let mirror = Mirror::fetch(&link.url)?;
    if !mirror.reachable(&sha) {
        let n = Git::count_unpushed(dir, &sha);
        let what = if n > 0 {
            format!(
                "{n} commit{} of {} {} not on the public remote {}",
                if n == 1 { "" } else { "s" },
                short(&sha),
                if n == 1 { "is" } else { "are" },
                link.url
            )
        } else {
            format!(
                "commit {} is not on any branch or tag of {} (was it force-pushed away?)",
                short(&sha),
                link.url
            )
        };
        return Err(refused(format!(
            "{what}. Push with `git push`, or run `handforge submit --push`; nothing was evaluated"
        )));
    }
    let ch = installed(&s.content, &id)?;
    let version = s.content.version.clone();
    eprintln!(
        "evaluating {} at {} (content {version}) from a clean checkout",
        link.url,
        short(&sha)
    );
    let Some(result) = evaluate(
        &s,
        ch,
        &started.language,
        &mirror,
        &sha,
        link.path.as_deref(),
    )?
    else {
        return Ok(ExitCode::from(INTERRUPTED));
    };
    let ch_title = ch.manifest.title.clone();
    let milestone_titles: Vec<(String, String, bool)> = ch
        .manifest
        .milestones
        .iter()
        .map(|m| (m.id.clone(), m.title.clone(), m.core))
        .collect();

    s.append(vec![EventKind::EvaluationRecorded {
        challenge: id.clone(),
        url: link.url.clone(),
        path: link.path.clone(),
        commit: sha.clone(),
        content_version: version.clone(),
        milestones: result.outcomes.clone(),
        bench: result.bench.clone(),
        verdict: result.verdict,
    }])?;

    if a.json {
        let doc = json!({
            "challenge": id,
            "url": link.url,
            "path": link.path.clone().unwrap_or_else(|| ".".into()),
            "commit": sha,
            "content_version": version,
            "verdict": result.verdict.as_str(),
            "milestones": result.outcomes,
            "arc_regressions": result.report.arc_outcomes().into_iter().map(|(c, o)| json!({"challenge": c, "outcome": o})).collect::<Vec<_>>(),
            "bench": result.bench,
            "warnings": result.warnings,
            "checks": serde_json::from_str::<serde_json::Value>(&result.report.to_json())?,
        });
        println!("{}", serde_json::to_string_pretty(&doc)?);
    } else {
        print_report(&link.url, &sha, &version, &result, &milestone_titles);
    }
    for w in &result.warnings {
        eprintln!("warning: {w}");
    }
    if result.verdict != Verdict::Pass {
        return Ok(ExitCode::from(crate::exit::FAILED));
    }
    let completed = s.progress().get(&id).is_some_and(|c| c.completed.is_some());
    if !completed && !a.json {
        if prompt::interactive()
            && prompt::confirm(
                &format!("Every core milestone of {ch_title} passes. Complete `{id}` now?"),
                false,
            )?
        {
            return super::complete::complete(
                &mut s,
                &id,
                &super::complete::Statement::ask()?,
                false,
            );
        }
        println!(
            "Every core milestone passes. Record the completion with `handforge complete {id}`."
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn print_report(
    url: &str,
    sha: &str,
    version: &str,
    r: &EvalResult,
    milestones: &[(String, String, bool)],
) {
    println!("evaluated {url} at {} (content {version})", short(sha));
    println!();
    print!("{}", r.report.text());
    if let Some(b) = &r.bench_text {
        println!();
        print!("{b}");
    }
    println!();
    println!("milestones:");
    for (id, title, core) in milestones {
        let outcome = r.outcomes.iter().find(|o| o.milestone == *id);
        let state = match (outcome.map(|o| o.passed), core) {
            (Some(true), _) => "passed",
            (_, true) => "failed",
            (_, false) => "not yet passed",
        };
        println!(
            "  {id:<4} {:<8} {state:<15} {title}",
            if *core { "core" } else { "stretch" }
        );
    }
    for (c, o) in r.report.arc_outcomes() {
        println!(
            "  regression: {c} {} {}",
            o.milestone,
            if o.passed { "passed" } else { "failed" }
        );
    }
    println!();
    match r.verdict {
        Verdict::Pass => println!("verdict: pass — every core milestone passes"),
        Verdict::Incomplete => {
            println!("verdict: incomplete — not every core milestone passes yet")
        }
        Verdict::BuildFailed => match r.report.build.as_ref().map(|b| &b.status) {
            Some(handforge_harness::BuildStatus::TimedOut) => println!(
                "verdict: build timed out — building the pushed commit {} took longer than the evaluation limit (`submission.build_timeout`)",
                short(sha)
            ),
            _ => println!(
                "verdict: build failed — the build failed from a clean checkout of the pushed commit {}. Commit and push every file the build needs (`git status` lists untracked files)",
                short(sha)
            ),
        },
        Verdict::PolicyViolation => {
            println!("verdict: dependency policy violated — remove the dependencies listed above")
        }
    }
}

pub fn verify(g: &Global, a: VerifyArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let progress = s.progress();
    let targets: Vec<String> = match (&a.id, a.all) {
        (Some(id), _) => {
            let c = progress
                .get(id)
                .filter(|c| c.completed.is_some())
                .ok_or_else(|| {
                    refused(format!(
                        "`{id}` is not completed; `verify` re-evaluates completed challenges"
                    ))
                })?;
            vec![c.id.clone()]
        }
        (None, true) => progress
            .challenges
            .iter()
            .filter(|c| c.completed.is_some())
            .map(|c| c.id.clone())
            .collect(),
        (None, false) => {
            return Err(usage("name a completed challenge or pass --all"));
        }
    };
    if targets.is_empty() {
        println!("no completed challenge to verify");
        return Ok(ExitCode::SUCCESS);
    }
    let version = s.content.version.clone();
    let mut failed = false;
    for id in targets {
        let progress = s.progress();
        let cp = progress.get(&id).expect("listed above");
        let done = cp.completed.clone().expect("completed");
        let (Some(url), Some(commit)) = (done.repo_url.clone(), done.commit.clone()) else {
            println!("{id}: unverifiable — the completion records no repository and commit");
            failed = true;
            continue;
        };
        let language = cp
            .started
            .as_ref()
            .map_or_else(|| s.ws.config.language.clone(), |st| st.language.clone());
        let unreachable = |reason: String| -> (VerificationOutcome, Vec<MilestoneOutcome>, String) {
            (VerificationOutcome::Unreachable, vec![], reason)
        };
        let (outcome, milestones, note) = match remote::ls_remote(&url) {
            Err(e) => unreachable(match e {
                remote::AccessError::NotPublic { .. } => {
                    format!("{url} can no longer be fetched anonymously (deleted or private)")
                }
                remote::AccessError::Unreachable { detail, .. } => {
                    format!("cannot reach {url}: {detail}")
                }
            }),
            Ok(_) => match Mirror::fetch(&url) {
                Err(e) => unreachable(format!("{e:#}")),
                Ok(mirror) if !mirror.reachable(&commit) => unreachable(format!(
                    "commit {} is no longer on any branch or tag of {url}",
                    short(&commit)
                )),
                Ok(mirror) => {
                    let ch = installed(&s.content, &id)?;
                    let Some(r) =
                        evaluate(&s, ch, &language, &mirror, &commit, done.path.as_deref())?
                    else {
                        return Ok(ExitCode::from(INTERRUPTED));
                    };
                    let failing: Vec<String> = r
                        .report
                        .failures()
                        .map(|(m, c)| format!("{} {}", m.milestone, c.id))
                        .collect();
                    if r.verdict == Verdict::Pass {
                        (
                            VerificationOutcome::Pass,
                            r.outcomes,
                            "every core milestone still passes".into(),
                        )
                    } else {
                        (
                            VerificationOutcome::Regressed,
                            r.outcomes,
                            format!("failing now: {}", failing.join(", ")),
                        )
                    }
                }
            },
        };
        failed |= outcome != VerificationOutcome::Pass;
        s.append(vec![EventKind::VerificationRecorded {
            challenge: id.clone(),
            url: url.clone(),
            commit: commit.clone(),
            content_version: version.clone(),
            outcome,
            milestones,
        }])?;
        let label = match outcome {
            VerificationOutcome::Pass => "pass",
            VerificationOutcome::Regressed => "regressed",
            VerificationOutcome::Unreachable => "unverifiable",
        };
        println!(
            "{id} at {}: {label} — {note}. The completion stays recorded.",
            short(&commit)
        );
    }
    Ok(if failed {
        ExitCode::from(crate::exit::FAILED)
    } else {
        ExitCode::SUCCESS
    })
}
