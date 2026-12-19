//! `handforge init [path]`: create a workspace, or repair an existing one.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::{Context, Result, anyhow};
use handforge_core::config::{
    Config, ContentSourceKind, GuardLevel, LANGUAGES, Learner, Viewer, parse_hhmm,
};
use handforge_core::events::{EVENT_SCHEMA, Event};
use handforge_core::ports::{ProgressStore, Vcs};
use handforge_core::release::{self, NextRelease, ReleaseConfig, ReleaseState};
use handforge_core::time::{Schedule, Weekday};
use jiff::civil::Time;

use crate::cli::{Global, InitArgs};
use crate::content::{self, Content};
use crate::exit::{refused, usage};
use crate::git::Git;
use crate::ids::{IdGen, learner_id};
use crate::store::{FileStore, PROGRESS_REL};
use crate::workspace::{self, CONFIG_FILE, is_workspace, machine_defaults};
use crate::{clock, guard, prompt};

const GITIGNORE: &str = "# Every challenge is its own git repository with its own public remote.\nchallenges/\n.handforge/cache/\n";
const GITATTRIBUTES: &str = "# Logs from two machines merge by concatenation; replay sorts by (ts, id).\n.handforge/progress.jsonl merge=union\n";

fn readme() -> String {
    "# My handforge workspace\n\n\
One hand-written systems challenge every week, built by hand without AI writing the code.\n\n\
- `handforge.toml`: settings (schedule, viewer, language, guard level, repositories)\n\
- `.handforge/progress.jsonl`: the append-only progress log; never edit it by hand\n\
- `challenges/`: one git repository per challenge, each with its own public remote (not tracked here)\n\
- `journal/`: retrospectives written after each challenge\n\n\
## The weekly loop\n\n\
```console\n\
$ handforge              # what is active and when the next challenge unlocks\n\
$ handforge start        # scaffold the newest challenge in challenges/\n\
$ handforge open         # read the brief and guide\n\
$ handforge check        # run the checks against your code\n\
$ handforge submit       # evaluate your pushed public repository\n\
$ handforge complete     # record the completion\n\
```\n\n\
See <https://github.com/armansarvardin/handforge> for the full documentation.\n"
        .to_string()
}

pub fn run(g: &Global, a: InitArgs) -> Result<ExitCode> {
    let path = match a.path.clone().or_else(|| g.workspace.clone()) {
        Some(p) => std::path::absolute(&p).unwrap_or(p),
        None => workspace::default_path()?,
    };
    if is_workspace(&path) {
        return repair(g, &a, &path);
    }
    if path.exists() {
        let non_empty = !path.is_dir()
            || fs::read_dir(&path)
                .map(|mut d| d.next().is_some())
                .unwrap_or(true);
        if non_empty {
            return Err(refused(format!(
                "{} is not empty and is not a handforge workspace (it has no {CONFIG_FILE}); nothing was written. Choose a new or empty directory, for example `handforge init ~/handforge`",
                path.display()
            )));
        }
    }
    fresh(g, &a, &path)
}

fn git_name() -> Option<String> {
    let out = Command::new("git")
        .args(["config", "user.name"])
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !name.is_empty()).then_some(name)
}

