//! The release engine (design D3): a pure fold over weekly slots.
//!
//! [`advance`] is run before every command. It processes every slot that has
//! passed since the last processed slot, records one outcome per slot, and
//! fires a held release when the active limit allows. Because every outcome is
//! recorded as an event, the result never depends on when or how often
//! commands ran.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;

use crate::events::{Event, EventKind, HeldReason, SlotOutcome, UnlockReason, replay_order};
use crate::time::Schedule;

/// Schedule settings from `handforge.toml`.
#[derive(Debug, Clone)]
pub struct ReleaseConfig {
    pub schedule: Schedule,
    pub max_active: u32,
}

/// One challenge in track order, as seen by the release engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackEntry {
    pub id: String,
    /// `ready` in the installed content.
    pub ready: bool,
    /// Arc id and part number, if the challenge is part of an arc.
    pub arc: Option<(String, u32)>,
}

impl TrackEntry {
    pub fn new(id: &str, ready: bool) -> TrackEntry {
        TrackEntry {
            id: id.to_string(),
            ready,
            arc: None,
        }
    }
}

/// A pause window. `until = None` means "until resumed".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pause {
    pub from: Timestamp,
    pub until: Option<Timestamp>,
}

/// Release-relevant state rebuilt from the event log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseState {
    pub init_at: Option<Timestamp>,
    pub last_slot: Option<Timestamp>,
    pub held: Option<HeldReason>,
    pub early_credit: bool,
    pub pauses: Vec<Pause>,
    /// Unlocked challenge ids in unlock order.
    pub unlocked: Vec<String>,
    pub unlocked_at: BTreeMap<String, Timestamp>,
    pub unlock_reason: BTreeMap<String, UnlockReason>,
    pub completed: BTreeSet<String>,
    pub skipped: BTreeSet<String>,
}

impl ReleaseState {
    /// Rebuilds the state from events (any order; they are sorted first).
    pub fn replay(events: &[Event]) -> ReleaseState {
        let mut st = ReleaseState::default();
        for e in replay_order(events) {
            st.apply(&e.kind);
        }
        st
    }

    /// Applies one event payload.
    pub fn apply(&mut self, kind: &EventKind) {
        match kind {
            EventKind::WorkspaceInitialized { at, .. } => {
                self.init_at.get_or_insert(*at);
            }
            EventKind::ChallengeUnlocked {
                challenge,
                at,
                reason,
            } => {
                if !self.unlocked.contains(challenge) {
                    self.unlocked.push(challenge.clone());
                    self.unlocked_at.insert(challenge.clone(), *at);
                    self.unlock_reason.insert(challenge.clone(), *reason);
                }
                if *reason == UnlockReason::Held {
                    self.held = None;
                }
            }
            EventKind::ReleaseProcessed {
                slot,
                outcome,
                held,
                ..
            } => {
                if self.last_slot.is_none_or(|l| *slot > l) {
                    self.last_slot = Some(*slot);
                }
                match outcome {
                    SlotOutcome::Held => self.held = Some(held.unwrap_or(HeldReason::AtLimit)),
                    SlotOutcome::ConsumedByEarly => self.early_credit = false,
                    _ => {}
                }
            }
            EventKind::EarlyUnlockRequested { .. } => self.early_credit = true,
            EventKind::ChallengeCompleted { challenge, .. } => {
                self.completed.insert(challenge.clone());
                self.skipped.remove(challenge);
            }
            EventKind::ChallengeSkipped { challenge } => {
                self.skipped.insert(challenge.clone());
            }
            EventKind::ChallengeUnskipped { challenge } => {
                self.skipped.remove(challenge);
            }
            EventKind::Paused { from, until } => self.pauses.push(Pause {
                from: *from,
                until: *until,
            }),
            EventKind::Resumed { at } => {
                if let Some(p) = self
                    .pauses
                    .iter_mut()
                    .rev()
                    .find(|p| p.until.is_none_or(|u| u > *at))
                {
                    p.until = Some(*at);
                }
            }
            _ => {}
        }
    }

    /// Unlocked challenges that are neither completed nor skipped, in unlock order.
    pub fn active(&self) -> Vec<&str> {
        self.unlocked
            .iter()
            .filter(|c| !self.completed.contains(*c) && !self.skipped.contains(*c))
            .map(String::as_str)
            .collect()
    }

    pub fn is_active(&self, id: &str) -> bool {
        self.active().contains(&id)
    }

    pub fn is_unlocked(&self, id: &str) -> bool {
        self.unlocked.iter().any(|c| c == id)
    }

    pub fn active_count(&self) -> u32 {
        self.active().len() as u32
    }

    /// The pause covering instant `t`, if any.
    pub fn pause_at(&self, t: Timestamp) -> Option<Pause> {
        self.pauses
            .iter()
            .copied()
            .find(|p| p.from <= t && p.until.is_none_or(|u| t < u))
    }

