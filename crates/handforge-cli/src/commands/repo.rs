//! `handforge repo link|status|create`: the public solution repository of
//! each started challenge. An arc shares one repository, and `--path` lets a
//! challenge live in a subdirectory of a larger repository.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use anyhow::{Context, Result};
use handforge_core::events::EventKind;
use handforge_core::ports::Vcs;
use handforge_core::progress::RepoLink;
use handforge_core::repo::{self, RepoUrl};
use serde_json::json;

use crate::cli::{
    Global, RepoCommand, RepoCreateArgs, RepoGuardArgs, RepoLinkArgs, RepoStatusArgs,
};
use crate::exit::{refused, usage};
use crate::git::Git;
use crate::marker::{MARKER_FILE, Marker};
use crate::prompt;
use crate::remote;
use crate::session::{Session, StartedChallenge};

pub fn run(g: &Global, cmd: RepoCommand) -> Result<ExitCode> {
    match cmd {
        RepoCommand::Link(a) => link_cmd(g, a),
        RepoCommand::Status(a) => status(g, a),
        RepoCommand::Create(a) => create_cmd(g, a),
        RepoCommand::Guard(a) => guard_cmd(g, a),
    }
}

/// `handforge repo guard`: restores the guard and notice files of a started
/// challenge's repository for the workspace's guard level and commits them.
fn guard_cmd(g: &Global, a: RepoGuardArgs) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let started = s.started_challenge(a.challenge.as_deref())?;
    let level = s.ws.config.guard;
    let changes = crate::guard::repo_guard(&started.dir, level)?;
    let rel = s.ws.rel(&started.dir);
    for p in &changes.written {
        println!("restored {p}");
    }
    for p in &changes.removed {
        println!("removed  {p} (not used by level {})", level.as_str());
    }
    for p in &changes.kept {
        println!(
            "kept     {p} (not used by level {}, but you edited it)",
            level.as_str()
        );
    }
    if changes.is_empty() {
        println!(
            "the guard files of {rel} are up to date (level {})",
            level.as_str()
        );
    } else {
        println!(
            "committed the guard files of {rel} (level {}); push to publish them: `git push`",
            level.as_str()
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// A repository URL that has passed the public-access check.
#[derive(Debug, Clone)]
pub struct Checked {
    /// What the learner typed (credentials removed), used for `origin`.
    pub input: String,
    pub url: RepoUrl,
    pub path: Option<String>,
}

/// Normalizes a URL and path and checks that the repository is public.
/// Records nothing.
pub fn check_public(input: &str, path: Option<&str>) -> Result<Checked> {
    let url = repo::normalize(input).map_err(|e| usage(e.0))?;
    let path = match path {
        Some(p) => repo::normalize_path(p).map_err(|e| usage(e.0))?,
        None => None,
    };
    if url.stripped_credentials {
        eprintln!("warning: removed the credentials from the URL; handforge never stores them");
    }
    if url.from_ssh {
        eprintln!(
            "note: handforge checks and evaluates the anonymous HTTPS URL {}",
            url.url
        );
    }
    remote::ls_remote(&url.url).map_err(|e| e.to_error())?;
    let input = if url.stripped_credentials {
        url.url.clone()
    } else {
        input.trim().to_string()
    };
    Ok(Checked { input, url, path })
}

/// Links every challenge that lives in `dir` (all parts of an arc) to a
/// checked repository: `repo_linked` events, the marker, and `origin`.
pub fn link(s: &mut Session, dir: &Path, checked: &Checked) -> Result<Vec<String>> {
    let rel = s.ws.rel(dir);
    let progress = s.progress();
    let new = RepoLink {
        url: checked.url.url.clone(),
        path: checked.path.clone(),
    };
    let ids: Vec<String> = progress
        .challenges
        .iter()
        .filter(|c| c.started.as_ref().is_some_and(|st| st.dir == rel))
        .map(|c| c.id.clone())
        .collect();
    let events: Vec<EventKind> = progress
        .challenges
        .iter()
        .filter(|c| ids.contains(&c.id) && c.repo.as_ref() != Some(&new))
        .map(|c| EventKind::RepoLinked {
            challenge: c.id.clone(),
            url: new.url.clone(),
            path: new.path.clone(),
        })
        .collect();
    s.append(events)?;

    if let Some(mut marker) = Marker::read(dir)
        && (marker.repo.as_ref() != Some(&new.url) || marker.path != new.path)
    {
        marker.repo = Some(new.url.clone());
        marker.path = new.path.clone();
        std::fs::write(dir.join(MARKER_FILE), marker.to_toml())?;
        if Git::is_repo(dir) {
            Git.commit_paths(
                dir,
                &[Path::new(MARKER_FILE)],
                &format!("handforge: link {}", new.url),
            )
            .map_err(|e| anyhow::anyhow!(e.0))?;
        }
    }

    if Git::is_repo(dir) {
        match Git::remote_url(dir, "origin") {
            None => {
                Git::add_remote(dir, "origin", &checked.input).map_err(|e| anyhow::anyhow!(e.0))?;
                eprintln!("added the remote origin: {}", checked.input);
            }
            Some(origin) => {
                let same = repo::same_repo(&origin, &new.url);
                if !same {
                    eprintln!(
                        "warning: origin is {origin}, but handforge evaluates {}; pushing to origin will not update the linked repository",
                        new.url
                    );
                }
            }
        }
    }
    Ok(ids)
}

fn link_cmd(g: &Global, a: RepoLinkArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let started = s.started_challenge(a.challenge.as_deref())?;
    let checked = check_public(&a.url, a.path.as_deref())?;
    let ids = link(&mut s, &started.dir, &checked)?;
    println!(
        "linked {} to {} (path {})",
        ids.iter()
            .map(|i| format!("`{i}`"))
            .collect::<Vec<_>>()
            .join(", "),
        checked.url.url,
        checked.path.as_deref().unwrap_or(".")
    );
    Ok(ExitCode::SUCCESS)
}

fn status(g: &Global, a: RepoStatusArgs) -> Result<ExitCode> {
    let s = Session::open(g)?;
    let progress = s.progress();
    let only = match a.challenge.clone().or_else(|| s.current_challenge()) {
        Some(id) => Some(s.started_challenge(Some(&id))?.id),
        None => None,
    };
    let mut rows = Vec::new();
    for c in progress
        .challenges
        .iter()
        .filter(|c| c.started.is_some())
        .filter(|c| only.as_ref().is_none_or(|o| *o == c.id))
    {
        let dir = s.ws.root.join(&c.started.as_ref().expect("started").dir);
        let origin = Git::remote_url(&dir, "origin");
        let public = match (&c.repo, a.check) {
            (Some(r), true) => Some(match remote::ls_remote(&r.url) {
                Ok(_) => "public",
                Err(remote::AccessError::NotPublic { .. }) => "not public",
                Err(remote::AccessError::Unreachable { .. }) => "unreachable",
            }),
            _ => None,
        };
        rows.push(json!({
            "challenge": c.id,
            "dir": c.started.as_ref().map(|st| st.dir.clone()),
            "url": c.repo.as_ref().map(|r| r.url.clone()),
            "path": c.repo.as_ref().map(|r| r.path.clone().unwrap_or_else(|| ".".into())),
            "origin": origin,
            "public": public,
            "last_evaluation": c.latest_evaluation().map(|e| json!({
                "commit": e.commit,
                "verdict": e.verdict.as_str(),
            })),
        }));
    }
    if a.json {
        println!("{}", serde_json::to_string_pretty(&rows)?);
        return Ok(ExitCode::SUCCESS);
    }
    if rows.is_empty() {
        println!("no challenge is started yet");
    }
    for r in &rows {
        println!(
            "{}  ({})",
            r["challenge"].as_str().unwrap_or(""),
            r["dir"].as_str().unwrap_or("")
        );
        match r["url"].as_str() {
            Some(url) => {
                println!("  repository  {url}");
                println!("  path        {}", r["path"].as_str().unwrap_or("."));
            }
            None => println!(
                "  repository  not linked: `handforge repo link <url>` or `handforge repo create`"
            ),
        }
        if let Some(o) = r["origin"].as_str() {
            println!("  origin      {o}");
        }
        if let Some(p) = r["public"].as_str() {
            println!("  access      {p}");
        }
        if let Some(e) = r["last_evaluation"].as_object() {
            let commit = e["commit"].as_str().unwrap_or("");
            println!(
                "  last submit {} {}",
                &commit[..commit.len().min(7)],
                e["verdict"].as_str().unwrap_or("")
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The arc repository link of an earlier part, if any.
fn arc_link(s: &Session, id: &str) -> Option<RepoLink> {
    let arc = s.content.get(id)?.manifest.arc.clone()?;
    let progress = s.progress();
    progress
        .challenges
        .iter()
        .filter(|c| {
            s.content
                .get(&c.id)
                .and_then(|o| o.manifest.arc.as_ref())
                .is_some_and(|o| o.id == arc.id && o.part < arc.part)
        })
        .find_map(|c| c.repo.clone())
}

/// After `start`: link `--repo`, create with `--create-repo`, inherit the
/// arc's repository, or remind the learner that `submit` needs one.
pub fn after_start(
    s: &mut Session,
    started: &StartedChallenge,
    repo: Option<&Checked>,
    create_repo: bool,
    yes: bool,
) -> Result<()> {
    let id = &started.id;
    if let Some(checked) = repo {
        link(s, &started.dir, checked)?;
        println!(
            "linked `{id}` to {} (path {})",
            checked.url.url,
            checked.path.as_deref().unwrap_or(".")
        );
        return Ok(());
    }
    if let Some(l) = arc_link(s, id) {
        if s.progress().get(id).and_then(|c| c.repo.clone()).as_ref() != Some(&l) {
            s.append(vec![EventKind::RepoLinked {
                challenge: id.clone(),
                url: l.url.clone(),
                path: l.path.clone(),
            }])?;
        }
        println!("linked `{id}` to the arc's repository {}", l.url);
        return Ok(());
    }
    if create_repo {
        return create(s, started, yes);
    }
    println!(
        "no public repository is linked yet: `handforge submit` needs one. Link an existing repository with `handforge repo link <url>`, or create one with `handforge repo create`"
    );
    Ok(())
}

fn create_cmd(g: &Global, a: RepoCreateArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let started = s.started_challenge(a.challenge.as_deref())?;
    create(&mut s, &started, a.yes)?;
    Ok(ExitCode::SUCCESS)
}

const BY_HAND: &str = "Create a public repository by hand (for example at https://github.com/new), add it as the remote `origin`, then run `handforge repo link <url>`";

/// The GitHub CLI program: `gh`, or `$HANDFORGE_GH` (tests use a fake).
fn gh_program() -> String {
    std::env::var("HANDFORGE_GH")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "gh".to_string())
}

fn gh(args: &[&str]) -> Option<std::process::Output> {
    Command::new(gh_program())
        .args(args)
        .stdin(Stdio::null())
        .output()
        .ok()
}

/// `gh repo create <owner>/<prefix><id> --public --source <dir> --remote origin`,
/// then links the new repository.
fn create(s: &mut Session, started: &StartedChallenge, yes: bool) -> Result<()> {
    let id = &started.id;
    if let Some(r) = s.progress().get(id).and_then(|c| c.repo.clone()) {
        return Err(refused(format!(
            "`{id}` is already linked to {}; `handforge repo link <url>` changes it",
            r.url
        )));
    }
    if let Some(origin) = Git::remote_url(&started.dir, "origin") {
        return Err(refused(format!(
            "this challenge repository already has the remote origin ({origin}); link it with `handforge repo link {origin}`"
        )));
    }
    match gh(&["auth", "status"]) {
        Some(o) if o.status.success() => {}
        Some(_) => {
            return Err(refused(format!(
                "cannot create the repository: the GitHub CLI `gh` is not logged in (run `gh auth login`). {BY_HAND}"
            )));
        }
        None => {
            return Err(refused(format!(
                "cannot create the repository: the GitHub CLI `gh` is not installed. {BY_HAND}"
            )));
        }
    }
    let owner = match s.ws.config.submission.owner.clone() {
        Some(o) => o,
        None => {
            let out = gh(&["api", "user", "--jq", ".login"])
                .filter(|o| o.status.success())
                .ok_or_else(|| {
                    refused(format!(
                        "cannot ask `gh` for your GitHub login; set `submission.owner` in handforge.toml. {BY_HAND}"
                    ))
                })?;
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        }
    };
    let arc = s
        .content
        .get(id)
        .and_then(|c| c.manifest.arc.as_ref().map(|a| a.id.clone()));
    let name = repo::repo_name(&s.ws.config.submission.prefix, id, arc.as_deref());
    let full = format!("{owner}/{name}");
    let rel = s.ws.rel(&started.dir);
    if !prompt::confirm(
        &format!("Create the public GitHub repository {full} and set it as origin of {rel}?"),
        yes,
    )? {
        println!("nothing was created");
        return Ok(());
    }
    let dir: PathBuf = started.dir.clone();
    let out = Command::new(gh_program())
        .args(["repo", "create", &full, "--public", "--source"])
        .arg(&dir)
        .args(["--remote", "origin"])
        .stdin(Stdio::null())
        .output()
        .context("cannot run gh")?;
    if !out.status.success() {
        return Err(refused(format!(
            "`gh repo create {full}` failed: {}. {BY_HAND}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let printed = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("https://") || l.starts_with("http://"))
        .map(str::to_owned);
    let url = printed.unwrap_or_else(|| format!("https://github.com/{full}"));
    println!("created the public repository {url}");
    let checked = check_public(&url, None)?;
    link(s, &started.dir, &checked)?;
    println!("linked `{id}` to {}", checked.url.url);
    println!("next: push your work with `git push -u origin HEAD`");
    Ok(())
}