/// Picks a value: the flag if given, else a prompt when interactive, else the default.
fn choose<T>(
    flag: Option<&str>,
    key: &str,
    question: &str,
    default: &str,
    ask: bool,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Result<T> {
    if let Some(v) = flag {
        return parse(v).map_err(|e| usage(format!("--{key}: {e}")));
    }
    if ask {
        return prompt::ask_valid(question, default, parse);
    }
    parse(default).map_err(|e| anyhow!("default for {key}: {e}"))
}

fn parse_weekday(s: &str) -> Result<Weekday, String> {
    Weekday::parse(&s.to_ascii_lowercase()).ok_or_else(|| {
        format!(
            "invalid weekday `{s}`; allowed values: {}",
            Weekday::ALLOWED.join(", ")
        )
    })
}

fn parse_time(s: &str) -> Result<Time, String> {
    parse_hhmm(s).ok_or_else(|| format!("invalid time `{s}`; use HH:MM, for example 09:00"))
}

fn parse_tz(s: &str) -> Result<String, String> {
    jiff::tz::TimeZone::get(s)
        .map(|_| s.to_string())
        .map_err(|_| {
            format!(
                "unknown time zone `{s}`; use an IANA name such as Europe/Berlin or Asia/Almaty"
            )
        })
}

fn parse_viewer(s: &str) -> Result<Viewer, String> {
    Viewer::parse(s).ok_or_else(|| {
        format!(
            "invalid viewer `{s}`; allowed values: {}",
            Viewer::ALLOWED.join(", ")
        )
    })
}

fn parse_guard(s: &str) -> Result<GuardLevel, String> {
    GuardLevel::parse(s).ok_or_else(|| {
        format!(
            "invalid guard level `{s}`; allowed values: {}",
            GuardLevel::ALLOWED.join(", ")
        )
    })
}

fn parse_language(s: &str) -> Result<String, String> {
    if LANGUAGES.contains(&s) {
        Ok(s.to_string())
    } else {
        Err(format!(
            "invalid language `{s}`; allowed values: {}",
            LANGUAGES.join(", ")
        ))
    }
}

fn parse_max_active(s: &str) -> Result<u32, String> {
    match s.parse::<u32>() {
        Ok(n) if (1..=10).contains(&n) => Ok(n),
        _ => Err(format!("invalid limit `{s}`; use a number from 1 to 10")),
    }
}

fn parse_track(s: &str) -> Result<String, String> {
    if handforge_content::lint::is_kebab_id(s) {
        Ok(s.to_string())
    } else {
        Err(format!("invalid track id `{s}`"))
    }
}

/// Builds the configuration from flags, prompts and defaults.
fn build_config(a: &InitArgs) -> Result<Config> {
    let ask = !a.yes && prompt::interactive();
    if !a.yes && !ask {
        eprintln!("note: not running in a terminal; using defaults (pass --yes to silence this)");
    }
    let name_default = git_name()
        .or_else(|| std::env::var("USER").ok().filter(|u| !u.is_empty()))
        .unwrap_or_else(|| "learner".into());
    let name = match &a.name {
        Some(n) => n.clone(),
        None if ask => prompt::ask("Your name", &name_default)?,
        None => name_default,
    };
    let mut cfg = Config::defaults(
        Learner {
            id: learner_id(),
            name,
        },
        &machine_defaults(),
    );
    let d = cfg.clone();
    cfg.track = choose(
        a.track.as_deref(),
        "track",
        "Track",
        &d.track,
        ask,
        parse_track,
    )?;
    cfg.timezone = choose(
        a.timezone.as_deref(),
        "timezone",
        "Time zone",
        &d.timezone,
        ask,
        parse_tz,
    )?;
    cfg.release_day = choose(
        a.release_day.as_deref(),
        "release-day",
        "Release weekday (mon..sun)",
        d.release_day.as_str(),
        ask,
        parse_weekday,
    )?;
    cfg.release_time = choose(
        a.release_time.as_deref(),
        "release-time",
        "Release time (HH:MM)",
        &d.release_time_hhmm(),
        ask,
        parse_time,
    )?;
    let max = a.max_active.map(|n| n.to_string());
    cfg.max_active = choose(
        max.as_deref(),
        "max-active",
        "Active challenges at most",
        &d.max_active.to_string(),
        ask,
        parse_max_active,
    )?;
    cfg.viewer = choose(
        a.viewer.as_deref(),
        "viewer",
        "Document viewer (terminal, html, pdf)",
        d.viewer.as_str(),
        ask,
        parse_viewer,
    )?;
    cfg.language = choose(
        a.language.as_deref(),
        "language",
        "Default language (rust, typescript)",
        &d.language,
        ask,
        parse_language,
    )?;
    cfg.guard = choose(
        a.guard.as_deref(),
        "guard",
        "AI guard level (tutor, strict, off)",
        d.guard.as_str(),
        ask,
        parse_guard,
    )?;
    if let Some(p) = &a.content_path {
        let abs = std::path::absolute(p).unwrap_or_else(|_| p.clone());
        cfg.content.source = ContentSourceKind::Path;
        cfg.content.path = Some(abs.display().to_string());
    }
    // Round-trip through the parser so the file we write is known to load.
    Config::parse(&cfg.to_toml(), &machine_defaults())
        .map_err(|e| anyhow!("generated configuration is invalid: {e}"))
}

fn write_new(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))
}

/// Files every workspace has, other than the configuration and the log.
fn standard_files(cfg: &Config) -> Vec<(String, String)> {
    let mut files = vec![
        ("README.md".to_string(), readme()),
        (".gitignore".into(), GITIGNORE.into()),
        (".gitattributes".into(), GITATTRIBUTES.into()),
        ("journal/.gitkeep".into(), String::new()),
    ];
    files.extend(guard::workspace_files(cfg.guard));
    files
}

fn release_config(cfg: &Config) -> Result<ReleaseConfig> {
    Ok(ReleaseConfig {
        schedule: Schedule::in_zone(&cfg.timezone, cfg.release_day, cfg.release_time)
            .map_err(usage)?,
        max_active: cfg.max_active,
    })
}

fn init_events(cfg: &Config, content: &Content) -> Result<Vec<Event>> {
    let now = clock::now()?;
    let mut ids = IdGen::new();
    Ok(release::init_events(&content.entries(), now, &cfg.track)
        .into_iter()
        .map(|kind| Event {
            v: EVENT_SCHEMA,
            id: ids.next_id(),
            ts: now,
            learner: cfg.learner.id.clone(),
            kind,
        })
        .collect())
}

/// Installs the latest content release when the release channel is the
/// source and nothing is installed yet.
fn first_install(g: &Global, cfg: &Config) -> Result<()> {
    if g.content.is_some() || cfg.content.source != ContentSourceKind::Release {
        return Ok(());
    }
    if content::installed(content::CURRENT)?.is_some() {
        return Ok(());
    }
    eprintln!(
        "downloading the latest content from {} ...",
        cfg.content.repo
    );
    match super::update::install_latest(&cfg.content.repo) {
        Ok(
            super::update::Outcome::Installed { to, .. }
            | super::update::Outcome::UpToDate { version: to, .. },
        ) => {
            eprintln!("installed content {to}");
            Ok(())
        }
        Err(e) => Err(refused(format!(
            "cannot download the content: {e}. Nothing was created. Retry when you are online, or pass `--content <dir>` to use a local copy, such as the repository's curriculum/ directory"
        ))),
    }
}

