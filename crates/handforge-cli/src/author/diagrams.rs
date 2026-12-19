//! `handforge author diagrams`: render diagram sources in `diagrams/`
//! (`.mmd` with Mermaid CLI, `.dot` with Graphviz, `.typ` with Typst) to
//! the `.svg` next to them. `--check` renders into a temporary directory
//! instead, to prove every source compiles.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use anyhow::Result;
use handforge_content::load::{LoadedChallenge, load_track};

use crate::cli::DiagramsArgs;
use crate::exit::{FAILED, refused};

/// The Mermaid CLI command, for example `npx -y @mermaid-js/mermaid-cli`.
pub const MMDC_ENV: &str = "HANDFORGE_MMDC";

#[derive(Debug)]
pub enum DiagramError {
    /// The tool for this source isn't installed.
    NotInstalled {
        tool: &'static str,
        hint: &'static str,
    },
    Failed(String),
}

impl std::fmt::Display for DiagramError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiagramError::NotInstalled { tool, hint } => {
                write!(f, "{tool} is not installed ({hint})")
            }
            DiagramError::Failed(m) => f.write_str(m),
        }
    }
}

/// Diagram sources of a challenge, sorted.
pub fn sources(ch: &LoadedChallenge) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(ch.dir.join("diagrams")) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("mmd" | "dot" | "typ")
            )
        })
        .collect();
    v.sort();
    v
}

fn on_path(exe: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|d| d.join(exe))
        .find(|p| p.is_file())
}

fn command_for(source: &Path, out: &Path) -> Result<Command, DiagramError> {
    match source.extension().and_then(|e| e.to_str()) {
        Some("mmd") => {
            let words = match std::env::var(MMDC_ENV) {
                Ok(v) if !v.trim().is_empty() => shell_words::split(&v)
                    .map_err(|e| DiagramError::Failed(format!("{MMDC_ENV}: {e}")))?,
                _ => match on_path("mmdc") {
                    Some(p) => vec![p.display().to_string()],
                    None => {
                        return Err(DiagramError::NotInstalled {
                            tool: "Mermaid CLI (mmdc)",
                            hint: "npm install -g @mermaid-js/mermaid-cli, or set HANDFORGE_MMDC",
                        });
                    }
                },
            };
            let mut c = Command::new(&words[0]);
            c.args(&words[1..])
                .arg("-q")
                .arg("-i")
                .arg(source)
                .arg("-o")
                .arg(out);
            Ok(c)
        }
        Some("dot") => {
            let dot = on_path("dot").ok_or(DiagramError::NotInstalled {
                tool: "Graphviz (dot)",
                hint: "install the graphviz package",
            })?;
            let mut c = Command::new(dot);
            c.arg("-Tsvg").arg(source).arg("-o").arg(out);
            Ok(c)
        }
        Some("typ") => {
            let typst = handforge_content::render::typst::find_typst().ok_or(
                DiagramError::NotInstalled {
                    tool: "Typst",
                    hint: "see https://github.com/typst/typst#installation",
                },
            )?;
            let mut c = Command::new(typst);
            c.arg("compile")
                .arg("--format")
                .arg("svg")
                .arg(source)
                .arg(out);
            Ok(c)
        }
        _ => Err(DiagramError::Failed(format!(
            "{} is not a diagram source",
            source.display()
        ))),
    }
}

/// Renders one source to `out`.
pub fn render(source: &Path, out: &Path) -> Result<(), DiagramError> {
    let mut c = command_for(source, out)?;
    let output = c.output().map_err(|e| {
        DiagramError::Failed(format!(
            "cannot run the renderer for {}: {e}",
            source.display()
        ))
    })?;
    if !output.status.success() || !out.is_file() {
        let err = String::from_utf8_lossy(&output.stderr);
        let last = err
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("no output");
        return Err(DiagramError::Failed(format!(
            "{} did not render ({}): {last}",
            source.file_name().unwrap_or_default().to_string_lossy(),
            output.status
        )));
    }
    Ok(())
}

/// Renders every source of `ch` into `out_dir` (or next to the source).
/// Returns how many rendered and the errors.
pub fn render_challenge(
    ch: &LoadedChallenge,
    out_dir: Option<&Path>,
) -> (usize, Vec<(PathBuf, DiagramError)>) {
    let mut ok = 0;
    let mut errors = Vec::new();
    for src in sources(ch) {
        let out = match out_dir {
            Some(d) => d.join(format!(
                "{}-{}",
                ch.manifest.id,
                src.with_extension("svg")
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            )),
            None => src.with_extension("svg"),
        };
        match render(&src, &out) {
            Ok(()) => ok += 1,
            Err(e) => errors.push((src, e)),
        }
    }
    (ok, errors)
}

pub fn run(args: DiagramsArgs) -> Result<ExitCode> {
    let target = super::resolve_lint_target(args.path)?;
    let loaded = load_track(&target.root);
    if !loaded.is_usable() {
        return Err(refused(format!(
            "the track at {} does not load; run `handforge author lint`",
            target.root.display()
        )));
    }
    let tmp = tempfile::tempdir()?;
    let out_dir = args.check.then(|| tmp.path().to_path_buf());
    let (mut rendered, mut failed) = (0, 0);
    for ch in &loaded.challenges {
        if target.only.as_ref().is_some_and(|o| o != &ch.manifest.id) {
            continue;
        }
        let (ok, errors) = render_challenge(ch, out_dir.as_deref());
        rendered += ok;
        for (src, e) in errors {
            failed += 1;
            println!("{}: {e}", src.display());
        }
    }
    println!(
        "{} {rendered} diagram{}: {failed} failed",
        if args.check { "checked" } else { "rendered" },
        if rendered == 1 { "" } else { "s" }
    );
    Ok(if failed > 0 {
        ExitCode::from(FAILED)
    } else {
        ExitCode::SUCCESS
    })
}