    pub fn is_paused_at(&self, t: Timestamp) -> bool {
        self.pause_at(t).is_some()
    }

    /// The learner's position: the furthest unlocked challenge in track order.
    pub fn position(&self, track: &[TrackEntry]) -> Option<usize> {
        track.iter().rposition(|e| self.is_unlocked(&e.id))
    }

    /// The next challenge in track order that is not yet unlocked.
    pub fn next<'t>(&self, track: &'t [TrackEntry]) -> Option<&'t TrackEntry> {
        let start = self.position(track).map_or(0, |p| p + 1);
        track[start..].iter().find(|e| !self.is_unlocked(&e.id))
    }

    /// Challenges before the learner's position that were never unlocked
    /// (for example, inserted by a content update). They unlock only on request.
    pub fn bonus<'t>(&self, track: &'t [TrackEntry]) -> Vec<&'t TrackEntry> {
        match self.position(track) {
            None => vec![],
            Some(p) => track[..p]
                .iter()
                .filter(|e| !self.is_unlocked(&e.id))
                .collect(),
        }
    }

    /// True when nothing remains to release and nothing is active.
    pub fn track_complete(&self, track: &[TrackEntry]) -> bool {
        self.init_at.is_some() && self.next(track).is_none() && self.active().is_empty()
    }
}

/// Events recorded by `handforge init`: the workspace start and the first ready challenge.
pub fn init_events(track: &[TrackEntry], at: Timestamp, track_id: &str) -> Vec<EventKind> {
    let mut out = vec![EventKind::WorkspaceInitialized {
        at,
        track: track_id.to_string(),
    }];
    if let Some(first) = track.iter().find(|e| e.ready) {
        out.push(EventKind::ChallengeUnlocked {
            challenge: first.id.clone(),
            at,
            reason: UnlockReason::Init,
        });
    }
    out
}

/// Processes every slot that has passed and fires a held release if allowed.
/// Returns the new event payloads to append, in order.
pub fn advance(
    cfg: &ReleaseConfig,
    track: &[TrackEntry],
    events: &[Event],
    now: Timestamp,
) -> Vec<EventKind> {
    let mut st = ReleaseState::replay(events);
    advance_state(cfg, track, &mut st, now)
}

/// Like [`advance`], on an already replayed state (which is updated in place).
pub fn advance_state(
    cfg: &ReleaseConfig,
    track: &[TrackEntry],
    st: &mut ReleaseState,
    now: Timestamp,
) -> Vec<EventKind> {
    let Some(init) = st.init_at else {
        return vec![];
    };
    let mut out = Vec::new();
    for slot in cfg.schedule.slots(init, st.last_slot, now) {
        let processed = |outcome, challenge: Option<String>, held| EventKind::ReleaseProcessed {
            slot,
            outcome,
            challenge,
            held,
        };
        let emitted: Vec<EventKind> = if st.is_paused_at(slot) {
            vec![processed(SlotOutcome::Paused, None, None)]
        } else if st.early_credit {
            vec![processed(SlotOutcome::ConsumedByEarly, None, None)]
        } else if st.held.is_some() {
            vec![processed(SlotOutcome::Forfeited, None, None)]
        } else {
            match st.next(track) {
                None => vec![processed(SlotOutcome::TrackComplete, None, None)],
                Some(n) if !n.ready => vec![processed(
                    SlotOutcome::Held,
                    None,
                    Some(HeldReason::ContentNotReady),
                )],
                Some(n) if st.active_count() < cfg.max_active => vec![
                    EventKind::ChallengeUnlocked {
                        challenge: n.id.clone(),
                        at: slot,
                        reason: UnlockReason::Slot,
                    },
                    processed(SlotOutcome::Unlocked, Some(n.id.clone()), None),
                ],
                Some(_) => vec![processed(
                    SlotOutcome::Held,
                    None,
                    Some(HeldReason::AtLimit),
                )],
            }
        };
        for k in emitted {
            st.apply(&k);
            out.push(k);
        }
    }
    if st.held.is_some()
        && !st.is_paused_at(now)
        && st.active_count() < cfg.max_active
        && let Some(n) = st.next(track).filter(|n| n.ready)
    {
        let k = EventKind::ChallengeUnlocked {
            challenge: n.id.clone(),
            at: now,
            reason: UnlockReason::Held,
        };
        st.apply(&k);
        out.push(k);
    }
    out
}

