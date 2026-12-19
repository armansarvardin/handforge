//! Derived progress: per-challenge state and statistics, rebuilt from the log.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::Serialize;

use crate::events::{
    AiUse, BenchOutcome, Event, EventKind, MilestoneOutcome, SlotOutcome, UnlockReason, Verdict,
    VerificationOutcome, replay_order,
};
use crate::model::{SkillArea, TopicsManifest};
use crate::release::ReleaseState;
use crate::time::WEEK;

/// A challenge's directory after `handforge start`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Started {
    pub at: Timestamp,
    pub dir: String,
    pub language: String,
}

/// A recorded completion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Completion {
    pub at: Timestamp,
    pub ai_use: AiUse,
    pub pledge: bool,
    pub repo_url: Option<String>,
    pub path: Option<String>,
    pub commit: Option<String>,
}

/// The public repository linked to a challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepoLink {
    pub url: String,
    pub path: Option<String>,
}

/// One evaluation of a pushed commit.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Evaluation {
    pub at: Timestamp,
    pub url: String,
    pub path: Option<String>,
    pub commit: String,
    pub content_version: String,
    pub milestones: Vec<MilestoneOutcome>,
    pub bench: Vec<BenchOutcome>,
    pub verdict: Verdict,
}

/// One re-verification of a completed challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Verification {
    pub at: Timestamp,
    pub commit: String,
    pub content_version: String,
    pub outcome: VerificationOutcome,
}

/// The release-notification issue for a challenge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct IssueRef {
    pub repo: String,
    pub number: u64,
    pub url: String,
    pub closed: bool,
}

/// Everything known about one unlocked challenge.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChallengeProgress {
    pub id: String,
    /// The learner's own unlock sequence number (1-based), used for `nn-slug` names.
    pub seq: u32,
    pub unlocked_at: Timestamp,
    pub unlock_reason: UnlockReason,
    pub started: Option<Started>,
    pub completed: Option<Completion>,
    pub skipped: bool,
    pub local_passes: BTreeSet<String>,
    pub verified_passes: BTreeSet<String>,
    /// Hints revealed, as `milestone → highest hint number`.
    pub hints: BTreeMap<String, u32>,
    pub repo: Option<RepoLink>,
    pub evaluations: Vec<Evaluation>,
    pub verifications: Vec<Verification>,
    pub issue: Option<IssueRef>,
}

impl ChallengeProgress {
    pub fn is_active(&self) -> bool {
        self.completed.is_none() && !self.skipped
    }

    pub fn hints_used(&self) -> u32 {
        self.hints.values().sum()
    }

    pub fn latest_evaluation(&self) -> Option<&Evaluation> {
        self.evaluations.last()
    }

    /// The latest evaluation whose verdict is a full core pass.
    pub fn passing_evaluation(&self) -> Option<&Evaluation> {
        self.evaluations
            .iter()
            .rev()
            .find(|e| e.verdict == Verdict::Pass)
    }

    /// `nn-slug`, e.g. `04-gzip`.
    pub fn numbered_slug(&self) -> String {
        format!("{:02}-{}", self.seq, self.id)
    }
}

/// A recorded quiz grade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuizGrade {
    pub at: Timestamp,
    pub challenge: String,
    pub question: u32,
    pub remembered: bool,
}

/// Full derived progress.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    /// Unlocked challenges in unlock order.
    pub challenges: Vec<ChallengeProgress>,
    pub release: ReleaseState,
    pub quiz: Vec<QuizGrade>,
    /// References of notifications already sent (`unlock:jq-lite`, …).
    pub notifications: BTreeSet<String>,
    /// Processed slots with their outcomes, in order.
    pub slots: Vec<(Timestamp, SlotOutcome)>,
    /// Skip instants per challenge (for streak computation).
    pub skipped_at: BTreeMap<String, Timestamp>,
}

