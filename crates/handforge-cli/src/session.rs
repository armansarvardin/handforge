//! The context every workspace command runs in: workspace, configuration,
//! content, the progress log and "now". Opening a session processes due
//! releases first (`release::advance`), so every command sees an up-to-date
//! schedule.

use std::path::PathBuf;

use anyhow::{Result, anyhow};
use handforge_core::events::{DecodedLog, EVENT_SCHEMA, Event, EventKind};
use handforge_core::ports::ProgressStore;
use handforge_core::progress::Progress;
use handforge_core::release::{self, ReleaseConfig, ReleaseState, TrackEntry};
use handforge_core::time::Schedule;
use jiff::Timestamp;

use crate::cli::Global;
use crate::content::{self, Content};
use crate::exit::{refused, usage};
use crate::ids::IdGen;
use crate::store::FileStore;
use crate::workspace::{self, Workspace};
use crate::{clock, marker};

/// A started challenge's id, working tree and language.
#[derive(Debug, Clone)]
pub struct StartedChallenge {
    pub id: String,
    pub dir: PathBuf,
    pub language: String,
}

pub struct Session {
    pub ws: Workspace,
    pub content: Content,
    pub store: FileStore,
    pub now: Timestamp,
    pub log: DecodedLog,
    pub cwd: PathBuf,
    ids: IdGen,
}

impl Session {
    /// Discovers and loads everything, then processes due releases.
    pub fn open(g: &Global) -> Result<Session> {
        let mut s = Session::open_without_advance(g)?;
        s.advance()?;
        Ok(s)
    }

    pub fn open_without_advance(g: &Global) -> Result<Session> {
        let cwd = std::env::current_dir()?;
        let root = workspace::discover(g.workspace.as_deref(), &cwd)?;
        let ws = workspace::load(&root)?;
        let content = content::load(&ws.config, g.content.as_deref())?;
        let store = FileStore::in_workspace(&root);
        let log = store.load().map_err(|e| anyhow!(e.0))?;
        if log.is_read_only() {
            let types: Vec<&str> = log.unknown.iter().map(|u| u.type_name.as_str()).collect();
            eprintln!(
                "warning: the progress log has events from a newer handforge ({}); upgrade handforge. Commands that record progress are disabled until then.",
                types.join(", ")
            );
        }
        Ok(Session {
            ws,
            content,
            store,
            now: clock::now()?,
            log,
            cwd,
            ids: IdGen::new(),
        })
    }

    pub fn schedule(&self) -> Result<Schedule> {
        let c = &self.ws.config;
        Schedule::in_zone(&c.timezone, c.release_day, c.release_time)
            .map_err(|e| usage(format!("invalid `timezone` in handforge.toml: {e}")))
    }

    pub fn release_config(&self) -> Result<ReleaseConfig> {
        Ok(ReleaseConfig {
            schedule: self.schedule()?,
            max_active: self.ws.config.max_active,
        })
    }

    pub fn entries(&self) -> Vec<TrackEntry> {
        self.content.entries()
    }

    pub fn state(&self) -> ReleaseState {
        ReleaseState::replay(&self.log.events)
    }

    pub fn progress(&self) -> Progress {
        Progress::from_events(&self.log.events)
    }

    /// Stamps and appends events, refusing when the log is read-only.
    pub fn append(&mut self, kinds: Vec<EventKind>) -> Result<()> {
        if kinds.is_empty() {
            return Ok(());
        }
        if self.log.is_read_only() {
            return Err(refused(
                "the progress log has events from a newer handforge; upgrade handforge before running commands that record progress",
            ));
        }
        let events: Vec<Event> = kinds
            .into_iter()
            .map(|kind| Event {
                v: EVENT_SCHEMA,
                id: self.ids.next_id(),
                ts: self.now,
                learner: self.ws.config.learner.id.clone(),
                kind,
            })
            .collect();
        self.store.append(&events).map_err(|e| anyhow!(e.0))?;
        self.log.events.extend(events);
        Ok(())
    }