/// Why a schedule action was refused. Messages say what to do next.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReleaseError {
    #[error("the workspace has no release history yet; run `handforge init`")]
    NotInitialized,
    #[error(
        "{active} challenges are already active (max_active = {max}); complete or skip an active challenge first (`handforge complete` or `handforge skip`)"
    )]
    AtLimit { active: u32, max: u32 },
    #[error(
        "you already pulled next week's challenge early; the next one arrives at the slot after next"
    )]
    AlreadyEarly,
    #[error("there is no further challenge in the track to unlock")]
    NothingToUnlock,
    #[error("`{0}` is not ready in the installed content yet; run `handforge update`")]
    NotReady(String),
    #[error("`{0}` is not in the track")]
    UnknownChallenge(String),
    #[error(
        "`{0}` is not a bonus challenge; bonus challenges are ones added before your position in the track"
    )]
    NotBonus(String),
    #[error("`{0}` is not active")]
    NotActive(String),
    #[error("`{0}` is not skipped")]
    NotSkipped(String),
    #[error("releases are paused; run `handforge resume` first")]
    Paused,
    #[error("releases are not paused")]
    NotPaused,
}

/// `handforge next --early`: unlock the next ready challenge now and use up the next slot.
pub fn request_early(
    cfg: &ReleaseConfig,
    track: &[TrackEntry],
    st: &ReleaseState,
    now: Timestamp,
) -> Result<Vec<EventKind>, ReleaseError> {
    if st.init_at.is_none() {
        return Err(ReleaseError::NotInitialized);
    }
    if st.is_paused_at(now) {
        return Err(ReleaseError::Paused);
    }
    if st.active_count() >= cfg.max_active {
        return Err(ReleaseError::AtLimit {
            active: st.active_count(),
            max: cfg.max_active,
        });
    }
    if st.early_credit {
        return Err(ReleaseError::AlreadyEarly);
    }
    let next = st.next(track).ok_or(ReleaseError::NothingToUnlock)?;
    if !next.ready {
        return Err(ReleaseError::NotReady(next.id.clone()));
    }
    Ok(vec![
        EventKind::EarlyUnlockRequested {
            challenge: next.id.clone(),
        },
        EventKind::ChallengeUnlocked {
            challenge: next.id.clone(),
            at: now,
            reason: UnlockReason::Early,
        },
    ])
}

/// `handforge next --bonus <id>`: unlock a bonus challenge. Counts toward the limit, uses no slot.
pub fn request_bonus(
    cfg: &ReleaseConfig,
    track: &[TrackEntry],
    st: &ReleaseState,
    id: &str,
    now: Timestamp,
) -> Result<Vec<EventKind>, ReleaseError> {
    let entry = track
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| ReleaseError::UnknownChallenge(id.to_string()))?;
    if !st.bonus(track).iter().any(|b| b.id == id) {
        return Err(ReleaseError::NotBonus(id.to_string()));
    }
    if !entry.ready {
        return Err(ReleaseError::NotReady(id.to_string()));
    }
    if st.active_count() >= cfg.max_active {
        return Err(ReleaseError::AtLimit {
            active: st.active_count(),
            max: cfg.max_active,
        });
    }
    Ok(vec![EventKind::ChallengeUnlocked {
        challenge: id.to_string(),
        at: now,
        reason: UnlockReason::Bonus,
    }])
}

/// `handforge skip <id>`.
pub fn skip(st: &ReleaseState, id: &str) -> Result<Vec<EventKind>, ReleaseError> {
    if !st.is_active(id) {
        return Err(ReleaseError::NotActive(id.to_string()));
    }
    Ok(vec![EventKind::ChallengeSkipped {
        challenge: id.to_string(),
    }])
}

/// `handforge unskip <id>`: active again, subject to the limit.
pub fn unskip(
    cfg: &ReleaseConfig,
    st: &ReleaseState,
    id: &str,
) -> Result<Vec<EventKind>, ReleaseError> {
    if !st.skipped.contains(id) {
        return Err(ReleaseError::NotSkipped(id.to_string()));
    }
    if st.active_count() >= cfg.max_active {
        return Err(ReleaseError::AtLimit {
            active: st.active_count(),
            max: cfg.max_active,
        });
    }
    Ok(vec![EventKind::ChallengeUnskipped {
        challenge: id.to_string(),
    }])
}

/// True when skipping `id` should warn that later parts of its arc build on it.
pub fn skip_needs_arc_warning(track: &[TrackEntry], id: &str) -> Option<String> {
    let entry = track.iter().find(|e| e.id == id)?;
    let (arc, part) = entry.arc.as_ref()?;
    let later = track
        .iter()
        .any(|e| e.arc.as_ref().is_some_and(|(a, p)| a == arc && p > part));
    later.then(|| arc.clone())
}

/// `handforge pause --weeks n | --until date`.
pub fn pause(
    st: &ReleaseState,
    now: Timestamp,
    until: Option<Timestamp>,
) -> Result<Vec<EventKind>, ReleaseError> {
    if st.is_paused_at(now) {
        return Err(ReleaseError::Paused);
    }
    Ok(vec![EventKind::Paused { from: now, until }])
}