impl Progress {
    pub fn from_events(events: &[Event]) -> Progress {
        let mut p = Progress::default();
        for e in replay_order(events) {
            p.release.apply(&e.kind);
            p.apply(&e);
        }
        p
    }

    pub fn get(&self, id: &str) -> Option<&ChallengeProgress> {
        self.challenges.iter().find(|c| c.id == id)
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut ChallengeProgress> {
        self.challenges.iter_mut().find(|c| c.id == id)
    }

    pub fn active(&self) -> Vec<&ChallengeProgress> {
        self.challenges.iter().filter(|c| c.is_active()).collect()
    }

    /// The challenge whose directory is `dir` (arc parts share a directory; the
    /// most recently unlocked one wins).
    pub fn by_dir(&self, dir: &str) -> Option<&ChallengeProgress> {
        self.challenges
            .iter()
            .rev()
            .find(|c| c.started.as_ref().is_some_and(|s| s.dir == dir))
    }

    fn apply(&mut self, e: &Event) {
        let at = e.ts;
        match &e.kind {
            EventKind::ChallengeUnlocked {
                challenge,
                at,
                reason,
            } => {
                if self.get(challenge).is_none() {
                    let seq = self.challenges.len() as u32 + 1;
                    self.challenges.push(ChallengeProgress {
                        id: challenge.clone(),
                        seq,
                        unlocked_at: *at,
                        unlock_reason: *reason,
                        started: None,
                        completed: None,
                        skipped: false,
                        local_passes: BTreeSet::new(),
                        verified_passes: BTreeSet::new(),
                        hints: BTreeMap::new(),
                        repo: None,
                        evaluations: vec![],
                        verifications: vec![],
                        issue: None,
                    });
                }
            }
            EventKind::ReleaseProcessed { slot, outcome, .. } => self.slots.push((*slot, *outcome)),
            EventKind::ChallengeStarted {
                challenge,
                dir,
                language,
            } => {
                if let Some(c) = self.get_mut(challenge) {
                    c.started.get_or_insert(Started {
                        at,
                        dir: dir.clone(),
                        language: language.clone(),
                    });
                }
            }
            EventKind::MilestonePassed {
                challenge,
                milestone,
                ..
            } => {
                if let Some(c) = self.get_mut(challenge) {
                    c.local_passes.insert(milestone.clone());
                }
            }
            EventKind::HintRevealed {
                challenge,
                milestone,
                hint,
            } => {
                if let Some(c) = self.get_mut(challenge) {
                    let h = c.hints.entry(milestone.clone()).or_insert(0);
                    *h = (*h).max(*hint);
                }
            }
            EventKind::ChallengeCompleted {
                challenge,
                ai_use,
                pledge,
                repo_url,
                path,
                commit,
            } => {
                if let Some(c) = self.get_mut(challenge) {
                    c.skipped = false;
                    c.completed = Some(Completion {
                        at,
                        ai_use: *ai_use,
                        pledge: *pledge,
                        repo_url: repo_url.clone(),
                        path: path.clone(),
                        commit: commit.clone(),
                    });
                }
            }
            EventKind::ChallengeSkipped { challenge } => {
                if let Some(c) = self.get_mut(challenge) {
                    c.skipped = true;
                }
                self.skipped_at.entry(challenge.clone()).or_insert(at);
            }
            EventKind::ChallengeUnskipped { challenge } => {
                if let Some(c) = self.get_mut(challenge) {
                    c.skipped = false;
                }
                self.skipped_at.remove(challenge);
            }
            EventKind::QuizGraded {
                challenge,
                question,
                remembered,
            } => self.quiz.push(QuizGrade {
                at,
                challenge: challenge.clone(),
                question: *question,
                remembered: *remembered,
            }),
            EventKind::NotificationSent { reference, .. } => {
                self.notifications.insert(reference.clone());
            }
            EventKind::IssueOpened {
                challenge,
                repo,
                number,
                url,
            } => {
                if let Some(c) = self.get_mut(challenge) {
                    c.issue = Some(IssueRef {
                        repo: repo.clone(),
                        number: *number,
                        url: url.clone(),
                        closed: false,
                    });
                }
            }
            EventKind::IssueClosed { challenge, .. } => {
                if let Some(c) = self.get_mut(challenge)
                    && let Some(i) = c.issue.as_mut()
                {
                    i.closed = true;
                }
            }
            EventKind::RepoLinked {
                challenge,
                url,
                path,
            } => {
                if let Some(c) = self.get_mut(challenge) {
                    c.repo = Some(RepoLink {
                        url: url.clone(),
                        path: path.clone(),
                    });
                }
            }
            EventKind::EvaluationRecorded {
                challenge,
                url,
                path,
                commit,
                content_version,
                milestones,
                bench,
                verdict,
            } => {
                if let Some(c) = self.get_mut(challenge) {
                    for m in milestones.iter().filter(|m| m.passed) {
                        c.verified_passes.insert(m.milestone.clone());
                    }
                    c.evaluations.push(Evaluation {
                        at,
                        url: url.clone(),
                        path: path.clone(),
                        commit: commit.clone(),
                        content_version: content_version.clone(),
                        milestones: milestones.clone(),
                        bench: bench.clone(),
                        verdict: *verdict,
                    });
                }
            }
            EventKind::VerificationRecorded {
                challenge,
                commit,
                content_version,
                outcome,
                ..
            } => {
                if let Some(c) = self.get_mut(challenge) {
                    c.verifications.push(Verification {
                        at,
                        commit: commit.clone(),
                        content_version: content_version.clone(),
                        outcome: *outcome,
                    });
                }
            }
            _ => {}
        }
    }
}

/// Facts about a challenge from the installed content, used by statistics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChallengeFacts {
    pub difficulty: i64,
    pub topics: Vec<String>,
}

