//! Challenge documents: rendering a brief or guide to PDF, and handing files
//! to the desktop (browser, PDF viewer) or the learner's editor.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};
use handforge_content::load::LoadedChallenge;
use handforge_content::markdown::Document;
use handforge_content::render::Source;
use handforge_content::render::typst::{self, TypstError, TypstMetadata};

use crate::exit::refused;

/// Environment variable that overrides the program used to open files in the
/// desktop (default `xdg-open`, or `open` on macOS). Tests set it.
pub const OPENER_ENV: &str = "HANDFORGE_OPENER";

/// Renders `<doc>.md` of a challenge (`brief` or `guide`) to a PDF at `out`.
/// Returns the warnings Typst printed, if any.
pub fn render_pdf(
    ch: &LoadedChallenge,
    doc: &str,
    title: &str,
    week: Option<u32>,
    out: &Path,
) -> Result<String, TypstError> {
    let text = std::fs::read_to_string(ch.dir.join(format!("{doc}.md")))?;
    let document = Document::parse(&text);
    let meta = TypstMetadata::from_manifest(&ch.manifest, week);
    let source = Source {
        name: doc,
        title,
        document: &document,
        base_dir: &ch.dir,
    };
    typst::render_pdf(&meta, &[source], out)
}

/// Splits a command such as `code --wait` into a program and its arguments.
fn split_command(cmd: &str) -> Option<(String, Vec<String>)> {
    let mut parts = cmd.split_whitespace().map(str::to_owned);
    let program = parts.next()?;
    Some((program, parts.collect()))
}

/// Opens a file with the desktop's default application. If no opener can be
/// started, the path is printed so the learner can open it themselves.
pub fn open_external(path: &Path) -> Result<()> {
    let opener = std::env::var(OPENER_ENV)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "open".to_string()
            } else {
                "xdg-open".to_string()
            }
        });
    let (program, args) = split_command(&opener).expect("non-empty opener");
    match Command::new(&program).args(&args).arg(path).status() {
        Ok(status) if status.success() => {
            println!("opened {}", path.display());
        }
        Ok(status) => {
            println!(
                "`{program}` could not open the file ({status}); open it yourself: {}",
                path.display()
            );
        }
        Err(e) => {
            println!(
                "cannot start `{program}` ({e}); open the file yourself: {}",
                path.display()
            );
        }
    }
    Ok(())
}

/// Opens a file in `$VISUAL` or `$EDITOR` (default `vi`) and waits for it.
pub fn open_in_editor(path: &Path) -> Result<()> {
    let editor = ["VISUAL", "EDITOR"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "vi".to_string());
    let (program, args) = split_command(&editor).expect("non-empty editor");
    let status = Command::new(&program)
        .args(&args)
        .arg(path)
        .status()
        .with_context(|| format!("cannot start the editor `{program}`; set $EDITOR"))?;
    if !status.success() {
        return Err(refused(format!(
            "the editor `{program}` exited with {status}"
        )));
    }
    Ok(())
}

/// Writes `text` to `path`, creating parent directories.
pub fn write_file(path: &Path, text: &str) -> Result<PathBuf> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, text).with_context(|| format!("cannot write {}", path.display()))?;
    Ok(path.to_path_buf())
}
