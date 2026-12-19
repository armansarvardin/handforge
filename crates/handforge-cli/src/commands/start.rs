//! `handforge start [id] [--lang] [--refresh-docs]`: scaffold an unlocked
//! challenge as its own git repository.
//!
//! handforge never modifies or deletes a file the learner created or edited.
//! It writes only new files, the documents it manages under `docs/`, and the
//! marker file.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow};
use handforge_content::load::LoadedChallenge;
use handforge_core::config::GuardLevel;
use handforge_core::events::EventKind;
use handforge_core::ports::Vcs;
use handforge_core::progress::Progress;
use handforge_core::release;

use crate::cli::{Global, StartArgs};
use crate::exit::{refused, usage};
use crate::git::Git;
use crate::guard;
use crate::marker::{MARKER_FILE, Marker};
use crate::session::Session;

const CHALLENGE_GITIGNORE: &str = "target/\nnode_modules/\ndist/\n";

fn notes_md(title: &str) -> String {
    format!(
        "# Notes: {title}\n\n\
Your own notes, written by hand. handforge never changes this file.\n\n\
## Design decisions\n\n\
## What surprised me\n\n\
## What I would do differently\n"
    )
}

pub fn run(g: &Global, a: StartArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let progress = s.progress();
    let id = pick(&s, &progress, &a)?;
    let ch = s.content.get(&id).ok_or_else(|| {
        usage(format!(
            "`{id}` is not in the `{}` track",
            s.ws.config.track
        ))
    })?;
    let title = ch.manifest.title.clone();
    let arc = ch.manifest.arc.clone();
    let languages: Vec<String> = ch.manifest.languages.keys().cloned().collect();

    let Some(cp) = progress.get(&id) else {
        return Err(locked(&s, &id));
    };
    if cp.skipped {
        return Err(refused(format!(
            "`{id}` is skipped; run `handforge unskip {id}` first"
        )));
    }

    if a.refresh_docs {
        let Some(started) = &cp.started else {
            return Err(refused(format!(
                "`{id}` is not started yet; run `handforge start {id}`"
            )));
        };
        let dir = s.ws.root.join(&started.dir);
        let docs = docs_dir(&dir, arc.as_ref().map(|a| a.part));
        let ch = s.content.get(&id).expect("checked above");
        let written = write_docs(ch, &docs)?;
        println!(
            "refreshed {} document file(s) in {}; nothing else was changed. Commit them when you are ready.",
            written.len(),
            s.ws.rel(&docs)
        );
        return Ok(ExitCode::SUCCESS);
    }

    if let Some(started) = &cp.started
        && s.ws.root.join(&started.dir).exists()
    {
        return Err(refused(format!(
            "`{id}` is already started in {}. To refresh its documents after a content update, run `handforge start {id} --refresh-docs`",
            started.dir
        )));
    }

    // Arc continuation: reuse the directory of the latest started earlier part.
    let earlier = arc.as_ref().and_then(|arc| {
        progress
            .challenges
            .iter()
            .rev()
            .filter(|c| c.id != id)
            .filter(|c| {
                s.content
                    .get(&c.id)
                    .and_then(|o| o.manifest.arc.as_ref())
                    .is_some_and(|o| o.id == arc.id && o.part < arc.part)
            })
            .find_map(|c| c.started.clone())
            .filter(|st| s.ws.root.join(&st.dir).is_dir())
    });

    let language = match (&a.lang, &earlier) {
        (_, Some(e)) => e.language.clone(),
        (Some(l), None) => {
            if !languages.contains(l) {
                return Err(refused(format!(
                    "`{id}` does not support `{l}`; supported languages: {}",
                    languages.join(", ")
                )));
            }
            l.clone()
        }
        (None, None) => {
            let want = &s.ws.config.language;
            if languages.contains(want) {
                want.clone()
            } else if let Some(first) = languages.first() {
                eprintln!("note: `{id}` does not support `{want}`; using `{first}`");
                first.clone()
            } else {
                return Err(refused(format!("`{id}` supports no language yet")));
            }
        }
    };

    Git::preflight(&s.ws.root).map_err(|e| usage(e.0))?;
    let level = s.ws.config.guard;
    let track = s.ws.config.track.clone();
    let ch = s.content.get(&id).expect("checked above");

    let (dir, message) = if let Some(prev) = &earlier {
        let dir = s.ws.root.join(&prev.dir);
        let part = arc.as_ref().map_or(1, |a| a.part);
        let docs = docs_dir(&dir, Some(part));
        write_docs(ch, &docs)?;
        let mut marker = Marker::read(&dir).unwrap_or_else(|| Marker {
            schema: 1,
            challenge: id.clone(),
            track: track.clone(),
            language: language.clone(),
            arc: arc.as_ref().map(|a| a.id.clone()),
            parts: vec![],
        });
        marker.challenge = id.clone();
        if !marker.parts.contains(&id) {
            marker.parts.push(id.clone());
        }
        fs::write(dir.join(MARKER_FILE), marker.to_toml())?;
        let mut paths: Vec<PathBuf> = vec![
            docs.strip_prefix(&dir).unwrap_or(&docs).to_path_buf(),
            PathBuf::from(MARKER_FILE),
        ];
        for (rel, text) in guard::challenge_files(level, &id, &title) {
            if write_if_missing(&dir.join(&rel), &text)? {
                paths.push(PathBuf::from(rel));
            }
        }
        let refs: Vec<&Path> = paths.iter().map(PathBuf::as_path).collect();
        Git.commit_paths(&dir, &refs, &format!("handforge: start {id} (part {part})"))
            .map_err(|e| anyhow!(e.0))?;
        let msg = format!(
            "added part {part} documents to {}",
            s.ws.rel(&dir.join("docs"))
        );
        (dir, msg)
    } else {
        let slug = arc.as_ref().map_or_else(|| id.clone(), |a| a.id.clone());
        let dir = s.ws.challenges_dir().join(format!("{:02}-{slug}", cp.seq));
        if dir.exists() {
            return Err(refused(format!(
                "{} already exists and was not created by `handforge start {id}`; move it away first",
                s.ws.rel(&dir)
            )));
        }
        if let Some(a) = &arc
            && a.part > 1
        {
            eprintln!(
                "warning: no earlier part of the `{}` arc was started; scaffolding a new project from the base starter",
                a.id
            );
        }
        scaffold(ch, &dir, &language, &track, &title, level)?;
        let git = Git;
        git.init_repo(&dir).map_err(|e| anyhow!(e.0))?;
        git.commit_all(&dir, &format!("handforge: start {id}"))
            .map_err(|e| anyhow!(e.0))?;
        let msg = format!("created {} as its own git repository", s.ws.rel(&dir));
        (dir, msg)
    };

    let rel = s.ws.rel(&dir);
    s.append(vec![EventKind::ChallengeStarted {
        challenge: id.clone(),
        dir: rel.clone(),
        language: language.clone(),
    }])?;
    println!("started {title} (`{id}`) in {language}: {message}");
    println!("read the brief and guide with `handforge open`, then write the code by hand");
    if cp.repo.is_none() {
        println!(
            "no public repository is linked yet: `handforge submit` needs one. Link an existing repository with `handforge repo link <url>`, or create one with `handforge repo create`"
        );
    }
    Ok(ExitCode::SUCCESS)
}