/// Topic coverage for one skill area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AreaCoverage {
    pub area: SkillArea,
    pub covered: usize,
    pub total: usize,
}

/// `handforge stats`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Stats {
    pub completed: u32,
    pub skipped: u32,
    pub on_time: u32,
    /// Share of completed challenges finished within seven days of unlock (0–1).
    pub on_time_rate: Option<f64>,
    pub current_streak: u32,
    pub longest_streak: u32,
    pub hints_used: u32,
    pub hand_written: u32,
    pub generated_code: u32,
    /// Consecutive hand-written completions, most recent first.
    pub hand_written_streak: u32,
    pub verifiable: u32,
    pub unverifiable: u32,
    pub coverage: Vec<AreaCoverage>,
    /// `(completed at, id, difficulty)` in completion order.
    pub difficulty_over_time: Vec<(Timestamp, String, i64)>,
}

/// Status of one release week, used for streaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WeekStatus {
    Success,
    Neutral,
    Break,
}

/// The release weeks: `[init, slot1)`, `[slot1, slot2)`, …, and the current partial week.
/// Returns `(start, end, finished, status)`.
pub fn release_weeks(
    p: &Progress,
    now: Timestamp,
) -> Vec<(Timestamp, Timestamp, bool, WeekStatus)> {
    let Some(init) = p.release.init_at else {
        return vec![];
    };
    let mut bounds: Vec<(Timestamp, Option<SlotOutcome>)> = vec![(init, None)];
    for (slot, outcome) in &p.slots {
        if *slot <= now && *slot > bounds.last().map_or(init, |b| b.0) {
            bounds.push((*slot, Some(*outcome)));
        }
    }
    let completions: Vec<Timestamp> = p
        .challenges
        .iter()
        .filter_map(|c| c.completed.as_ref().map(|d| d.at))
        .collect();
    let mut out = Vec::new();
    for (i, (start, outcome)) in bounds.iter().enumerate() {
        let (end, finished) = match bounds.get(i + 1) {
            Some((s, _)) => (*s, true),
            None => (now, false),
        };
        let completed_in = completions
            .iter()
            .any(|t| *t >= *start && (*t < end || (!finished && *t <= end)));
        let status = if completed_in {
            WeekStatus::Success
        } else if *outcome == Some(SlotOutcome::Paused) || !active_during(p, *start, end) {
            WeekStatus::Neutral
        } else {
            WeekStatus::Break
        };
        out.push((*start, end, finished, status));
    }
    out
}

