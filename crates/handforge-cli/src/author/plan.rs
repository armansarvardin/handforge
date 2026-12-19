//! `handforge author plan`: which planned challenges the content pipeline
//! writes next (design D20). The decision itself is
//! [`handforge_content::pipeline::plan`]; this reads the files and prints it.

use std::process::ExitCode;

use anyhow::{Context, Result};
use handforge_content::load::load_track;
use handforge_content::pipeline::{CatalogEntry, Plan, Stop, Trigger, parse_config, plan};
use handforge_harness::SUPPORTED_HARNESS_KINDS;
use jiff::civil::Date;
use jiff::tz::TimeZone;

use crate::cli::PlanArgs;
use crate::exit::{refused, usage};

pub fn run(args: PlanArgs) -> Result<ExitCode> {
    let text = std::fs::read_to_string(&args.config)
        .with_context(|| format!("cannot read {}", args.config.display()))
        .map_err(|e| refused(format!("{e:#}")))?;
    let config =
        parse_config(&text).map_err(|e| refused(format!("{}: {e}", args.config.display())))?;

    let today = match &args.today {
        Some(s) => s.parse::<Date>().map_err(|_| {
            usage(format!(
                "--today must be a date such as 2027-01-04, found `{s}`"
            ))
        })?,
        None => crate::clock::now()?.to_zoned_datetime(TimeZone::UTC).date(),
    };
    let trigger = if args.manual || args.id.is_some() || args.count.is_some() {
        Trigger::Manual {
            id: args.id.clone(),
            count: args.count,
        }
    } else {
        Trigger::Schedule
    };

    let root = args
        .config
        .parent()
        .map(|p| p.join(&config.track))
        .unwrap_or_else(|| config.track.clone().into());
    let loaded = load_track(&root);
    if !loaded.is_usable() {
        return Err(refused(format!(
            "the track at {} does not load; run `handforge author lint {}` first",
            root.display(),
            root.display()
        )));
    }
    let catalog: Vec<CatalogEntry> = loaded
        .ordered()
        .into_iter()
        .map(|(c, _)| CatalogEntry {
            id: c.manifest.id.clone(),
            title: c.manifest.title.clone(),
            status: c.manifest.status,
            harness: c.manifest.harness.clone(),
        })
        .collect();

    let p = plan(&config, &catalog, today, SUPPORTED_HARNESS_KINDS, &trigger)
        .map_err(|e| refused(e.to_string()))?;

    if args.json {
        let doc = serde_json::json!({
            "today": today.to_string(),
            "track": config.track,
            "enabled": config.enabled,
            "plan": p,
            "config": {
                "model": config.model,
                "review_model": config.review_model,
                "effort": config.effort,
                "max_attempts": config.max_attempts,
                "max_turns": config.max_turns,
                "max_cost_usd": config.max_cost_usd,
            },
            "capabilities": SUPPORTED_HARNESS_KINDS,
        });
        println!("{}", serde_json::to_string_pretty(&doc)?);
    } else {
        print_text(&p, &config.schedule_start, today);
    }
    Ok(ExitCode::SUCCESS)
}

fn print_text(p: &Plan, start: &Date, today: Date) {
    if p.skipped == Some("disabled") {
        println!(
            "the pipeline is disabled (`enabled = false` in pipeline.toml); a scheduled run writes nothing"
        );
        return;
    }
    if p.week == 0 {
        println!(
            "{today}: the schedule starts on {start}; target {} ready challenges, {} ready",
            p.target, p.ready
        );
    } else {
        println!(
            "{today}: week {} of the schedule (started {start}); target {} ready challenges, {} ready",
            p.week, p.target, p.ready
        );
    }
    if p.challenges.is_empty() {
        println!("plan: nothing to write");
    } else {
        let list: Vec<String> = p
            .challenges
            .iter()
            .map(|c| format!("{} (week {})", c.id, c.week))
            .collect();
        println!("plan ({}): {}", p.trigger, list.join(", "));
    }
    match &p.stop {
        Some(Stop::Harness {
            id, week, missing, ..
        }) => println!(
            "stopped at `{id}` (week {week}): this handforge can't run the harness kind{} {} yet",
            if missing.len() == 1 { "" } else { "s" },
            missing
                .iter()
                .map(|k| format!("`{k}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Some(Stop::Draft { id, week }) => {
            println!("stopped at `{id}` (week {week}): it is a draft being written by hand")
        }
        None => {}
    }
}
