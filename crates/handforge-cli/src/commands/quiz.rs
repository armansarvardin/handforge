//! `handforge quiz [--limit N]`: spaced repetition over the review questions
//! of completed challenges, in Leitner boxes of 1, 3, 7, 14, 30 and 90 days.
//! Answers are revealed on request and the learner grades their own recall.

use std::collections::BTreeMap;
use std::io::{BufRead, Write};
use std::process::ExitCode;

use anyhow::Result;
use handforge_content::review::{self, ReviewQuestion};
use handforge_core::events::EventKind;
use handforge_core::leitner::{Card, CardKey, Deck};
use handforge_core::progress::Progress;

use crate::cli::{Global, QuizArgs};
use crate::session::Session;

/// Review questions per completed challenge, from the installed content.
pub type Questions = BTreeMap<String, Vec<ReviewQuestion>>;

/// The review questions of every completed challenge that has any.
pub fn completed_questions(s: &Session, p: &Progress) -> Questions {
    p.challenges
        .iter()
        .filter(|c| c.completed.is_some())
        .filter_map(|c| {
            let text = s.content.get(&c.id)?.read("review.md")?;
            let qs = review::questions(&text);
            (!qs.is_empty()).then(|| (c.id.clone(), qs))
        })
        .collect()
}

/// The quiz deck and its questions. Cards are keyed by the question's
/// 1-based position in `review.md`.
pub fn deck(s: &Session, p: &Progress) -> (Deck, Questions) {
    let questions = completed_questions(s, p);
    let counts = questions
        .iter()
        .map(|(id, qs)| (id.clone(), qs.len() as u32))
        .collect();
    (Deck::from_progress(p, &counts), questions)
}

/// Prompts on stderr and reads one trimmed line; `None` at end of input.
fn read_line(prompt: &str) -> Result<Option<String>> {
    let mut err = std::io::stderr();
    write!(err, "{prompt}")?;
    err.flush()?;
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line)? == 0 {
        writeln!(err)?;
        return Ok(None);
    }
    Ok(Some(line.trim().to_string()))
}

fn describe_next(s: &Session, deck: &Deck) -> String {
    match deck.next_due(s.now) {
        Some(t) => format!("the next question is due {}", s.format_local(t)),
        None => "no question is scheduled".to_string(),
    }
}

pub fn run(g: &Global, a: QuizArgs) -> Result<ExitCode> {
    let mut s = Session::open(g)?;
    let p = s.progress();
    let (deck, questions) = deck(&s, &p);
    if deck.cards.is_empty() {
        println!(
            "no quiz questions yet: each challenge you complete adds the questions of its review"
        );
        return Ok(ExitCode::SUCCESS);
    }
    let due: Vec<(CardKey, Card)> = deck
        .due(s.now)
        .into_iter()
        .map(|(k, c)| (k.clone(), *c))
        .collect();
    if due.is_empty() {
        println!("no quiz questions are due; {}", describe_next(&s, &deck));
        return Ok(ExitCode::SUCCESS);
    }
    let total = due.len().min(a.limit.unwrap_or(usize::MAX));
    println!(
        "{} question{} due",
        due.len(),
        if due.len() == 1 { "" } else { "s" }
    );
    let mut graded = 0;
    for (i, ((id, pos), card)) in due.iter().take(total).enumerate() {
        let Some(q) = questions.get(id).and_then(|qs| qs.get(*pos as usize - 1)) else {
            continue;
        };
        println!();
        println!(
            "[{}/{total}] {} (`{id}`) · Q{} · {}-day box",
            i + 1,
            s.content.title(id),
            q.number,
            card.interval_days()
        );
        println!();
        println!("{}", q.question);
        println!();
        match read_line(
            "Recall your answer, then press Enter to see the model answer (q to stop): ",
        )? {
            Some(l) if l.eq_ignore_ascii_case("q") => break,
            Some(_) => {}
            None => break,
        }
        println!();
        if q.answer.is_empty() {
            println!("(this question has no model answer)");
        } else {
            println!("{}", q.answer);
        }
        println!();
        let remembered = loop {
            match read_line("Did you remember it? [y]es, [n]o or [q]uit: ")? {
                None => break None,
                Some(l) => match l.to_ascii_lowercase().as_str() {
                    "y" | "yes" => break Some(true),
                    "n" | "no" => break Some(false),
                    "q" | "quit" => break None,
                    _ => eprintln!("  answer y, n or q"),
                },
            }
        };
        let Some(remembered) = remembered else { break };
        let next = card.grade(remembered, s.now);
        s.append(vec![EventKind::QuizGraded {
            challenge: id.clone(),
            question: *pos,
            remembered,
        }])?;
        graded += 1;
        println!(
            "{} → {}-day box, due again {}",
            if remembered {
                "remembered"
            } else {
                "forgotten"
            },
            next.interval_days(),
            s.format_local(next.due)
        );
    }
    let p = s.progress();
    let (deck, _) = self::deck(&s, &p);
    let left = deck.due(s.now).len();
    println!();
    if left == 0 {
        println!(
            "graded {graded}; nothing else is due, {}",
            describe_next(&s, &deck)
        );
    } else {
        println!("graded {graded}; {left} still due (`handforge quiz` continues)");
    }
    Ok(ExitCode::SUCCESS)
}
