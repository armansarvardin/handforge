//! `next --early`, `next --bonus`, `pause`, `resume`, `skip` and `unskip`,
//! end to end with `HANDFORGE_NOW`. Fixture order: alpha, beta, kv-proto
//! (arc kv part 1), kv-persist (part 2), gamma, delta (planned). Init is on
//! Saturday 2027-01-02 10:00 UTC with Monday 09:00 slots from 2027-01-11.

mod common;

use common::Env;
use predicates::prelude::*;

fn unlocked_at(env: &Env, id: &str) -> Option<String> {
    env.events_of("challenge_unlocked")
        .into_iter()
        .find(|e| e["challenge"] == id)
        .map(|e| e["at"].as_str().unwrap().to_string())
}

fn slot_outcome(env: &Env, slot: &str) -> Option<String> {
    env.events_of("release_processed")
        .into_iter()
        .find(|e| e["slot"] == slot)
        .map(|e| e["outcome"].as_str().unwrap().to_string())
}

#[test]
fn pulling_next_weeks_challenge_early() {
    let env = Env::new();
    env.init(&["--max-active", "3"]);
    // 01-11 unlocks beta. Skip alpha so one challenge (beta) is active.
    env.cmd("2027-01-12T10:00:00Z")
        .args(["skip", "alpha", "--yes"])
        .assert()
        .success();
    // Thursday 2027-01-14: pull kv-proto forward.
    env.cmd("2027-01-14T12:00:00Z")
        .args(["next", "--early", "--yes"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("kv-proto")
                .and(predicate::str::contains("Mon 2027-01-18 09:00")),
        );
    assert_eq!(
        unlocked_at(&env, "kv-proto").as_deref(),
        Some("2027-01-14T12:00:00Z")
    );
    // The 01-18 slot unlocks nothing; the release after it is 01-25.
    env.cmd("2027-01-19T10:00:00Z")
        .arg("status")
        .assert()
        .success();
    assert_eq!(
        slot_outcome(&env, "2027-01-18T09:00:00Z").as_deref(),
        Some("consumed_by_early")
    );
    assert_eq!(unlocked_at(&env, "kv-persist"), None);
    env.cmd("2027-01-25T09:30:00Z")
        .arg("status")
        .assert()
        .success();
    assert_eq!(
        unlocked_at(&env, "kv-persist").as_deref(),
        Some("2027-01-25T09:00:00Z")
    );
}

#[test]
fn early_unlock_refused_at_the_limit() {
    let env = Env::new();
    env.init(&[]);
    // After 01-11 both alpha and beta are active (max_active = 2).
    env.cmd("2027-01-12T10:00:00Z")
        .args(["next", "--early", "--yes"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("complete or skip"));
    assert_eq!(unlocked_at(&env, "kv-proto"), None);
}

#[test]
fn early_unlock_needs_confirmation_without_a_terminal() {
    let env = Env::new();
    env.init(&[]);
    env.cmd("2027-01-03T10:00:00Z")
        .args(["next", "--early"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("--yes"));
    assert_eq!(unlocked_at(&env, "beta"), None);
}

#[test]
fn two_week_vacation() {
    let env = Env::new();
    env.init(&["--max-active", "4"]);
    env.cmd("2027-01-16T10:00:00Z")
        .args(["pause", "--weeks", "2"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "paused until Sat 2027-01-30 10:00",
        ));
    env.cmd("2027-01-26T10:00:00Z")
        .arg("status")
        .assert()
        .success();
    assert_eq!(
        slot_outcome(&env, "2027-01-18T09:00:00Z").as_deref(),
        Some("paused")
    );
    assert_eq!(
        slot_outcome(&env, "2027-01-25T09:00:00Z").as_deref(),
        Some("paused")
    );
    assert_eq!(unlocked_at(&env, "kv-proto"), None);
    env.cmd("2027-02-01T09:05:00Z")
        .arg("status")
        .assert()
        .success();
    assert_eq!(
        unlocked_at(&env, "kv-proto").as_deref(),
        Some("2027-02-01T09:00:00Z")
    );
}

#[test]
fn pause_until_a_date_and_resume_early() {
    let env = Env::new();
    env.init(&["--max-active", "4"]);
    env.cmd("2027-01-12T10:00:00Z")
        .args(["pause", "--until", "2027-03-01"])
        .assert()
        .success();
    env.cmd("2027-01-12T11:00:00Z")
        .arg("next")
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "paused until Mon 2027-03-01 00:00",
        ));
    env.cmd("2027-01-20T10:00:00Z")
        .arg("resume")
        .assert()
        .success();
    assert_eq!(
        slot_outcome(&env, "2027-01-18T09:00:00Z").as_deref(),
        Some("paused")
    );
    env.cmd("2027-01-25T09:01:00Z")
        .arg("status")
        .assert()
        .success();
    assert_eq!(
        unlocked_at(&env, "kv-proto").as_deref(),
        Some("2027-01-25T09:00:00Z")
    );
    env.cmd("2027-01-25T10:00:00Z")
        .arg("resume")
        .assert()
        .code(1)
        .stderr(predicate::str::contains("not paused"));
}

#[test]
fn skip_frees_a_slot_and_fires_the_held_release() {
    let env = Env::new();
    env.init(&[]);
    // 01-11 unlocks beta (2 active); 01-18 is held at the limit.
    env.cmd("2027-01-19T10:00:00Z")
        .arg("status")
        .assert()
        .success();
    assert_eq!(
        slot_outcome(&env, "2027-01-18T09:00:00Z").as_deref(),
        Some("held")
    );
    env.cmd("2027-01-20T10:00:00Z")
        .args(["skip", "alpha", "--yes"])
        .assert()
        .success()
        .stderr(predicate::str::contains("unlocked: Build kv-proto"));
    assert_eq!(
        unlocked_at(&env, "kv-proto").as_deref(),
        Some("2027-01-20T10:00:00Z")
    );
    assert_eq!(env.active_ids("2027-01-20T10:00:00Z"), ["beta", "kv-proto"]);
}

#[test]
fn skipping_an_arc_part_warns_and_asks() {
    let env = Env::new();
    env.init(&["--max-active", "4"]);
    let t = "2027-01-19T10:00:00Z";
    env.cmd(t)
        .args(["skip", "kv-proto"])
        .assert()
        .code(1)
        .stderr(
            predicate::str::contains("later `kv` parts build on this project")
                .and(predicate::str::contains("--yes")),
        );
    assert!(env.events_of("challenge_skipped").is_empty());
    env.cmd(t)
        .args(["skip", "kv-proto", "--yes"])
        .assert()
        .success();
    assert_eq!(env.events_of("challenge_skipped").len(), 1);
}

#[test]
fn skip_without_an_id_needs_a_single_active_challenge() {
    let env = Env::new();
    env.init(&[]);
    env.cmd("2027-01-12T10:00:00Z")
        .args(["skip", "--yes"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("alpha").and(predicate::str::contains("beta")));
}

#[test]
fn unskip_respects_the_limit() {
    let env = Env::new();
    env.init(&[]);
    env.cmd("2027-01-03T10:00:00Z")
        .args(["skip", "alpha", "--yes"])
        .assert()
        .success();
    // 01-11 unlocks beta, 01-18 kv-proto: two active again.
    env.cmd("2027-01-19T10:00:00Z")
        .args(["unskip", "alpha"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("max_active = 2"));
    env.cmd("2027-01-19T10:00:00Z")
        .args(["skip", "beta", "--yes"])
        .assert()
        .success();
    env.cmd("2027-01-19T10:00:00Z")
        .args(["unskip", "alpha"])
        .assert()
        .success();
}

#[test]
fn bonus_challenge_counts_toward_the_limit() {
    let env = Env::new();
    env.init(&[]);
    env.cmd("2027-01-03T10:00:00Z")
        .args(["next", "--bonus", "gamma"])
        .assert()
        .code(1)
        .stderr(predicate::str::contains("gamma"));
}

#[test]
fn machine_off_for_three_weeks() {
    let env = Env::new();
    env.init(&[]);
    // One active (alpha); three slots pass with no command: 01-11, 01-18, 01-25.
    env.cmd("2027-01-26T10:00:00Z")
        .arg("status")
        .assert()
        .success();
    assert_eq!(
        slot_outcome(&env, "2027-01-11T09:00:00Z").as_deref(),
        Some("unlocked")
    );
    assert_eq!(
        slot_outcome(&env, "2027-01-18T09:00:00Z").as_deref(),
        Some("held")
    );
    assert_eq!(
        slot_outcome(&env, "2027-01-25T09:00:00Z").as_deref(),
        Some("forfeited")
    );
    // Running again processes nothing new.
    let n = env.log().len();
    env.cmd("2027-01-26T11:00:00Z")
        .arg("status")
        .assert()
        .success();
    assert_eq!(env.log().len(), n);
}
