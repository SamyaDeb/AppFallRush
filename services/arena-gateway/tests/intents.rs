//! Text intents: names, tolerant args, readable errors, invalid → refused (the beat then plays AUTO).
use arena_gateway::intents::{legal, parse, render, ArgKind};
use arena_gateway::sim::{MapSet, MatchSetup, Sim};
use rush_core::bots::intent::{code, Intent};
use rush_core::mapblob::mode;
use std::sync::Arc;

fn race_world() -> Sim {
    let maps = Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap());
    let mut sim = Sim::new_match(maps, MatchSetup::full([1; 32], 0xFFF));
    while !sim.in_rush() {
        sim.run_beat(|_, _| {});
    }
    assert_eq!(sim.w.round.mode, mode::RACE);
    sim
}

fn ids() -> Vec<String> {
    (0..12).map(|s| format!("seat-{s}")).collect()
}
fn slot_of(id: &str) -> Option<usize> {
    id.strip_prefix("seat-").and_then(|x| x.parse().ok())
}

#[test]
fn parses_names_and_tolerates_empty_args() {
    let s = race_world();
    let w = &s.w;
    let ids = ids();
    for a in [None, Some(""), Some("  "), Some("{{arg}}")] {
        assert_eq!(parse(w, 0, "patient", a, slot_of, &ids), Ok(Intent::new(code::PATIENT, -1)), "{a:?}");
        assert_eq!(parse(w, 0, "auto", a, slot_of, &ids), Ok(Intent::AUTO));
    }
    assert_eq!(parse(w, 0, "take_route", Some("SAFE"), slot_of, &ids), Ok(Intent::new(code::TAKE_ROUTE, 1)));
    assert_eq!(parse(w, 0, "draft", Some("seat-4"), slot_of, &ids), Ok(Intent::new(code::DRAFT, 4)));
}

#[test]
fn refusals_are_readable_sentences() {
    let s = race_world();
    let w = &s.w;
    let ids = ids();
    let e = parse(w, 0, "hunt", Some("seat-1"), slot_of, &ids).unwrap_err();
    assert!(e.starts_with("hunt is not legal in this round; legal now: auto, take_route"), "{e}");
    let e = parse(w, 0, "draft", None, slot_of, &ids).unwrap_err();
    assert!(e.starts_with("draft needs a rival id; alive rivals: seat-0"), "{e}");
    assert!(parse(w, 3, "draft", Some("seat-3"), slot_of, &ids).is_err(), "self as rival");
    assert!(parse(w, 0, "draft", Some("nobody"), slot_of, &ids).is_err());
    let e = parse(w, 0, "take_route", Some("scenic"), slot_of, &ids).unwrap_err();
    assert_eq!(e, "take_route needs one of: fast, safe, left, right");
    let e = parse(w, 0, "teleport", None, slot_of, &ids).unwrap_err();
    assert!(e.starts_with("unknown intent \"teleport\""), "{e}");
}

#[test]
fn legal_list_and_render() {
    let s = race_world();
    let l = legal(&s.w);
    let names: Vec<_> = l.iter().map(|x| x.name).collect();
    assert_eq!(names, ["auto", "take_route", "draft", "block", "patient", "all_in"]);
    assert_eq!(l[1].arg_kind, ArgKind::Route);
    assert_eq!(l[2].arg_kind, ArgKind::Rival);
    let id = |s: usize| format!("seat-{s}");
    assert_eq!(render(Intent::new(code::DRAFT, 4), id), "draft seat-4");
    assert_eq!(render(Intent::new(code::GO_REGION, 1), id), "go_region NE");
    assert_eq!(render(Intent::AUTO, id), "auto");
}
