//! Spaced repetition with Leitner boxes (1, 3, 7, 14, 30 and 90 days).

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

use crate::progress::Progress;

/// Box intervals in days. A miss sends a card back to the first box.
pub const INTERVALS_DAYS: [i64; 6] = [1, 3, 7, 14, 30, 90];

/// The scheduling state of one review question.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Card {
    /// Index into [`INTERVALS_DAYS`].
    pub box_index: usize,
    pub due: Timestamp,
}

impl Card {
    /// A new card enters the first box and is due one day after `added_at`.
    pub fn new(added_at: Timestamp) -> Card {
        Card {
            box_index: 0,
            due: add_days(added_at, INTERVALS_DAYS[0]),
        }
    }

    pub fn interval_days(&self) -> i64 {
        INTERVALS_DAYS[self.box_index]
    }

    /// Grades the card at `now`: remembered moves up one box, forgotten goes back to box 1.
    pub fn grade(self, remembered: bool, now: Timestamp) -> Card {
        let box_index = if remembered {
            (self.box_index + 1).min(INTERVALS_DAYS.len() - 1)
        } else {
            0
        };
        Card {
            box_index,
            due: add_days(now, INTERVALS_DAYS[box_index]),
        }
    }

    pub fn is_due(&self, now: Timestamp) -> bool {
        self.due <= now
    }
}

fn add_days(t: Timestamp, days: i64) -> Timestamp {
    t.checked_add(SignedDuration::from_hours(24 * days))
        .expect("in range")
}

/// Identifies a review question: challenge id and its 1-based question number.
pub type CardKey = (String, u32);

/// The quiz deck for every completed challenge.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Deck {
    pub cards: BTreeMap<CardKey, Card>,
}

impl Deck {
    /// Builds the deck from progress. `questions` gives the number of review
    /// questions per challenge in the installed content.
    pub fn from_progress(p: &Progress, questions: &BTreeMap<String, u32>) -> Deck {
        let mut cards = BTreeMap::new();
        for c in &p.challenges {
            let (Some(done), Some(n)) = (c.completed.as_ref(), questions.get(&c.id)) else {
                continue;
            };
            for q in 1..=*n {
                cards.insert((c.id.clone(), q), Card::new(done.at));
            }
        }
        for g in &p.quiz {
            if let Some(card) = cards.get_mut(&(g.challenge.clone(), g.question)) {
                *card = card.grade(g.remembered, g.at);
            }
        }
        Deck { cards }
    }

    /// Cards due at `now`, earliest first.
    pub fn due(&self, now: Timestamp) -> Vec<(&CardKey, &Card)> {
        let mut due: Vec<_> = self.cards.iter().filter(|(_, c)| c.is_due(now)).collect();
        due.sort_by_key(|(k, c)| (c.due, (*k).clone()));
        due
    }

    /// When the next card becomes due, if any card is scheduled after `now`.
    pub fn next_due(&self, now: Timestamp) -> Option<Timestamp> {
        self.cards
            .values()
            .filter(|c| !c.is_due(now))
            .map(|c| c.due)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ts(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    #[test]
    fn remembered_answer() {
        // Scenario: Remembered answer — the 3-day box moves to the 7-day box.
        let now = ts("2027-02-01T10:00:00Z");
        let card = Card {
            box_index: 1,
            due: now,
        };
        assert_eq!(card.interval_days(), 3);
        let next = card.grade(true, now);
        assert_eq!(next.interval_days(), 7);
        assert_eq!(next.due, ts("2027-02-08T10:00:00Z"));
    }

    #[test]
    fn forgotten_answer() {
        // Scenario: Forgotten answer — the 14-day box goes back to the 1-day box.
        let now = ts("2027-02-01T10:00:00Z");
        let card = Card {
            box_index: 3,
            due: now,
        };
        assert_eq!(card.interval_days(), 14);
        let next = card.grade(false, now);
        assert_eq!(next.interval_days(), 1);
        assert_eq!(next.due, ts("2027-02-02T10:00:00Z"));
    }

    #[test]
    fn top_box_stays_at_ninety_days() {
        let now = ts("2027-02-01T10:00:00Z");
        let card = Card {
            box_index: 5,
            due: now,
        };
        assert_eq!(card.grade(true, now).interval_days(), 90);
    }

    #[test]
    fn nothing_due() {
        // Scenario: Nothing due — the deck reports when the next question is due.
        let mut deck = Deck::default();
        deck.cards
            .insert(("gzip".into(), 1), Card::new(ts("2027-02-01T10:00:00Z")));
        let now = ts("2027-02-01T12:00:00Z");
        assert!(deck.due(now).is_empty());
        assert_eq!(deck.next_due(now), Some(ts("2027-02-02T10:00:00Z")));
        assert_eq!(deck.due(ts("2027-02-02T10:00:00Z")).len(), 1);
    }
}