fn fresh(g: &Global, a: &InitArgs, path: &Path) -> Result<ExitCode> {
    let cfg = build_config(a)?;
    // Everything that can fail is checked before anything is written.
    Git::preflight(&std::env::current_dir()?).map_err(|e| usage(e.0))?;
    first_install(g, &cfg)?;
    let content = content::load(&cfg, g.content.as_deref())?;
    let rcfg = release_config(&cfg)?;
    let events = init_events(&cfg, &content)?;

    fs::create_dir_all(path).with_context(|| format!("cannot create {}", path.display()))?;
    for dir in ["challenges", ".handforge/cache"] {
        fs::create_dir_all(path.join(dir))?;
    }
    write_new(&path.join(CONFIG_FILE), &cfg.to_toml())?;
    for (rel, text) in standard_files(&cfg) {
        write_new(&path.join(rel), &text)?;
    }
    FileStore::in_workspace(path)
        .append(&events)
        .map_err(|e| anyhow!(e.0))?;
    let git = Git;
    git.init_repo(path).map_err(|e| anyhow!(e.0))?;
    git.commit_all(path, "handforge: initialize workspace")
        .map_err(|e| anyhow!(e.0))?;

    println!("created workspace {}", path.display());
    println!(
        "track `{}`: {} challenges, content {}",
        cfg.track,
        content.track.order().len(),
        content.version
    );
    let st = ReleaseState::replay(&events);
    match st.unlocked.first() {
        Some(id) => println!(
            "unlocked: {} (`{id}`); run `handforge start` in the workspace to begin",
            content.title(id)
        ),
        None => println!("no challenge is ready in this content yet; run `handforge update` later"),
    }
    let entries = content.entries();
    let now = clock::now()?;
    if let NextRelease::At { at, challenge } = release::next_release(&rcfg, &entries, &st, now) {
        println!(
            "next release: {} ({}), then every {} at {}: `{challenge}`",
            rcfg.schedule.format_local(at),
            cfg.timezone,
            cfg.release_day.as_str(),
            cfg.release_time_hhmm()
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn repair(g: &Global, a: &InitArgs, path: &Path) -> Result<ExitCode> {
    let ws = workspace::load(path)?;
    let cfg = &ws.config;
    let overrides = [
        &a.name,
        &a.track,
        &a.timezone,
        &a.release_day,
        &a.release_time,
        &a.viewer,
        &a.language,
        &a.guard,
    ];
    if overrides.iter().any(|o| o.is_some()) || a.max_active.is_some() || a.content_path.is_some() {
        eprintln!(
            "note: {} already exists; init does not change its settings. Edit handforge.toml to change them.",
            CONFIG_FILE
        );
    }
    let mut restored: Vec<PathBuf> = Vec::new();
    for dir in ["challenges", ".handforge/cache"] {
        if !path.join(dir).is_dir() {
            fs::create_dir_all(path.join(dir))?;
        }
    }
    for (rel, text) in standard_files(cfg) {
        // An existing journal keeps its contents; only a missing directory gets a .gitkeep.
        if rel == "journal/.gitkeep" && path.join("journal").is_dir() {
            continue;
        }
        let p = path.join(&rel);
        if !p.exists() {
            write_new(&p, &text)?;
            restored.push(PathBuf::from(rel));
        }
    }
    let store = FileStore::in_workspace(path);
    if !store.path().exists() {
        let content = content::load(cfg, g.content.as_deref())?;
        store
            .append(&init_events(cfg, &content)?)
            .map_err(|e| anyhow!(e.0))?;
        eprintln!("warning: {PROGRESS_REL} was missing; started a new progress log from today");
        restored.push(PathBuf::from(PROGRESS_REL));
    } else {
        // Validate it, without changing it.
        store.load().map_err(|e| anyhow!(e.0))?;
    }

    let git = Git;
    if !Git::is_repo(path) {
        Git::preflight(path).map_err(|e| usage(e.0))?;
        git.init_repo(path).map_err(|e| anyhow!(e.0))?;
        git.commit_all(path, "handforge: initialize workspace")
            .map_err(|e| anyhow!(e.0))?;
    } else if !restored.is_empty() {
        let paths: Vec<&Path> = restored.iter().map(PathBuf::as_path).collect();
        git.commit_paths(path, &paths, "handforge: restore workspace files")
            .map_err(|e| anyhow!(e.0))?;
    }
    if restored.is_empty() {
        println!(
            "workspace {} is complete; nothing to repair",
            path.display()
        );
    } else {
        println!("repaired workspace {}; restored:", path.display());
        for r in &restored {
            println!("  {}", r.display());
        }
    }
    Ok(ExitCode::SUCCESS)
}