    /// Processes due slots and fires a held release if the limit allows,
    /// reporting every unlock on stderr. Returns the appended payloads.
    pub fn advance(&mut self) -> Result<Vec<EventKind>> {
        if self.log.is_read_only() {
            return Ok(vec![]);
        }
        let cfg = self.release_config()?;
        let kinds = release::advance(&cfg, &self.entries(), &self.log.events, self.now);
        self.append(kinds.clone())?;
        for k in &kinds {
            if let EventKind::ChallengeUnlocked { challenge, at, .. } = k {
                eprintln!(
                    "unlocked: {} (`{challenge}`) at {}; run `handforge start {challenge}`",
                    self.content.title(challenge),
                    cfg.schedule.format_local(*at)
                );
            }
        }
        Ok(kinds)
    }

    /// The challenge the current directory belongs to, from the marker file
    /// or the started directories in progress.
    pub fn current_challenge(&self) -> Option<String> {
        let dir = marker::find_challenge_dir(&self.cwd)?;
        if let Some(m) = marker::Marker::read(&dir) {
            return Some(m.challenge);
        }
        self.progress()
            .by_dir(&self.ws.rel(&dir))
            .map(|c| c.id.clone())
    }

    /// The refusal for a challenge that is not unlocked: its projected unlock
    /// date, or how to unlock it as a bonus. Shows nothing of its content.
    pub fn locked(&self, id: &str) -> anyhow::Error {
        let s = self;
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

    /// The challenge a reading command works on: the one named, the current
    /// directory's, or the oldest active one. Unknown and locked challenges
    /// are refused without showing any of their content.
    pub fn unlocked_challenge(&self, explicit: Option<&str>) -> Result<String> {
        let p = self.progress();
        let id = match explicit {
            Some(id) => id.to_string(),
            None => match self.current_challenge() {
                Some(id) => id,
                None => match p.active().first() {
                    Some(c) => c.id.clone(),
                    None => {
                        return Err(refused(format!(
                            "no challenge is active; {}",
                            crate::commands::schedule::describe_next(self)?
                        )));
                    }
                },
            },
        };
        if p.get(&id).is_some() {
            return Ok(id);
        }
        if self.content.get(&id).is_none() {
            return Err(usage(format!(
                "unknown challenge `{id}`; `handforge roadmap` lists the track"
            )));
        }
        Err(self.locked(&id))
    }

    /// A started challenge, for commands that need its working tree (`check`,
    /// `bench`, `submit`): the one named, the current directory's, or the
    /// only started active challenge.
    pub fn started_challenge(&self, explicit: Option<&str>) -> Result<StartedChallenge> {
        let p = self.progress();
        let id = match explicit
            .map(str::to_owned)
            .or_else(|| self.current_challenge())
        {
            Some(id) => id,
            None => {
                let started: Vec<&str> = p
                    .active()
                    .into_iter()
                    .filter(|c| c.started.is_some())
                    .map(|c| c.id.as_str())
                    .collect();
                match started.as_slice() {
                    [only] => (*only).to_string(),
                    [] => {
                        return Err(refused(
                            "no challenge is started yet; run `handforge start` first",
                        ));
                    }
                    many => {
                        return Err(usage(format!(
                            "run this inside a challenge directory, or pass --challenge <id> (started: {})",
                            many.join(", ")
                        )));
                    }
                }
            }
        };
        let Some(cp) = p.get(&id) else {
            if self.content.get(&id).is_none() {
                return Err(usage(format!(
                    "unknown challenge `{id}`; `handforge roadmap` lists the track"
                )));
            }
            return Err(self.locked(&id));
        };
        let Some(started) = &cp.started else {
            return Err(refused(format!(
                "`{id}` is not started yet; run `handforge start {id}`"
            )));
        };
        let dir = self.ws.root.join(&started.dir);
        if !dir.is_dir() {
            return Err(refused(format!(
                "the directory of `{id}` ({}) is missing",
                started.dir
            )));
        }
        Ok(StartedChallenge {
            id,
            dir,
            language: started.language.clone(),
        })
    }

    pub fn format_local(&self, t: Timestamp) -> String {
        self.schedule()
            .map_or_else(|_| t.to_string(), |s| s.format_local(t))
    }
}
