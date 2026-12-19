//! The default track catalog in `curriculum/systems` (design D19): it lints
//! clean, and its shape matches the catalog. Only structural fields are
//! checked here; no curriculum text is asserted.

use std::path::Path;

use handforge_content::lint::{HARNESS_KINDS, LintOptions, lint_loaded};
use handforge_content::load::{LoadedTrack, load_track};

fn catalog() -> LoadedTrack {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../curriculum/systems");
    load_track(&root)
}

#[test]
fn catalog_lints_without_errors() {
    let t = catalog();
    assert!(t.is_usable(), "{:?}", t.findings);
    let report = lint_loaded(&t, &LintOptions::default());
    assert_eq!(report.errors(), 0, "{:#?}", report.findings);
}

#[test]
fn catalog_has_52_weeks_in_five_tiers() {
    let t = catalog();
    let track = t.track.as_ref().unwrap();
    assert_eq!(track.id, "systems");
    let sizes: Vec<usize> = track.tiers.iter().map(|x| x.challenges.len()).collect();
    assert_eq!(sizes, [8, 12, 12, 10, 10]);
    assert_eq!(t.order().len(), 52);
    assert_eq!(t.challenges.len(), 52);
    let frontend = t
        .challenges
        .iter()
        .filter(|c| c.manifest.is_frontend())
        .count();
    assert_eq!(frontend, 4, "the frontend share is 4/52");
}

#[test]
fn catalog_declares_harness_kinds() {
    let t = catalog();
    for c in &t.challenges {
        assert!(
            !c.manifest.harness.is_empty(),
            "`{}` declares no harness",
            c.manifest.id
        );
        for h in &c.manifest.harness {
            assert!(
                HARNESS_KINDS.contains(&h.as_str()),
                "`{}`: {h}",
                c.manifest.id
            );
        }
    }
    let at = |week: usize| {
        let id = &t.order()[week - 1];
        t.get(id).unwrap().manifest.harness.clone()
    };
    assert!(at(12).contains(&"udp".to_string()));
    assert!(at(20).contains(&"browser".to_string()));
    assert!(at(43).contains(&"sim".to_string()));
}
