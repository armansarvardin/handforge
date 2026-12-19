//! Command-line definitions.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

/// One hand-written systems challenge every week.
#[derive(Debug, Parser)]
#[command(name = "handforge", version, about, long_about = None, propagate_version = true)]
pub struct Cli {
    #[command(flatten)]
    pub global: Global,
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// Flags accepted by every command.
#[derive(Debug, Clone, Default, Args)]
pub struct Global {
    /// Use this workspace instead of discovering one.
    #[arg(long, global = true, value_name = "DIR")]
    pub workspace: Option<PathBuf>,
    /// Read content from this directory instead of the configured source.
    #[arg(long, global = true, value_name = "DIR", env = "HANDFORGE_CONTENT")]
    pub content: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create a workspace (or repair an existing one).
    Init(InitArgs),
    /// Show active challenges and the next release (the default command).
    Status(StatusArgs),
    /// Scaffold an unlocked challenge as its own git repository.
    Start(StartArgs),
    /// Unlock the next challenge early, or a bonus challenge.
    Next(NextArgs),
    /// Mark an active challenge as skipped.
    Skip(SkipArgs),
    /// Make a skipped challenge active again.
    Unskip(UnskipArgs),
    /// Pause weekly releases.
    Pause(PauseArgs),
    /// End a pause early.
    Resume,
    /// Install the newest compatible content release.
    Update(UpdateArgs),
    /// Read a challenge's brief, guide or review.
    Open(OpenArgs),
    /// Link, create or inspect a challenge's public solution repository.
    #[command(subcommand)]
    Repo(RepoCommand),
    /// Build your working tree and run the milestone checks.
    Check(CheckArgs),
    /// Run the challenge's benchmarks against your working tree.
    Bench(BenchArgs),
    /// Evaluate a pushed commit of the public repository from a clean checkout.
    Submit(SubmitArgs),
    /// Record a completion from the latest passing evaluation.
    Complete(CompleteArgs),
    /// Re-evaluate completed challenges at their recorded commits.
    Verify(VerifyArgs),
    /// Reveal the next hint for a milestone, after you confirm.
    Hint(HintArgs),
    /// Show the whole track by tier, with projected release dates.
    Roadmap(RoadmapArgs),
    /// Show completion, streak, hint, AI-use and coverage statistics.
    Stats(StatsArgs),
    /// Review the questions of completed challenges that are due.
    Quiz(QuizArgs),
    /// Print your full progress as versioned JSON (for backup or syncing).
    Export(ExportArgs),
    /// Process due releases and send notifications (run hourly by the timer).
    Tick,
    /// Install, inspect or test release notifications.
    #[command(subcommand)]
    Notify(NotifyCommand),
    /// Report a content problem as a spoiler-free GitHub issue.
    Report(ReportArgs),
    /// Install and check the AI guard files, and run the Claude Code hook.
    #[command(subcommand)]
    Guard(GuardCommand),
    /// Check the installation and the workspace.
    Doctor,
    /// Tools for curriculum authors.
    #[command(subcommand)]
    Author(AuthorCommand),
}

#[derive(Debug, Subcommand)]
pub enum NotifyCommand {
    /// Install and enable the systemd user timer that runs `handforge tick` hourly.
    Install,
    /// Disable the timer and remove its unit files.
    Uninstall,
    /// Show whether the timer is installed, its next run and the last tick.
    Status,
    /// Send a sample notification through every enabled channel.
    Test,
}

#[derive(Debug, Args)]
pub struct ReportArgs {
    /// `[ID] MESSAGE`: the challenge (default: the current or only active
    /// one) and what is wrong.
    #[arg(required = true, num_args = 1..=2, value_names = ["ID", "MESSAGE"])]
    pub args: Vec<String>,
    /// The milestone the problem is in.
    #[arg(long, value_name = "ID")]
    pub milestone: Option<String>,
    /// File the issue without asking.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct StatsArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct QuizArgs {
    /// Review at most this many questions.
    #[arg(long, value_name = "N")]
    pub limit: Option<usize>,
}

#[derive(Debug, Args)]
pub struct ExportArgs {
    /// Print JSON (the only export format).
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct InitArgs {
    /// Where to create the workspace (default: ~/handforge).
    pub path: Option<PathBuf>,
    /// Accept every default without prompting.
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// Your display name.
    #[arg(long)]
    pub name: Option<String>,
    /// Track id.
    #[arg(long)]
    pub track: Option<String>,
    /// IANA time zone, such as `Asia/Almaty`.
    #[arg(long)]
    pub timezone: Option<String>,
    /// Release weekday: mon, tue, wed, thu, fri, sat or sun.
    #[arg(long)]
    pub release_day: Option<String>,
    /// Release time, HH:MM.
    #[arg(long)]
    pub release_time: Option<String>,
    /// How many challenges may be active at once.
    #[arg(long)]
    pub max_active: Option<u32>,
    /// Document viewer: terminal, html or pdf.
    #[arg(long)]
    pub viewer: Option<String>,
    /// Default language: rust or typescript.
    #[arg(long)]
    pub language: Option<String>,
    /// AI guard level: tutor, strict or off.
    #[arg(long)]
    pub guard: Option<String>,
    /// Use a local content directory (stored as `content.source = "path"`).
    #[arg(long, value_name = "DIR")]
    pub content_path: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct StatusArgs {
    /// Print machine-readable JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct StartArgs {
    /// Challenge id (default: the oldest unlocked challenge not started yet).
    pub id: Option<String>,
    /// Language for the starter (default: `language` in handforge.toml).
    #[arg(long)]
    pub lang: Option<String>,
    /// Replace only the handforge-managed files in `docs/` of a started challenge.
    #[arg(long)]
    pub refresh_docs: bool,
    /// Link this existing public repository.
    #[arg(long, value_name = "URL", conflicts_with = "create_repo")]
    pub repo: Option<String>,
    /// The challenge's directory inside the `--repo` repository.
    #[arg(long, value_name = "DIR", requires = "repo")]
    pub path: Option<String>,
    /// Create a public GitHub repository with `gh` and link it.
    #[arg(long)]
    pub create_repo: bool,
    /// Do not ask for confirmation.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

#[derive(Debug, Subcommand)]
pub enum RepoCommand {
    /// Link an existing public repository to the current challenge.
    Link(RepoLinkArgs),
    /// Show the linked repositories.
    Status(RepoStatusArgs),
    /// Create a public GitHub repository with `gh` and link it.
    Create(RepoCreateArgs),
    /// Restore and commit the guard and notice files (`llms.txt`,
    /// `AGENTS.md`, …) of a challenge repository.
    Guard(RepoGuardArgs),
}

#[derive(Debug, Args)]
pub struct RepoLinkArgs {
    /// Repository URL (HTTPS or SSH; SSH is converted to HTTPS).
    pub url: String,
    /// The challenge's directory inside the repository (default: its root).
    #[arg(long, value_name = "DIR")]
    pub path: Option<String>,
    /// Challenge id (default: the current directory's challenge).
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
}

#[derive(Debug, Args)]
pub struct RepoStatusArgs {
    /// Challenge id (default: the current directory's challenge, else all).
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
    /// Also check that each repository can be fetched anonymously.
    #[arg(long)]
    pub check: bool,
    /// Print machine-readable JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct RepoCreateArgs {
    /// Challenge id (default: the current directory's challenge).
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
    /// Do not ask for confirmation.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct RepoGuardArgs {
    /// Challenge id (default: the current directory's challenge).
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
}

#[derive(Debug, Args)]
pub struct NextArgs {
    /// Unlock the next challenge now, using up the next release slot.
    #[arg(long, conflicts_with = "bonus")]
    pub early: bool,
    /// Unlock a bonus challenge (one inserted before your position in the track).
    #[arg(long, value_name = "ID")]
    pub bonus: Option<String>,
    /// Do not ask for confirmation.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct SkipArgs {
    /// Challenge id (default: the only active challenge).
    pub id: Option<String>,
    /// Do not ask for confirmation.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct UnskipArgs {
    pub id: String,
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
    /// Make the previously installed content version active again.
    #[arg(long)]
    pub rollback: bool,
}

/// A challenge document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DocKind {
    Brief,
    Guide,
    Review,
}

impl DocKind {
    pub fn name(self) -> &'static str {
        match self {
            DocKind::Brief => "brief",
            DocKind::Guide => "guide",
            DocKind::Review => "review",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            DocKind::Brief => "Brief",
            DocKind::Guide => "Guide",
            DocKind::Review => "Review",
        }
    }
}

/// How `open` shows a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ViewerArg {
    /// Styled text in the terminal, through `$PAGER`.
    Terminal,
    /// A self-contained HTML page in the default browser.
    Html,
    /// The PDF in the default PDF viewer.
    Pdf,
    /// The Markdown source in `$VISUAL` or `$EDITOR`.
    Markdown,
}

#[derive(Debug, Args)]
pub struct OpenArgs {
    /// Which document (default: the brief).
    #[arg(value_enum)]
    pub doc: Option<DocKind>,
    /// Challenge id (default: the current directory's challenge, else the oldest active one).
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
    /// Viewer (default: `viewer` in handforge.toml).
    #[arg(long, value_enum)]
    pub viewer: Option<ViewerArg>,
}

#[derive(Debug, Args)]
pub struct HintArgs {
    /// Milestone id (default: the first milestone you have not passed).
    #[arg(long, value_name = "ID")]
    pub milestone: Option<String>,
    /// Challenge id (default: the current directory's challenge, else the oldest active one).
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
    /// Show the hints you have already revealed, without revealing a new one.
    #[arg(long)]
    pub list: bool,
    /// Do not ask for confirmation.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

#[derive(Debug, Args)]
pub struct CheckArgs {
    /// Run only this milestone.
    #[arg(long, value_name = "ID", conflicts_with = "all")]
    pub milestone: Option<String>,
    /// Run every milestone, including stretch ones.
    #[arg(long)]
    pub all: bool,
    /// Challenge id (default: the current directory's challenge).
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
    /// Print the results as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct BenchArgs {
    /// Run only this workload (repeatable).
    #[arg(long, value_name = "ID")]
    pub workload: Vec<String>,
    /// Challenge id (default: the current directory's challenge).
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
    /// Print the results as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct SubmitArgs {
    /// Challenge id (default: the current directory's challenge).
    pub id: Option<String>,
    /// The commit, branch or tag to evaluate (default: HEAD).
    #[arg(long = "ref", value_name = "REF")]
    pub r#ref: Option<String>,
    /// Push the current branch (and the `--ref` tag) to origin first.
    #[arg(long)]
    pub push: bool,
    /// Print the evaluation as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct CompleteArgs {
    /// Challenge id (default: the current directory's challenge, else the oldest active one).
    pub id: Option<String>,
    /// Your AI use: none, explanations-only or generated-code.
    #[arg(long, value_name = "USE")]
    pub ai_use: Option<String>,
    /// Confirm that you wrote every line of the solution by hand.
    #[arg(long)]
    pub hand_written: bool,
    /// Do not open the retrospective in your editor.
    #[arg(long)]
    pub no_retro: bool,
}

#[derive(Debug, Args)]
pub struct VerifyArgs {
    /// A completed challenge.
    #[arg(conflicts_with = "all")]
    pub id: Option<String>,
    /// Every completed challenge.
    #[arg(long)]
    pub all: bool,
}

#[derive(Debug, Args)]
pub struct RoadmapArgs {
    /// Print machine-readable JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct PauseArgs {
    /// Pause for this many weeks.
    #[arg(long, conflicts_with = "until")]
    pub weeks: Option<u32>,
    /// Pause until this date (YYYY-MM-DD, local time zone).
    #[arg(long, value_name = "DATE")]
    pub until: Option<String>,
}

#[derive(Debug, Subcommand)]
pub enum GuardCommand {
    /// Apply the configured guard level to the workspace and commit the files.
    Install,
    /// Check the guard files of the workspace and every challenge repository.
    Status(GuardStatusArgs),
    /// The Claude Code PreToolUse hook: reads a tool call on stdin and
    /// denies writes to challenge code.
    Hook,
}

#[derive(Debug, Args)]
pub struct GuardStatusArgs {
    /// Print machine-readable JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Subcommand)]
pub enum AuthorCommand {
    /// Lint a track (or one challenge directory) and report every finding.
    Lint(LintArgs),
    /// Scaffold a draft challenge with every required file and heading.
    New(NewArgs),
    /// Lint the content and build the release bundle and its index.
    Bundle(BundleArgs),
    /// Render the brief and guide PDFs of ready challenges with `typst`.
    Render(RenderArgs),
    /// List the check-harness kinds this handforge can run.
    Capabilities(JsonArgs),
    /// Compute which planned challenges the content pipeline writes next.
    Plan(PlanArgs),
    /// Run a challenge's core checks against its declared oracle.
    Oracle(OracleArgs),
    /// Render diagram sources (`.mmd`, `.dot`, `.typ`) to SVG.
    Diagrams(DiagramsArgs),
    /// Run the content pipeline's gates on an authoring change.
    Gate(GateArgs),
    /// Check a review verdict file against the schema and the rubric rules.
    VerifyReview(VerifyReviewArgs),
    /// Print the spoiler-free description of a content pipeline pull request.
    PrBody(PrBodyArgs),
}

#[derive(Debug, Args)]
pub struct VerifyReviewArgs {
    /// The verdict file (`verdict.json`).
    pub file: PathBuf,
    /// The challenge under review; the verdict must name it.
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct PrBodyArgs {
    /// The challenge id.
    #[arg(long, value_name = "ID")]
    pub challenge: String,
    /// The catalog title.
    #[arg(long)]
    pub title: Option<String>,
    /// The challenge's week in the track.
    #[arg(long)]
    pub week: Option<u64>,
    /// The content branch.
    #[arg(long)]
    pub branch: Option<String>,
    /// The `content-issue` issue a revision closes.
    #[arg(long, value_name = "N")]
    pub issue: Option<u64>,
    /// A one-line outcome, such as why the run stopped.
    #[arg(long)]
    pub outcome: Option<String>,
    /// `author gate --json` output.
    #[arg(long, value_name = "FILE")]
    pub gate: Option<PathBuf>,
    /// `author verify-review --json` output.
    #[arg(long, value_name = "FILE")]
    pub review: Option<PathBuf>,
    /// Usage records of the AI steps, one JSON object per line.
    #[arg(long, value_name = "FILE")]
    pub usage: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct OracleArgs {
    /// The challenge id. Omit it with `--ready`.
    #[arg(required_unless_present = "ready", conflicts_with = "ready")]
    pub id: Option<String>,
    /// Validate every ready challenge in the track (the release check).
    #[arg(long)]
    pub ready: bool,
    /// Track directory. Defaults like `author lint`.
    #[arg(long, value_name = "DIR")]
    pub track: Option<PathBuf>,
    /// The `handforge-reference` checkout (default: `$HANDFORGE_REFERENCE`,
    /// else `../handforge-reference` next to the repository).
    #[arg(long, value_name = "DIR")]
    pub reference: Option<PathBuf>,
    /// Print the full failure reports. They quote check content.
    #[arg(long)]
    pub details: bool,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct DiagramsArgs {
    /// Track directory or a challenge directory. Defaults like `author lint`.
    pub path: Option<PathBuf>,
    /// Render into a temporary directory to prove the sources compile,
    /// without touching the committed SVGs.
    #[arg(long)]
    pub check: bool,
}

#[derive(Debug, Args)]
pub struct GateArgs {
    /// Compare against the merge base with this ref.
    #[arg(long, value_name = "REF", default_value = "origin/main")]
    pub base: String,
    /// Include uncommitted and untracked changes, and skip gates whose tools
    /// are missing (for the authoring agent's own loop).
    #[arg(long)]
    pub local: bool,
    /// The change must write exactly this challenge.
    #[arg(long, value_name = "ID")]
    pub challenge: Option<String>,
    /// The `handforge-reference` checkout (default: `$HANDFORGE_REFERENCE`,
    /// else `../handforge-reference` next to the repository).
    #[arg(long, value_name = "DIR")]
    pub reference: Option<PathBuf>,
    /// After the summary, print the failing check reports. They quote check content.
    #[arg(long)]
    pub details: bool,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct PlanArgs {
    /// The pipeline configuration.
    #[arg(long, value_name = "FILE", default_value = "curriculum/pipeline.toml")]
    pub config: PathBuf,
    /// Plan a maintainer's manual run (ignores `enabled = false`).
    #[arg(long)]
    pub manual: bool,
    /// Manual run: write this challenge (it must be the next planned one).
    #[arg(long, value_name = "ID")]
    pub id: Option<String>,
    /// Manual run: write this many challenges, ignoring the target.
    #[arg(long, value_name = "N")]
    pub count: Option<u32>,
    /// Revision run: revise this ready challenge (needs `--issue`).
    #[arg(long, value_name = "ID", requires = "issue", conflicts_with_all = ["id", "count", "manual"])]
    pub revise: Option<String>,
    /// Revision run: the `content-issue` issue number it addresses.
    #[arg(long, value_name = "N", requires = "revise")]
    pub issue: Option<u64>,
    /// Plan as of this date (YYYY-MM-DD, UTC) instead of today.
    #[arg(long, value_name = "DATE")]
    pub today: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct JsonArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct RenderArgs {
    /// Track directory (containing track.toml) or a challenge directory.
    /// Defaults like `author lint`.
    pub path: Option<PathBuf>,
    /// Write the PDFs here (as `<id>/brief.pdf`, `<id>/guide.pdf`) instead of
    /// into each challenge directory.
    #[arg(long, value_name = "DIR")]
    pub out: Option<PathBuf>,
    /// Treat Typst warnings as errors.
    #[arg(long)]
    pub deny_warnings: bool,
}

#[derive(Debug, Args)]
pub struct BundleArgs {
    /// Content root: a directory of tracks, such as `curriculum` (the default).
    pub path: Option<PathBuf>,
    /// Content version, such as `0.2.0` (a leading `content-v` is accepted).
    #[arg(long, value_name = "VERSION")]
    pub content_version: String,
    /// Output directory.
    #[arg(long, default_value = "dist")]
    pub out: PathBuf,
}

#[derive(Debug, Args)]
pub struct LintArgs {
    /// Track directory (containing track.toml) or a challenge directory.
    /// Defaults to the current directory if it is a track, else curriculum/systems.
    pub path: Option<PathBuf>,
    /// Print findings as a JSON array on stdout.
    #[arg(long)]
    pub json: bool,
    /// Lint drafts as if they were ready.
    #[arg(long)]
    pub as_ready: bool,
}

#[derive(Debug, Args)]
pub struct NewArgs {
    /// Kebab-case challenge id, such as `http-server`.
    pub id: String,
    /// Track directory. Defaults like `author lint`.
    #[arg(long)]
    pub track: Option<PathBuf>,
}
