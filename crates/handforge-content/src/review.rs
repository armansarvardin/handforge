//! Review gating: before a challenge is completed only the questions of
//! `review.md` are shown; the `**Answer**` paragraphs stay hidden.

/// The note shown in place of the answers before completion.
pub const ANSWERS_LOCKED_NOTE: &str =
    "> [!NOTE]\n> The model answers unlock when you complete the challenge (`handforge complete`).";

/// `review.md` without its answers. Inside each `### Q<n>` section, everything
/// from the paragraph that starts with `**Answer` up to the next heading of
/// level 1 to 3 is removed. Text outside question sections, and the questions
/// themselves (including their code blocks), are kept. A note that the answers
/// unlock on completion is inserted after the title.
pub fn questions_only(markdown: &str) -> String {
    let mut out: Vec<&str> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut in_question = false;
    let mut hiding = false;
    let mut noted = false;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if let Some((ch, len)) = fence {
            if is_fence_close(trimmed, ch, len) {
                fence = None;
            }
            if !hiding {
                out.push(line);
            }
            continue;
        }
        if let Some(open) = fence_open(trimmed) {
            fence = Some(open);
            if !hiding {
                out.push(line);
            }
            continue;
        }
        if let Some(level) = heading_level(trimmed) {
            if level <= 3 {
                hiding = false;
                in_question = level == 3 && is_question_heading(trimmed);
            }
            if !hiding {
                out.push(line);
            }
            if level == 1 && !noted {
                out.push("");
                out.push(ANSWERS_LOCKED_NOTE);
                noted = true;
            }
            continue;
        }
        if in_question && !hiding && starts_answer(trimmed) {
            hiding = true;
            continue;
        }
        if !hiding {
            out.push(line);
        }
    }
    let mut text = String::new();
    if !noted {
        text.push_str(ANSWERS_LOCKED_NOTE);
        text.push_str("\n\n");
    }
    let mut blank = false;
    for line in out {
        let is_blank = line.trim().is_empty();
        if is_blank && blank {
            continue;
        }
        blank = is_blank;
        text.push_str(line);
        text.push('\n');
    }
    while text.ends_with("\n\n") {
        text.pop();
    }
    text
}

/// One review question with its model answer, for `handforge quiz`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewQuestion {
    /// The number in the `### Q<n>` heading.
    pub number: u32,
    /// The heading title (after `Q<n>:`) followed by the text before the
    /// answer, trimmed.
    pub question: String,
    /// The `**Answer**` paragraph (without the marker) up to the next heading
    /// of level 1 to 3, trimmed. Empty if the question has no answer.
    pub answer: String,
}

/// The `### Q<n>` questions of `review.md` in document order. Headings inside
/// code fences are ignored.
pub fn questions(markdown: &str) -> Vec<ReviewQuestion> {
    struct Open<'a> {
        number: u32,
        title: String,
        question: Vec<&'a str>,
        answer: Vec<&'a str>,
        in_answer: bool,
    }
    fn finish(open: Option<Open<'_>>, out: &mut Vec<ReviewQuestion>) {
        if let Some(o) = open {
            let body = o.question.join("\n");
            let question = [o.title.as_str(), body.trim()]
                .iter()
                .filter(|p| !p.is_empty())
                .copied()
                .collect::<Vec<_>>()
                .join("\n\n");
            out.push(ReviewQuestion {
                number: o.number,
                question,
                answer: o.answer.join("\n").trim().to_string(),
            });
        }
    }
    let mut out = Vec::new();
    let mut open: Option<Open<'_>> = None;
    let mut fence: Option<(char, usize)> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        let in_code = if let Some((ch, len)) = fence {
            if is_fence_close(trimmed, ch, len) {
                fence = None;
            }
            true
        } else if let Some(f) = fence_open(trimmed) {
            fence = Some(f);
            true
        } else {
            false
        };
        if !in_code
            && let Some(level) = heading_level(trimmed)
            && level <= 3
        {
            finish(open.take(), &mut out);
            if level == 3 && is_question_heading(trimmed) {
                let rest = trimmed.trim_start_matches('#').trim_start()[1..].to_string();
                let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
                let title = rest[digits.len()..]
                    .trim_start_matches([':', '.', ')', ' ', '\t', '-', '—'])
                    .trim()
                    .to_string();
                open = Some(Open {
                    number: digits.parse().unwrap_or(0),
                    title,
                    question: vec![],
                    answer: vec![],
                    in_answer: false,
                });
            }
            continue;
        }
        let Some(o) = open.as_mut() else { continue };
        if !in_code && !o.in_answer && starts_answer(trimmed) {
            o.in_answer = true;
            o.answer.push(strip_answer_marker(trimmed));
            continue;
        }
        if o.in_answer {
            o.answer.push(line);
        } else {
            o.question.push(line);
        }
    }
    finish(open, &mut out);
    out
}

