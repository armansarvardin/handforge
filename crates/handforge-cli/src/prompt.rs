//! Interactive prompts and confirmations.

use std::io::{BufRead, IsTerminal, Write};

use anyhow::Result;

use crate::exit::refused;

/// True when both stdin and stderr are terminals.
pub fn interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

/// Asks a question with a default; an empty answer takes the default.
pub fn ask(question: &str, default: &str) -> Result<String> {
    let mut err = std::io::stderr();
    write!(err, "{question} [{default}]: ")?;
    err.flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    let answer = line.trim();
    Ok(if answer.is_empty() {
        default.to_string()
    } else {
        answer.to_string()
    })
}

/// Asks until `parse` accepts the answer.
pub fn ask_valid<T>(
    question: &str,
    default: &str,
    parse: impl Fn(&str) -> Result<T, String>,
) -> Result<T> {
    loop {
        let a = ask(question, default)?;
        match parse(&a) {
            Ok(v) => return Ok(v),
            Err(e) => eprintln!("  {e}"),
        }
    }
}

/// Confirms an action. `--yes` confirms without asking; without a terminal the
/// action is refused with a hint to pass `--yes`.
pub fn confirm(question: &str, yes: bool) -> Result<bool> {
    if yes {
        return Ok(true);
    }
    if !interactive() {
        return Err(refused(format!("{question} Pass --yes to confirm.")));
    }
    let a = ask(&format!("{question} [y/N]"), "n")?;
    Ok(matches!(a.to_ascii_lowercase().as_str(), "y" | "yes"))
}
