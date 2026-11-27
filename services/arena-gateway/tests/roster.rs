//! D-A1-1 seat fill: an all-agent roster by default; mixed rosters on request; labels; config validation.
use arena_gateway::config::{Config, SeatFill, DEFAULT_PERSONAS};
use arena_gateway::roster::{agent_mask, fill, Joined, Kind};

fn personas() -> Vec<String> {
    DEFAULT_PERSONAS.iter().map(|s| s.to_string()).collect()
}
fn byte(n: usize) -> Vec<Joined> {
    (0..n).map(|i| Joined { id: format!("byte-{i:03x}"), name: format!("Byte {i}"), kind: Kind::Byte }).collect()
}

#[test]
fn house_fill_makes_every_seat_an_agent() {
    for joined in 0..=12 {
        let s = fill(&byte(joined), SeatFill::House, 6, &personas());
        assert_eq!(s.len(), 12);
        assert_eq!(agent_mask(&s), 0xFFF, "{joined} joined");
        assert_eq!(s.iter().filter(|x| x.kind == Kind::Byte).count(), joined);
        let mut ids: Vec<_> = s.iter().map(|x| x.id.clone()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 12, "unique seat ids");
        assert!(s.iter().enumerate().all(|(i, x)| x.slot as usize == i));
    }
    let s = fill(&byte(1), SeatFill::House, 6, &personas());
    assert_eq!(s[1].id, "house-bolt");
    assert_eq!(s[6].id, "house-bolt-2");
    assert_eq!(s[6].name, "Bolt the Bully 2");
}

#[test]
fn mixed_fill_tops_up_to_min_agents_then_bots() {
    let s = fill(&byte(2), SeatFill::Mixed, 6, &personas());
    assert_eq!(agent_mask(&s), 0x3F);
    assert_eq!(s.iter().filter(|x| x.kind == Kind::House).count(), 4);
    assert!(s[6..].iter().all(|x| x.kind == Kind::Bot && x.id.starts_with("bot-")));
    // more joined than the minimum: nobody is turned away, no house fill
    let s = fill(&byte(8), SeatFill::Mixed, 6, &personas());
    assert_eq!(agent_mask(&s), 0xFF);
    assert_eq!(s.iter().filter(|x| x.kind == Kind::House).count(), 0);
}

#[test]
fn config_defaults_and_refusals() {
    let c = Config::default();
    assert_eq!(c.seat_fill, SeatFill::House);
    assert_eq!(c.beat_deadline.as_millis(), 10_000);
    assert!(c.min_agents >= 4);
    // from_env reads the process env: only refusals are checked here, one variable at a time
    std::env::set_var("ARENA_MIN_AGENTS", "3");
    let e = Config::from_env().unwrap_err();
    assert!(e.contains("ARENA_MIN_AGENTS") && e.contains("4..=12"), "{e}");
    std::env::set_var("ARENA_MIN_AGENTS", "4");
    std::env::set_var("ARENA_SEAT_FILL", "bots");
    assert!(Config::from_env().unwrap_err().contains("ARENA_SEAT_FILL"));
    std::env::set_var("ARENA_SEAT_FILL", "mixed");
    let c = Config::from_env().unwrap();
    assert_eq!((c.seat_fill, c.min_agents), (SeatFill::Mixed, 4));
    std::env::remove_var("ARENA_MIN_AGENTS");
    std::env::remove_var("ARENA_SEAT_FILL");
}