/// `**Answer:** text` → `text`; `**Answer**` → ``.
fn strip_answer_marker(line: &str) -> &str {
    let marker = &line[..2];
    match line[2..].find(marker) {
        Some(i) => line[2 + i + 2..].trim_start_matches(':').trim_start(),
        None => line,
    }
}

fn heading_level(line: &str) -> Option<usize> {
    let hashes = line.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with([' ', '\t']) {
        Some(hashes)
    } else {
        None
    }
}

fn is_question_heading(line: &str) -> bool {
    let rest = line.trim_start_matches('#').trim_start();
    rest.strip_prefix('Q')
        .is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))
}

fn starts_answer(line: &str) -> bool {
    line.starts_with("**Answer") || line.starts_with("__Answer")
}

fn fence_open(line: &str) -> Option<(char, usize)> {
    let ch = line.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let len = line.chars().take_while(|&c| c == ch).count();
    (len >= 3).then_some((ch, len))
}

fn is_fence_close(line: &str, ch: char, len: usize) -> bool {
    let n = line.chars().take_while(|&c| c == ch).count();
    n >= len && line[n..].trim().is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    const REVIEW: &str = "# Review\n\nIntro text.\n\n### Q1: First question?\n\nSome context.\n\n```rust\nfn f() -> u32 { todo!() }\n```\n\n**Answer:** first answer.\n\nMore of the answer.\n\n```text\n### Q9 not a heading\n```\n\n### Q2\n\nSecond question?\n\n**Answer**\n\nsecond answer\n\n## Afterword\n\nKept.\n";

    #[test]
    fn hides_answers_and_keeps_questions() {
        let out = questions_only(REVIEW);
        assert!(out.contains("First question?"));
        assert!(out.contains("Some context."));
        assert!(out.contains("fn f() -> u32"));
        assert!(out.contains("Second question?"));
        assert!(out.contains("## Afterword\n\nKept."));
        assert!(out.contains("unlock when you complete"));
        for hidden in ["first answer", "More of the answer", "Q9", "second answer"] {
            assert!(!out.contains(hidden), "{hidden} leaked:\n{out}");
        }
        assert!(!out.contains("**Answer"));
    }

    #[test]
    fn note_follows_the_title() {
        let out = questions_only(REVIEW);
        assert!(out.starts_with("# Review\n\n> [!NOTE]\n"), "{out}");
        let untitled = questions_only("### Q1\n\nWhy?\n\n**Answer:** because.\n");
        assert!(untitled.starts_with("> [!NOTE]"));
        assert!(!untitled.contains("because"));
    }

    #[test]
    fn questions_with_answers() {
        let qs = questions(REVIEW);
        assert_eq!(qs.len(), 2);
        assert_eq!(qs[0].number, 1);
        assert!(
            qs[0]
                .question
                .starts_with("First question?\n\nSome context.")
        );
        assert!(qs[0].question.contains("fn f() -> u32"));
        assert!(
            qs[0]
                .answer
                .starts_with("first answer.\n\nMore of the answer.")
        );
        assert!(
            qs[0].answer.contains("### Q9 not a heading"),
            "fenced headings stay text"
        );
        assert_eq!(qs[1].number, 2);
        assert_eq!(qs[1].question, "Second question?");
        assert_eq!(qs[1].answer, "second answer");
        assert!(questions("# R\n\nno questions\n").is_empty());
    }

    #[test]
    fn answers_outside_questions_are_kept() {
        let out = questions_only("# R\n\n## Notes\n\n**Answer** this is not a question.\n");
        assert!(out.contains("not a question"));
    }
}