/// The challenge to start: the argument, the current directory's challenge
/// (for `--refresh-docs`), or the oldest unlocked one not started yet.
fn pick(s: &Session, p: &Progress, a: &StartArgs) -> Result<String> {
    if let Some(id) = &a.id {
        return Ok(id.clone());
    }
    if a.refresh_docs {
        return s
            .current_challenge()
            .ok_or_else(|| usage("run this inside a challenge directory, or name the challenge: `handforge start <id> --refresh-docs`"));
    }
    if let Some(c) = p
        .challenges
        .iter()
        .find(|c| c.is_active() && c.started.is_none())
    {
        return Ok(c.id.clone());
    }
    if p.active().is_empty() {
        Err(refused(format!(
            "no challenge is unlocked and waiting to be started; {}",
            super::schedule::describe_next(s)?
        )))
    } else {
        let started: Vec<String> = p
            .active()
            .iter()
            .filter_map(|c| {
                c.started
                    .as_ref()
                    .map(|st| format!("`{}` in {}", c.id, st.dir))
            })
            .collect();
        Err(refused(format!(
            "every unlocked challenge is already started: {}",
            started.join(", ")
        )))
    }
}

fn locked(s: &Session, id: &str) -> anyhow::Error {
    let (Ok(cfg), entries, st) = (s.release_config(), s.entries(), s.state()) else {
        return refused(format!("`{id}` is locked"));
    };
    if let Some(p) = release::projections(&cfg, &entries, &st, s.now)
        .into_iter()
        .find(|p| p.challenge == id)
    {
        return refused(format!(
            "`{id}` is locked; it is projected to unlock on {}. `handforge next --early` pulls the next challenge forward",
            s.format_local(p.at)
        ));
    }
    if st.bonus(&entries).iter().any(|e| e.id == id) {
        return refused(format!(
            "`{id}` is locked; unlock it as a bonus with `handforge next --bonus {id}`"
        ));
    }
    refused(format!("`{id}` is locked"))
}