/// `handforge resume`.
pub fn resume(st: &ReleaseState, now: Timestamp) -> Result<Vec<EventKind>, ReleaseError> {
    if !st.is_paused_at(now) {
        return Err(ReleaseError::NotPaused);
    }
    Ok(vec![EventKind::Resumed { at: now }])
}

/// What the status dashboard says about the next release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NextRelease {
    /// The next challenge unlocks at a slot.
    At { at: Timestamp, challenge: String },
    /// The next release is held.
    Held {
        reason: HeldReason,
        challenge: String,
    },
    /// Releases are paused until a time (or until resumed).
    Paused { until: Option<Timestamp> },
    /// The next slot is used up by an early unlock; the one after releases.
    AfterEarly { at: Timestamp, challenge: String },
    /// Nothing remains to release.
    TrackComplete,
    /// No release history (not initialized).
    Unknown,
}

/// Describes the next release for status output.
pub fn next_release(
    cfg: &ReleaseConfig,
    track: &[TrackEntry],
    st: &ReleaseState,
    now: Timestamp,
) -> NextRelease {
    let Some(init) = st.init_at else {
        return NextRelease::Unknown;
    };
    if let Some(p) = st.pause_at(now) {
        return NextRelease::Paused { until: p.until };
    }
    let Some(next) = st.next(track) else {
        return NextRelease::TrackComplete;
    };
    if st.held.is_some() || !next.ready {
        let reason = if next.ready {
            HeldReason::AtLimit
        } else {
            HeldReason::ContentNotReady
        };
        return NextRelease::Held {
            reason,
            challenge: next.id.clone(),
        };
    }
    let slots = upcoming_unpaused(cfg, st, init, now, 2);
    if st.early_credit {
        return NextRelease::AfterEarly {
            at: slots[1],
            challenge: next.id.clone(),
        };
    }
    NextRelease::At {
        at: slots[0],
        challenge: next.id.clone(),
    }
}

fn upcoming_unpaused(
    cfg: &ReleaseConfig,
    st: &ReleaseState,
    init: Timestamp,
    now: Timestamp,
    n: usize,
) -> Vec<Timestamp> {
    let mut out = Vec::with_capacity(n);
    let mut cursor = now;
    // Pauses are finite in practice; bound the search to ten years of slots.
    for _ in 0..520 {
        for s in cfg.schedule.upcoming(init, cursor, 1) {
            cursor = s;
            if !st.is_paused_at(s) {
                out.push(s);
            }
        }
        if out.len() == n {
            break;
        }
    }
    while out.len() < n {
        out.push(cursor);
    }
    out
}

/// A projected unlock date for the roadmap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projection {
    pub challenge: String,
    pub at: Timestamp,
}