fn active_during(p: &Progress, start: Timestamp, end: Timestamp) -> bool {
    p.challenges.iter().any(|c| {
        let finished = c
            .completed
            .as_ref()
            .map(|d| d.at)
            .or_else(|| p.skipped_at.get(&c.id).copied());
        c.unlocked_at < end && finished.is_none_or(|f| f > start)
    })
}

/// Computes `(current, longest)` weekly streaks.
pub fn streaks(p: &Progress, now: Timestamp) -> (u32, u32) {
    let mut cur = 0u32;
    let mut longest = 0u32;
    for (_, _, finished, status) in release_weeks(p, now) {
        match status {
            WeekStatus::Success => cur += 1,
            WeekStatus::Neutral => {}
            WeekStatus::Break if finished => cur = 0,
            WeekStatus::Break => {}
        }
        longest = longest.max(cur);
    }
    (cur, longest)
}

/// Computes statistics. `facts` gives difficulty and topics for each challenge id.
pub fn stats(
    p: &Progress,
    now: Timestamp,
    facts: &BTreeMap<String, ChallengeFacts>,
    topics: Option<&TopicsManifest>,
) -> Stats {
    let mut completed: Vec<&ChallengeProgress> = p
        .challenges
        .iter()
        .filter(|c| c.completed.is_some())
        .collect();
    completed.sort_by_key(|c| c.completed.as_ref().map(|d| d.at));
    let on_time = completed
        .iter()
        .filter(|c| {
            let done = c.completed.as_ref().expect("filtered").at;
            done.duration_since(c.unlocked_at) <= WEEK
        })
        .count() as u32;
    let hand_written = completed
        .iter()
        .filter(|c| {
            c.completed
                .as_ref()
                .expect("filtered")
                .ai_use
                .hand_written()
        })
        .count() as u32;
    let hand_written_streak = completed
        .iter()
        .rev()
        .take_while(|c| {
            c.completed
                .as_ref()
                .expect("filtered")
                .ai_use
                .hand_written()
        })
        .count() as u32;
    // Unverifiable: no recorded repository and commit to re-evaluate, or the
    // latest verification could not reach the repository.
    let unverifiable = completed
        .iter()
        .filter(|c| {
            let done = c.completed.as_ref().expect("filtered");
            done.repo_url.is_none()
                || done.commit.is_none()
                || c.verifications
                    .last()
                    .is_some_and(|v| v.outcome == VerificationOutcome::Unreachable)
        })
        .count() as u32;
    let (current_streak, longest_streak) = streaks(p, now);

    let mut coverage = Vec::new();
    if let Some(t) = topics {
        let covered: BTreeSet<&str> = completed
            .iter()
            .filter_map(|c| facts.get(&c.id))
            .flat_map(|f| f.topics.iter().map(String::as_str))
            .collect();
        for area in SkillArea::ALL {
            let in_area: Vec<&str> = t
                .topics
                .iter()
                .filter(|x| x.skill_area == area)
                .map(|x| x.id.as_str())
                .collect();
            coverage.push(AreaCoverage {
                area,
                covered: in_area.iter().filter(|id| covered.contains(*id)).count(),
                total: in_area.len(),
            });
        }
    }

    Stats {
        completed: completed.len() as u32,
        skipped: p.challenges.iter().filter(|c| c.skipped).count() as u32,
        on_time,
        on_time_rate: (!completed.is_empty()).then(|| f64::from(on_time) / completed.len() as f64),
        current_streak,
        longest_streak,
        hints_used: p.challenges.iter().map(ChallengeProgress::hints_used).sum(),
        hand_written,
        generated_code: completed.len() as u32 - hand_written,
        hand_written_streak,
        verifiable: completed.len() as u32 - unverifiable,
        unverifiable,
        coverage,
        difficulty_over_time: completed
            .iter()
            .map(|c| {
                (
                    c.completed.as_ref().expect("filtered").at,
                    c.id.clone(),
                    facts.get(&c.id).map_or(0, |f| f.difficulty),
                )
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::{EVENT_SCHEMA, PassSource};
    use crate::model::Topic;
    use crate::release::{ReleaseConfig, TrackEntry, advance, init_events};
    use crate::time::{DAY, Schedule, Weekday};
    use jiff::civil::Time;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    struct Log {
        cfg: ReleaseConfig,
        track: Vec<TrackEntry>,
        events: Vec<Event>,
        n: u64,
    }

    impl Log {
        fn new(max: u32) -> Log {
            let cfg = ReleaseConfig {
                schedule: Schedule::in_zone("UTC", Weekday::Mon, Time::constant(9, 0, 0, 0))
                    .unwrap(),
                max_active: max,
            };
            let track = (1..=20)
                .map(|i| TrackEntry::new(&format!("c{i}"), true))
                .collect::<Vec<_>>();
            let mut l = Log {
                cfg,
                track,
                events: vec![],
                n: 0,
            };
            let init = ts("2027-01-02T10:00:00Z");
            let k = init_events(&l.track, init, "systems");
            l.push(init, k);
            l
        }

        fn push(&mut self, at: Timestamp, kinds: Vec<EventKind>) {
            for kind in kinds {
                self.n += 1;
                self.events.push(Event {
                    v: EVENT_SCHEMA,
                    id: format!("{:026}", self.n),
                    ts: at,
                    learner: "l".into(),
                    kind,
                });
            }
        }

        fn run(&mut self, at: Timestamp) {
            let out = advance(&self.cfg, &self.track, &self.events, at);
            self.push(at, out);
        }

        fn complete(&mut self, id: &str, at: Timestamp, ai_use: AiUse) {
            self.run(at);
            self.push(
                at,
                vec![EventKind::ChallengeCompleted {
                    challenge: id.into(),
                    ai_use,
                    pledge: ai_use.hand_written(),
                    repo_url: Some(format!("https://example.com/{id}.git")),
                    path: None,
                    commit: Some("abc".into()),
                }],
            );
            self.run(at);
        }

        fn progress(&self) -> Progress {
            Progress::from_events(&self.events)
        }

        /// Completes the oldest active challenge at `at`.
        fn complete_oldest(&mut self, at: Timestamp) {
            self.run(at);
            let id = self.progress().active()[0].id.clone();
            self.complete(&id, at, AiUse::None);
        }
    }

    fn no_facts() -> BTreeMap<String, ChallengeFacts> {
        BTreeMap::new()
    }

    #[test]
    fn typical_week_progress() {
        let mut l = Log::new(2);
        let at = ts("2027-01-03T10:00:00Z");
        l.push(
            at,
            vec![
                EventKind::ChallengeStarted {
                    challenge: "c1".into(),
                    dir: "challenges/01-c1".into(),
                    language: "rust".into(),
                },
                EventKind::MilestonePassed {
                    challenge: "c1".into(),
                    milestone: "m1".into(),
                    content_version: "0.1.0".into(),
                    source: PassSource::Local,
                },
                EventKind::MilestonePassed {
                    challenge: "c1".into(),
                    milestone: "m2".into(),
                    content_version: "0.1.0".into(),
                    source: PassSource::Local,
                },
                EventKind::HintRevealed {
                    challenge: "c1".into(),
                    milestone: "m2".into(),
                    hint: 1,
                },
                EventKind::RepoLinked {
                    challenge: "c1".into(),
                    url: "https://github.com/me/handforge-c1.git".into(),
                    path: None,
                },
                EventKind::EvaluationRecorded {
                    challenge: "c1".into(),
                    url: "https://github.com/me/handforge-c1.git".into(),
                    path: None,
                    commit: "3f2a9c1000000000000000000000000000000000".into(),
                    content_version: "0.1.0".into(),
                    milestones: vec![MilestoneOutcome {
                        milestone: "m1".into(),
                        core: true,
                        passed: true,
                        cases_passed: 3,
                        cases_total: 3,
                    }],
                    bench: vec![],
                    verdict: Verdict::Incomplete,
                },
            ],
        );
        let p = l.progress();
        let c = p.get("c1").unwrap();
        assert_eq!(c.local_passes.len(), 2);
        assert_eq!(c.verified_passes.len(), 1);
        assert_eq!(c.hints_used(), 1);
        assert_eq!(
            c.repo.as_ref().unwrap().url,
            "https://github.com/me/handforge-c1.git"
        );
        assert_eq!(c.latest_evaluation().unwrap().verdict, Verdict::Incomplete);
        assert!(c.passing_evaluation().is_none());
        assert_eq!(c.numbered_slug(), "01-c1");
        assert_eq!(p.by_dir("challenges/01-c1").unwrap().id, "c1");
    }

    #[test]
    fn on_time_rate() {
        // Scenario: On-time rate — four completed, three within seven days → 75%.
        let mut l = Log::new(4);
        l.complete("c1", ts("2027-01-05T10:00:00Z"), AiUse::None); // 3 days after init
        l.run(ts("2027-01-11T09:00:00Z")); // c2 at slot
        l.complete("c2", ts("2027-01-15T09:00:00Z"), AiUse::None); // 4 days
        l.run(ts("2027-01-18T09:00:00Z")); // c3
        l.run(ts("2027-01-25T09:00:00Z")); // c4
        l.complete("c3", ts("2027-01-26T09:00:00Z"), AiUse::None); // 8 days: late
        l.complete("c4", ts("2027-01-27T09:00:00Z"), AiUse::None); // 2 days
        let s = stats(&l.progress(), ts("2027-01-28T09:00:00Z"), &no_facts(), None);
        assert_eq!(s.completed, 4);
        assert_eq!(s.on_time, 3);
        assert_eq!(s.on_time_rate, Some(0.75));
    }

    /// Builds a streak of 5: one completion in each of the first five release weeks.
    fn streak_of_five() -> (Log, Timestamp) {
        let mut l = Log::new(3);
        // Week 0 [init, Jan 11), then weeks starting Jan 11, 18, 25, Feb 1.
        for day in [
            "2027-01-04",
            "2027-01-12",
            "2027-01-19",
            "2027-01-26",
            "2027-02-02",
        ] {
            l.complete_oldest(ts(&format!("{day}T10:00:00Z")));
        }
        let now = ts("2027-02-06T10:00:00Z");
        l.run(now);
        assert_eq!(streaks(&l.progress(), now), (5, 5));
        (l, now)
    }

    #[test]
    fn streak_kept_across_a_pause() {
        // Scenario: Streak kept across a pause.
        let (mut l, now) = streak_of_five();
        let until = now.checked_add(WEEK * 2).unwrap(); // covers Feb 8 and Feb 15
        l.push(
            now,
            vec![EventKind::Paused {
                from: now,
                until: Some(until),
            }],
        );
        l.run(ts("2027-02-21T10:00:00Z"));
        // First release week after the pause starts Feb 22.
        l.complete_oldest(ts("2027-02-23T10:00:00Z"));
        let p = l.progress();
        assert_eq!(streaks(&p, ts("2027-02-24T10:00:00Z")).0, 6);
    }

    #[test]
    fn streak_broken() {
        // Scenario: Streak broken — a full week without a pause or completion.
        let (mut l, _) = streak_of_five();
        let later = ts("2027-02-16T10:00:00Z"); // week of Feb 8 passed with nothing
        l.run(later);
        let (cur, longest) = streaks(&l.progress(), later);
        assert_eq!(cur, 0);
        assert_eq!(longest, 5);
    }

    #[test]
    fn week_with_nothing_active_is_neutral() {
        let mut l = Log::new(2);
        l.track = vec![TrackEntry::new("c1", true), TrackEntry::new("c2", false)];
        l.complete("c1", ts("2027-01-04T10:00:00Z"), AiUse::None);
        l.run(ts("2027-01-27T10:00:00Z")); // held for content three weeks
        assert_eq!(streaks(&l.progress(), ts("2027-01-27T10:00:00Z")), (1, 1));
    }

    #[test]
    fn honest_generated_code_report() {
        // Scenario: Honest generated-code report — completed but not hand-written,
        // and the hand-written streak resets.
        let mut l = Log::new(3);
        l.complete("c1", ts("2027-01-04T10:00:00Z"), AiUse::None);
        l.run(ts("2027-01-11T10:00:00Z"));
        l.complete("c2", ts("2027-01-12T10:00:00Z"), AiUse::ExplanationsOnly);
        let s = stats(&l.progress(), ts("2027-01-13T10:00:00Z"), &no_facts(), None);
        assert_eq!(s.hand_written_streak, 2);
        l.run(ts("2027-01-18T10:00:00Z"));
        l.complete("c3", ts("2027-01-19T10:00:00Z"), AiUse::GeneratedCode);
        let p = l.progress();
        assert_eq!(
            p.get("c3").unwrap().completed.as_ref().unwrap().ai_use,
            AiUse::GeneratedCode
        );
        let s = stats(&p, ts("2027-01-20T10:00:00Z"), &no_facts(), None);
        assert_eq!(s.completed, 3);
        assert_eq!(s.hand_written, 2);
        assert_eq!(s.generated_code, 1);
        assert_eq!(s.hand_written_streak, 0);
    }

    #[test]
    fn verifiable_counts_and_coverage() {
        let mut l = Log::new(3);
        l.complete("c1", ts("2027-01-04T10:00:00Z"), AiUse::None);
        l.push(
            ts("2027-01-05T10:00:00Z"),
            vec![EventKind::VerificationRecorded {
                challenge: "c1".into(),
                url: "u".into(),
                commit: "abc".into(),
                content_version: "0.1.0".into(),
                outcome: VerificationOutcome::Unreachable,
                milestones: vec![],
            }],
        );
        let topics = TopicsManifest {
            schema: 1,
            topics: vec![
                Topic {
                    id: "a/x".into(),
                    name: "X".into(),
                    skill_area: SkillArea::SystemDesign,
                },
                Topic {
                    id: "a/y".into(),
                    name: "Y".into(),
                    skill_area: SkillArea::SystemDesign,
                },
                Topic {
                    id: "b/z".into(),
                    name: "Z".into(),
                    skill_area: SkillArea::Performance,
                },
            ],
        };
        let facts = BTreeMap::from([(
            "c1".to_string(),
            ChallengeFacts {
                difficulty: 1,
                topics: vec!["a/x".into()],
            },
        )]);
        let s = stats(
            &l.progress(),
            ts("2027-01-06T10:00:00Z"),
            &facts,
            Some(&topics),
        );
        assert_eq!(s.unverifiable, 1);
        assert_eq!(s.verifiable, 0);
        let sd = s
            .coverage
            .iter()
            .find(|c| c.area == SkillArea::SystemDesign)
            .unwrap();
        assert_eq!((sd.covered, sd.total), (1, 2));
        assert_eq!(s.difficulty_over_time[0].2, 1);
        let _ = DAY;
    }
}