/// True if the installed content has newer managed documents than the copy in
/// a started challenge's `docs/`.
pub fn docs_outdated(ch: &LoadedChallenge, challenge_dir: &Path) -> bool {
    let docs = docs_dir(challenge_dir, ch.manifest.arc.as_ref().map(|a| a.part));
    ["brief.md", "guide.md"].iter().any(|name| {
        let src = ch.dir.join(name);
        src.is_file() && fs::read(&src).ok() != fs::read(docs.join(name)).ok()
    })
}

/// `docs/` for a standalone challenge, `docs/part-<n>/` for an arc part.
fn docs_dir(dir: &Path, part: Option<u32>) -> PathBuf {
    match part {
        Some(n) => dir.join("docs").join(format!("part-{n}")),
        None => dir.join("docs"),
    }
}

/// Writes the documents handforge manages (brief, guide, PDFs, rendered
/// diagrams) into `docs`, replacing only those files.
pub fn write_docs(ch: &LoadedChallenge, docs: &Path) -> Result<Vec<PathBuf>> {
    let mut written = Vec::new();
    fs::create_dir_all(docs)?;
    let mut copy = |from: PathBuf, to: PathBuf| -> Result<()> {
        if let Some(p) = to.parent() {
            fs::create_dir_all(p)?;
        }
        fs::copy(&from, &to).with_context(|| format!("cannot copy {}", from.display()))?;
        written.push(to);
        Ok(())
    };
    for name in ["brief.md", "guide.md"] {
        let from = ch.dir.join(name);
        if from.is_file() {
            copy(from, docs.join(name))?;
        }
    }
    for entry in sorted_entries(&ch.dir) {
        if entry.extension().is_some_and(|e| e == "pdf") {
            copy(entry.clone(), docs.join(entry.file_name().expect("file")))?;
        }
    }
    for entry in sorted_entries(&ch.dir.join("diagrams")) {
        if entry.extension().is_some_and(|e| e == "svg" || e == "png") {
            copy(
                entry.clone(),
                docs.join("diagrams").join(entry.file_name().expect("file")),
            )?;
        }
    }
    Ok(written)
}

fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.is_file())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Writes `text` to `path` only if nothing is there. Returns whether it wrote.
fn write_if_missing(path: &Path, text: &str) -> Result<bool> {
    if path.exists() {
        return Ok(false);
    }
    if let Some(p) = path.parent() {
        fs::create_dir_all(p)?;
    }
    fs::write(path, text)?;
    Ok(true)
}

/// Copies a starter tree, substituting `{{challenge}}` and `{{title}}` in text
/// files. Never overwrites an existing file.
fn copy_starter(from: &Path, to: &Path, id: &str, title: &str) -> Result<()> {
    for entry in fs::read_dir(from).with_context(|| format!("cannot read {}", from.display()))? {
        let entry = entry?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            fs::create_dir_all(&dst)?;
            copy_starter(&src, &dst, id, title)?;
        } else if !dst.exists() {
            let bytes = fs::read(&src)?;
            match String::from_utf8(bytes) {
                Ok(text) => fs::write(
                    &dst,
                    text.replace("{{challenge}}", id)
                        .replace("{{title}}", title),
                )?,
                Err(e) => fs::write(&dst, e.into_bytes())?,
            }
        }
    }
    Ok(())
}

fn scaffold(
    ch: &LoadedChallenge,
    dir: &Path,
    language: &str,
    track: &str,
    title: &str,
    level: GuardLevel,
) -> Result<()> {
    let id = &ch.manifest.id;
    let arc = ch.manifest.arc.as_ref();
    fs::create_dir_all(dir)?;
    let starter = ch.dir.join("starters").join(language);
    if starter.is_dir() {
        copy_starter(&starter, dir, id, title)?;
    } else {
        eprintln!("warning: `{id}` has no `{language}` starter; the repository starts empty");
    }
    write_docs(ch, &docs_dir(dir, arc.map(|a| a.part)))?;
    write_if_missing(&dir.join("NOTES.md"), &notes_md(title))?;
    write_if_missing(&dir.join(".gitignore"), CHALLENGE_GITIGNORE)?;
    let marker = Marker {
        schema: 1,
        challenge: id.clone(),
        track: track.to_string(),
        language: language.to_string(),
        arc: arc.map(|a| a.id.clone()),
        parts: arc.map(|_| vec![id.clone()]).unwrap_or_default(),
    };
    fs::write(dir.join(MARKER_FILE), marker.to_toml())?;
    for (rel, text) in guard::challenge_files(level, id, title) {
        write_if_missing(&dir.join(rel), &text)?;
    }
    Ok(())
}