/// Projects unlock dates for the challenges not yet unlocked, assuming one
/// release per unpaused slot (and the early-unlock slot used up).
pub fn projections(
    cfg: &ReleaseConfig,
    track: &[TrackEntry],
    st: &ReleaseState,
    now: Timestamp,
) -> Vec<Projection> {
    let Some(init) = st.init_at else {
        return vec![];
    };
    let start = st.position(track).map_or(0, |p| p + 1);
    let remaining: Vec<&TrackEntry> = track[start..]
        .iter()
        .filter(|e| !st.is_unlocked(&e.id))
        .collect();
    if remaining.is_empty() {
        return vec![];
    }
    let skip = usize::from(st.early_credit);
    let slots = upcoming_unpaused(cfg, st, init, now, remaining.len() + skip);
    remaining
        .into_iter()
        .zip(slots.into_iter().skip(skip))
        .map(|(e, at)| Projection {
            challenge: e.id.clone(),
            at,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{AiUse, EVENT_SCHEMA, Event};
    use crate::time::Weekday;
    use jiff::civil::Time;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn cfg(max_active: u32) -> ReleaseConfig {
        ReleaseConfig {
            schedule: Schedule::in_zone("UTC", Weekday::Mon, Time::constant(9, 0, 0, 0)).unwrap(),
            max_active,
        }
    }

    fn track(ready: usize, total: usize) -> Vec<TrackEntry> {
        (1..=total)
            .map(|i| TrackEntry::new(&format!("c{i}"), i <= ready))
            .collect()
    }

    /// A tiny event-sourced simulation: every step appends events and runs `advance`.
    struct Sim {
        cfg: ReleaseConfig,
        track: Vec<TrackEntry>,
        events: Vec<Event>,
        seq: u64,
    }

    impl Sim {
        fn new(cfg: ReleaseConfig, track: Vec<TrackEntry>, init: &str) -> Sim {
            let mut s = Sim {
                cfg,
                track,
                events: vec![],
                seq: 0,
            };
            let init = ts(init);
            let kinds = init_events(&s.track, init, "systems");
            s.append(init, kinds);
            s
        }

        fn append(&mut self, at: Timestamp, kinds: Vec<EventKind>) {
            for kind in kinds {
                self.seq += 1;
                self.events.push(Event {
                    v: EVENT_SCHEMA,
                    id: format!("{:026}", self.seq),
                    ts: at,
                    learner: "lrn_test".into(),
                    kind,
                });
            }
        }

        /// Runs `advance` as any command would.
        fn run(&mut self, now: &str) -> Vec<EventKind> {
            let now = ts(now);
            let out = advance(&self.cfg, &self.track, &self.events, now);
            self.append(now, out.clone());
            out
        }

        fn state(&self) -> ReleaseState {
            ReleaseState::replay(&self.events)
        }

        fn complete(&mut self, id: &str, now: &str) {
            self.run(now);
            assert!(self.state().is_active(id), "{id} not active");
            self.append(
                ts(now),
                vec![EventKind::ChallengeCompleted {
                    challenge: id.into(),
                    ai_use: AiUse::None,
                    pledge: true,
                    repo_url: None,
                    path: None,
                    commit: None,
                }],
            );
            self.run(now);
        }

        fn unlocks(&self) -> Vec<(String, Timestamp, UnlockReason)> {
            let st = self.state();
            st.unlocked
                .iter()
                .map(|c| (c.clone(), st.unlocked_at[c], st.unlock_reason[c]))
                .collect()
        }

        fn outcomes(&self) -> Vec<(Timestamp, SlotOutcome)> {
            replay_order(&self.events)
                .into_iter()
                .filter_map(|e| match e.kind {
                    EventKind::ReleaseProcessed { slot, outcome, .. } => Some((slot, outcome)),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn week_one_available_right_after_init() {
        // Scenario: Week 1 available right after init.
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-02T10:00:00Z");
        let st = sim.state();
        assert_eq!(st.active(), ["c1"]);
        assert_eq!(st.unlocked_at["c1"], ts("2027-01-02T10:00:00Z"));
        assert_eq!(st.unlock_reason["c1"], UnlockReason::Init);
    }

    #[test]
    fn release_passes_through_below_the_limit() {
        // Scenario: Release passes through below the limit — unlocked at the slot's time.
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-12T20:00:00Z");
        assert_eq!(
            sim.unlocks()[1],
            (
                "c2".to_string(),
                ts("2027-01-11T09:00:00Z"),
                UnlockReason::Slot
            )
        );
    }

    #[test]
    fn release_held_at_the_limit() {
        // Scenario: Release held at the limit.
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-11T09:00:00Z"); // c2 unlocks: 2 active
        let out = sim.run("2027-01-18T09:30:00Z");
        assert_eq!(
            out,
            vec![EventKind::ReleaseProcessed {
                slot: ts("2027-01-18T09:00:00Z"),
                outcome: SlotOutcome::Held,
                challenge: None,
                held: Some(HeldReason::AtLimit),
            }]
        );
        let st = sim.state();
        assert_eq!(st.active().len(), 2);
        assert_eq!(
            next_release(&sim.cfg, &sim.track, &st, ts("2027-01-18T09:30:00Z")),
            NextRelease::Held {
                reason: HeldReason::AtLimit,
                challenge: "c3".into()
            }
        );
    }

    #[test]
    fn completing_a_challenge_fires_the_held_release() {
        // Scenario: Completing a challenge fires the held release (on Wednesday).
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-18T10:00:00Z"); // c2 at 11th, held at 18th
        assert!(sim.state().held.is_some());
        sim.complete("c1", "2027-01-20T18:00:00Z");
        let last = sim.unlocks().pop().unwrap();
        assert_eq!(
            last,
            (
                "c3".to_string(),
                ts("2027-01-20T18:00:00Z"),
                UnlockReason::Held
            )
        );
        assert!(sim.state().held.is_none());
    }

    #[test]
    fn two_slots_pass_while_at_the_limit() {
        // Scenario: Two slots pass while at the limit.
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-11T10:00:00Z"); // 2 active now
        sim.run("2027-01-25T10:00:00Z"); // two slots pass
        sim.complete("c1", "2027-01-26T10:00:00Z");
        let unlocked_after: Vec<_> = sim.unlocks().into_iter().skip(2).collect();
        assert_eq!(unlocked_after.len(), 1, "exactly one new challenge");
        let outcomes = sim.outcomes();
        assert_eq!(outcomes[1], (ts("2027-01-18T09:00:00Z"), SlotOutcome::Held));
        assert_eq!(
            outcomes[2],
            (ts("2027-01-25T09:00:00Z"), SlotOutcome::Forfeited)
        );
    }

    #[test]
    fn next_challenge_still_planned() {
        // Scenario: Next challenge still planned — held for content.
        let mut sim = Sim::new(cfg(2), track(1, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-11T10:00:00Z");
        let st = sim.state();
        assert_eq!(st.unlocked, ["c1"]);
        assert_eq!(st.held, Some(HeldReason::ContentNotReady));
        assert_eq!(
            next_release(&sim.cfg, &sim.track, &st, ts("2027-01-11T10:00:00Z")),
            NextRelease::Held {
                reason: HeldReason::ContentNotReady,
                challenge: "c2".into()
            }
        );
    }

    #[test]
    fn update_makes_the_content_ready() {
        // Scenario: Update makes the content ready — unlocked on the next command run.
        let mut sim = Sim::new(cfg(2), track(1, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-11T10:00:00Z");
        sim.track = track(6, 6); // new content installed
        let out = sim.run("2027-01-12T08:00:00Z");
        assert_eq!(
            out,
            vec![EventKind::ChallengeUnlocked {
                challenge: "c2".into(),
                at: ts("2027-01-12T08:00:00Z"),
                reason: UnlockReason::Held,
            }]
        );
    }

    #[test]
    fn pulling_next_weeks_challenge_early() {
        // Scenario: Pulling next week's challenge early (Thursday 2027-01-14).
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        sim.complete("c1", "2027-01-08T10:00:00Z");
        sim.run("2027-01-11T10:00:00Z"); // c2 active (one active)
        let now = ts("2027-01-14T12:00:00Z");
        let st = sim.state();
        assert_eq!(st.active(), ["c2"]);
        let early = request_early(&sim.cfg, &sim.track, &st, now).unwrap();
        sim.append(now, early);
        assert_eq!(
            sim.unlocks()[2],
            ("c3".to_string(), now, UnlockReason::Early)
        );
        assert_eq!(
            next_release(&sim.cfg, &sim.track, &sim.state(), now),
            NextRelease::AfterEarly {
                at: ts("2027-01-25T09:00:00Z"),
                challenge: "c4".into()
            }
        );
        sim.complete("c2", "2027-01-17T10:00:00Z");
        let out = sim.run("2027-01-18T10:00:00Z");
        assert_eq!(
            out,
            vec![EventKind::ReleaseProcessed {
                slot: ts("2027-01-18T09:00:00Z"),
                outcome: SlotOutcome::ConsumedByEarly,
                challenge: None,
                held: None,
            }]
        );
        sim.run("2027-01-25T10:00:00Z");
        assert_eq!(sim.unlocks()[3].0, "c4");
        assert_eq!(sim.unlocks()[3].1, ts("2027-01-25T09:00:00Z"));
    }

    #[test]
    fn early_unlock_refused_at_the_limit() {
        // Scenario: Early unlock refused at the limit.
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-11T10:00:00Z");
        let err = request_early(
            &sim.cfg,
            &sim.track,
            &sim.state(),
            ts("2027-01-12T10:00:00Z"),
        )
        .unwrap_err();
        assert_eq!(err, ReleaseError::AtLimit { active: 2, max: 2 });
        assert!(err.to_string().contains("complete or skip"));
    }

    #[test]
    fn early_unlock_only_once() {
        let mut sim = Sim::new(cfg(3), track(6, 6), "2027-01-02T10:00:00Z");
        let now = ts("2027-01-03T10:00:00Z");
        let e = request_early(&sim.cfg, &sim.track, &sim.state(), now).unwrap();
        sim.append(now, e);
        assert_eq!(
            request_early(&sim.cfg, &sim.track, &sim.state(), now).unwrap_err(),
            ReleaseError::AlreadyEarly
        );
    }

    #[test]
    fn two_week_vacation() {
        // Scenario: Two-week vacation (pause --weeks 2 on Saturday 2027-01-16).
        let mut sim = Sim::new(cfg(3), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-16T10:00:00Z");
        let now = ts("2027-01-16T10:00:00Z");
        let until = now.checked_add(crate::time::WEEK * 2).unwrap();
        let p = pause(&sim.state(), now, Some(until)).unwrap();
        sim.append(now, p);
        sim.run("2027-01-26T10:00:00Z");
        let outcomes = sim.outcomes();
        assert_eq!(
            outcomes[1],
            (ts("2027-01-18T09:00:00Z"), SlotOutcome::Paused)
        );
        assert_eq!(
            outcomes[2],
            (ts("2027-01-25T09:00:00Z"), SlotOutcome::Paused)
        );
        assert_eq!(
            next_release(
                &sim.cfg,
                &sim.track,
                &sim.state(),
                ts("2027-01-31T10:00:00Z")
            ),
            NextRelease::At {
                at: ts("2027-02-01T09:00:00Z"),
                challenge: "c3".into()
            }
        );
        sim.run("2027-02-01T09:00:00Z");
        assert_eq!(
            sim.unlocks()[2],
            ("c3".into(), ts("2027-02-01T09:00:00Z"), UnlockReason::Slot)
        );
    }

    #[test]
    fn resume_ends_the_pause_early() {
        let mut sim = Sim::new(cfg(3), track(6, 6), "2027-01-02T10:00:00Z");
        let now = ts("2027-01-09T10:00:00Z");
        let p = pause(&sim.state(), now, None).unwrap();
        sim.append(now, p);
        sim.run("2027-01-12T10:00:00Z");
        let r = resume(&sim.state(), ts("2027-01-12T10:00:00Z")).unwrap();
        sim.append(ts("2027-01-12T10:00:00Z"), r);
        sim.run("2027-01-18T10:00:00Z");
        let outcomes = sim.outcomes();
        assert_eq!(outcomes[0].1, SlotOutcome::Paused);
        assert_eq!(outcomes[1].1, SlotOutcome::Unlocked);
        assert_eq!(
            resume(&sim.state(), ts("2027-01-18T10:00:00Z")).unwrap_err(),
            ReleaseError::NotPaused
        );
    }

    #[test]
    fn skip_frees_a_slot() {
        // Scenario: Skip frees a slot — the held release fires.
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-18T10:00:00Z");
        assert!(sim.state().held.is_some());
        let now = ts("2027-01-19T10:00:00Z");
        let s = skip(&sim.state(), "c1").unwrap();
        sim.append(now, s);
        sim.run("2027-01-19T10:00:00Z");
        assert_eq!(sim.unlocks()[2], ("c3".into(), now, UnlockReason::Held));
        // Unskip is refused while at the limit again.
        assert_eq!(
            unskip(&sim.cfg, &sim.state(), "c1").unwrap_err(),
            ReleaseError::AtLimit { active: 2, max: 2 }
        );
    }

    #[test]
    fn skipping_an_arc_part_warns() {
        // Scenario: Skipping an arc part (the CLI asks for confirmation).
        let mut t = track(6, 6);
        t[2].arc = Some(("redis".into(), 1));
        t[3].arc = Some(("redis".into(), 2));
        assert_eq!(skip_needs_arc_warning(&t, "c3"), Some("redis".into()));
        assert_eq!(skip_needs_arc_warning(&t, "c4"), None);
        assert_eq!(skip_needs_arc_warning(&t, "c1"), None);
    }

    #[test]
    fn machine_off_for_three_weeks() {
        // Scenario: Machine off for three weeks.
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        let out = sim.run("2027-01-26T10:00:00Z");
        assert_eq!(out.len(), 4);
        let outcomes = sim.outcomes();
        assert_eq!(
            outcomes,
            vec![
                (ts("2027-01-11T09:00:00Z"), SlotOutcome::Unlocked),
                (ts("2027-01-18T09:00:00Z"), SlotOutcome::Held),
                (ts("2027-01-25T09:00:00Z"), SlotOutcome::Forfeited),
            ]
        );
        assert_eq!(sim.unlocks()[1].1, ts("2027-01-11T09:00:00Z"));
    }

    #[test]
    fn same_inputs_same_result() {
        // Scenario: Same inputs, same result.
        let mut sim = Sim::new(cfg(2), track(3, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-12T10:00:00Z");
        let now = ts("2027-02-20T10:00:00Z");
        let a = advance(&sim.cfg, &sim.track, &sim.events, now);
        let b = advance(&sim.cfg, &sim.track, &sim.events, now);
        assert_eq!(a, b);
        // Running a command many times in between changes nothing.
        let mut once = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        once.run("2027-02-01T10:00:00Z");
        let mut often = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        for day in 3..=31 {
            often.run(&format!("2027-01-{day:02}T10:00:00Z"));
        }
        often.run("2027-02-01T10:00:00Z");
        assert_eq!(once.unlocks(), often.unlocks());
        assert_eq!(once.outcomes(), often.outcomes());
    }

    #[test]
    fn last_challenge_completed() {
        // Scenario: Last challenge completed — later slots unlock nothing.
        let mut sim = Sim::new(cfg(2), track(2, 2), "2027-01-02T10:00:00Z");
        sim.run("2027-01-11T10:00:00Z");
        sim.complete("c1", "2027-01-12T10:00:00Z");
        sim.complete("c2", "2027-01-13T10:00:00Z");
        let st = sim.state();
        assert!(st.track_complete(&sim.track));
        assert_eq!(
            next_release(&sim.cfg, &sim.track, &st, ts("2027-01-13T10:00:00Z")),
            NextRelease::TrackComplete
        );
        let out = sim.run("2027-01-18T10:00:00Z");
        assert_eq!(
            out,
            vec![EventKind::ReleaseProcessed {
                slot: ts("2027-01-18T09:00:00Z"),
                outcome: SlotOutcome::TrackComplete,
                challenge: None,
                held: None,
            }]
        );
    }

    #[test]
    fn challenge_inserted_before_the_position_is_a_bonus() {
        // curriculum-track: Challenge inserted before the learner's position.
        let mut sim = Sim::new(cfg(3), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-18T10:00:00Z");
        let before = sim.state().unlocked.clone();
        sim.track.insert(1, TrackEntry::new("new-one", true));
        let out = sim.run("2027-01-19T10:00:00Z");
        assert!(out.is_empty(), "nothing unlocked automatically");
        let st = sim.state();
        assert_eq!(st.unlocked, before);
        assert_eq!(st.bonus(&sim.track).len(), 1);
        assert_eq!(st.next(&sim.track).unwrap().id, "c4");
        let now = ts("2027-01-19T10:00:00Z");
        let b = request_bonus(&sim.cfg, &sim.track, &st, "new-one", now);
        assert_eq!(b.unwrap_err(), ReleaseError::AtLimit { active: 3, max: 3 });
        sim.complete("c1", "2027-01-19T11:00:00Z");
        let b = request_bonus(&sim.cfg, &sim.track, &sim.state(), "new-one", now).unwrap();
        sim.append(now, b);
        assert!(sim.state().is_active("new-one"));
        assert_eq!(
            request_bonus(&sim.cfg, &sim.track, &sim.state(), "c5", now).unwrap_err(),
            ReleaseError::NotBonus("c5".into())
        );
    }

    #[test]
    fn projected_dates() {
        let mut sim = Sim::new(cfg(2), track(6, 6), "2027-01-02T10:00:00Z");
        sim.run("2027-01-03T10:00:00Z");
        let p = projections(
            &sim.cfg,
            &sim.track,
            &sim.state(),
            ts("2027-01-03T10:00:00Z"),
        );
        assert_eq!(p.len(), 5);
        assert_eq!(
            p[0],
            Projection {
                challenge: "c2".into(),
                at: ts("2027-01-11T09:00:00Z")
            }
        );
        assert_eq!(p[4].at, ts("2027-02-08T09:00:00Z"));
    }

    mod props {
        use super::*;
        use proptest::prelude::*;

        #[derive(Debug, Clone)]
        enum Step {
            Days(u8),
            CompleteOldest,
            SkipNewest,
            Early,
            PauseWeeks(u8),
        }

        fn step() -> impl Strategy<Value = Step> {
            prop_oneof![
                (1u8..10).prop_map(Step::Days),
                Just(Step::CompleteOldest),
                Just(Step::SkipNewest),
                Just(Step::Early),
                (1u8..3).prop_map(Step::PauseWeeks),
            ]
        }

        proptest! {
            #![proptest_config(ProptestConfig::with_cases(64))]
            #[test]
            fn replay_is_deterministic_and_never_exceeds_max_active(
                max in 1u32..4,
                ready in 1usize..12,
                steps in proptest::collection::vec(step(), 1..40),
            ) {
                let mut sim = Sim::new(cfg(max), track(ready, 12), "2027-01-02T10:00:00Z");
                let mut now = ts("2027-01-02T10:00:00Z");
                for s in steps {
                    match s {
                        Step::Days(d) => now = now.checked_add(crate::time::DAY * i32::from(d)).unwrap(),
                        Step::CompleteOldest => {
                            if let Some(id) = sim.state().active().first().map(|s| s.to_string()) {
                                sim.append(now, vec![EventKind::ChallengeCompleted {
                                    challenge: id, ai_use: AiUse::None, pledge: true,
                                    repo_url: None, path: None, commit: None,
                                }]);
                            }
                        }
                        Step::SkipNewest => {
                            if let Some(id) = sim.state().active().last().map(|s| s.to_string()) {
                                let e = skip(&sim.state(), &id).unwrap();
                                sim.append(now, e);
                            }
                        }
                        Step::Early => {
                            if let Ok(e) = request_early(&sim.cfg, &sim.track, &sim.state(), now) {
                                sim.append(now, e);
                            }
                        }
                        Step::PauseWeeks(w) => {
                            let until = now.checked_add(crate::time::WEEK * i32::from(w)).unwrap();
                            if let Ok(e) = pause(&sim.state(), now, Some(until)) {
                                sim.append(now, e);
                            }
                        }
                    }
                    let out = advance(&sim.cfg, &sim.track, &sim.events, now);
                    let again = advance(&sim.cfg, &sim.track, &sim.events, now);
                    prop_assert_eq!(&out, &again);
                    sim.append(now, out);
                    prop_assert!(sim.state().active_count() <= max);
                    // Idempotent: a second run at the same time adds nothing.
                    prop_assert!(advance(&sim.cfg, &sim.track, &sim.events, now).is_empty());
                }
            }
        }
    }
}
