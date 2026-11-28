//! The agent skill's parity fixture (skills/fall-rush-agent, W8). Plays whole matches through the gateway's own
//! preview path: `Sim::new_match`, per beat the text intents through `intents::parse` (the `/v1/act` parser, against
//! the gate World), `Sim::gate`, `Sim::set_records`, `Sim::run_beat`. It records, per beat, the texts sent, the
//! parser's refusals, the records applied and the World hash, and compares them with the committed fixture the
//! skill's JS harness is tested against (skills/fall-rush-agent/test/parity.test.mjs).
//!
//! Regenerate after a rush-core or intent change: `SKILL_FIXTURE_WRITE=1 cargo test --test skill_fixture`.
use arena_gateway::intents::{self, ArgKind};
use arena_gateway::sim::{MapSet, MatchSetup, Sim};
use rush_core::world::MAX_PLAYERS;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn id(s: usize) -> String {
    format!("seat-{s}")
}

/// A deterministic text schedule: mostly legal intents of the round, sometimes another round's intent or a bad arg
/// (refused by the parser, so the seat plays AUTO), rival targets that may be out.
fn pick(sim: &Sim, beat: u32, slot: usize, salt: usize) -> (String, Option<String>) {
    let legal = intents::legal(&sim.w);
    let (b, s) = (beat as usize, slot);
    let k = (b * 7 + s * 5 + salt) % (legal.len() + 2);
    if k == legal.len() {
        let other = if sim.w.round.mode == rush_core::mapblob::mode::FINAL { "all_in" } else { "hunt" };
        return (other.into(), Some(id((s + 1) % MAX_PLAYERS)));
    }
    if k == legal.len() + 1 {
        return match legal.iter().find(|l| l.arg_kind != ArgKind::None) {
            Some(l) if l.arg_kind == ArgKind::Rival => (l.name.into(), Some("nobody".into())),
            Some(l) => (l.name.into(), Some("sideways".into())),
            None => ("no_such_intent".into(), None),
        };
    }
    let l = &legal[k];
    let words: &[&str] = match l.arg_kind {
        ArgKind::Region => &intents::REGIONS,
        ArgKind::Route => &intents::ROUTES,
        ArgKind::Side => &intents::SIDES,
        ArgKind::Shelf => &intents::SHELVES,
        ArgKind::Star => &intents::STARS,
        _ => &[],
    };
    let arg = match l.arg_kind {
        ArgKind::None => ((b + s) % 5 == 0).then(|| "ignored".to_string()),
        ArgKind::Rival => Some(id((s + 1 + b) % MAX_PLAYERS)),
        _ => Some(words[(b + s) % words.len()].to_string()),
    };
    (l.name.into(), arg)
}

fn play(seed_byte: u8, agent_mask: u16, final_alive: Option<u16>) -> Value {
    let maps = Arc::new(MapSet::load(&root().join("maps")).unwrap());
    let mut seed = [0u8; 32];
    seed[0] = seed_byte;
    seed[31] = 0xA5;
    let mut sim = Sim::new_match(maps, MatchSetup { seed, agent_mask, final_alive });
    let mut beats = Vec::new();
    let mut beat = 0u32;
    while !sim.done() && beat < 1000 {
        let live = sim.live_mask(agent_mask);
        let mode = arena_gateway::frames::mode_name(sim.w.round.mode);
        let alive: Vec<usize> = (0..MAX_PLAYERS).filter(|&s| sim.w.dir.alive >> s & 1 == 1).collect();
        let mut revealed = [None; MAX_PLAYERS];
        let mut sent = Vec::new();
        let mut refused = serde_json::Map::new();
        for (s, r) in revealed.iter_mut().enumerate() {
            if live >> s & 1 == 0 {
                continue;
            }
            let (name, arg) = pick(&sim, beat, s, seed_byte as usize);
            let alive_ids: Vec<String> = alive.iter().filter(|&&x| x != s).map(|&x| id(x)).collect();
            let rival = |t: &str| t.strip_prefix("seat-").and_then(|n| n.parse::<usize>().ok()).filter(|&n| n < MAX_PLAYERS);
            match intents::parse(&sim.w, s, &name, arg.as_deref(), rival, &alive_ids) {
                Ok(i) => *r = Some(i),
                Err(e) => {
                    refused.insert(s.to_string(), e.into());
                }
            }
            sent.push(json!([s, name, arg]));
        }
        let (cur, auto) = sim.gate(agent_mask, &revealed);
        sim.set_records(cur);
        let start = sim.w.tick;
        let ticks = sim.run_beat(|_, _| {});
        let rec: Vec<u8> = cur.iter().flatten().copied().collect();
        beats.push(json!({"beat": beat, "mode": mode, "start_tick": start, "ticks": ticks, "live": live, "auto": auto, "sent": sent,
            "refused": refused, "records": hex::encode(rec), "hash": format!("{:016x}", sim.hash())}));
        beat += 1;
    }
    let w = &sim.w;
    json!({"v": 1, "what": "gateway preview (Sim + intents::parse), services/arena-gateway/tests/skill_fixture.rs",
        "core_version": rush_core::VERSION, "seed": hex::encode(seed), "agent_mask": agent_mask, "final_alive": final_alive,
        "ids": "seat-<slot>", "beats": beats,
        "end": {"tick": w.tick, "done": sim.done(), "champion": w.dir.champion, "alive": w.dir.alive, "elim": w.dir.elim.to_vec(), "hash": format!("{:016x}", sim.hash())}})
}

fn check(name: &str, v: Value) {
    let p = root().join("skills/fall-rush-agent/test/fixtures").join(name);
    let text = serde_json::to_string(&v).unwrap() + "\n";
    if std::env::var("SKILL_FIXTURE_WRITE").as_deref() == Ok("1") {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, &text).unwrap();
        return;
    }
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    assert!(old == text, "{} differs from the gateway preview; regenerate with SKILL_FIXTURE_WRITE=1 cargo test --test skill_fixture", p.display());
}

#[test]
fn skill_fixture_full_match() {
    let v = play(7, 0xFFF, None);
    assert_eq!(v["end"]["done"], true, "the match reached DONE");
    check("preview-full-seed7.json", v);
}

#[test]
fn skill_fixture_final_only() {
    // rounds: final_only (arena.rs `create`): the first three agent seats meet in the Final; agent_mask = those
    let alive = 0b0000_0000_0111;
    let v = play(11, alive, Some(alive));
    assert_eq!(v["end"]["done"], true, "the Final reached DONE");
    check("preview-final-seed11.json", v);
}

#[test]
fn serde_number_text_matches_the_skill_mirror() {
    // byte.rs `arg_text` prints a JSON number arg with `Number::to_string`; skills/fall-rush-agent/harness/intents.mjs
    // `serdeNumber` mirrors it (test/intents.test.mjs holds the same table). Left: what JSON.stringify sends.
    for (sent, text) in [
        ("5", "5"),
        ("-3", "-3"),
        ("0.5", "0.5"),
        ("1e+21", "1e+21"),
        ("1.5e-7", "1.5e-7"),
        ("100000000000000000000", "1e+20"),
        ("20000000000000000000", "2e+19"),
        ("12345678901234567000", "12345678901234567000"),
        ("10000000000000000", "10000000000000000"),
        ("0.000001", "1e-6"),
        ("0.000012", "0.000012"),
        ("1.5e+300", "1.5e+300"),
        ("123456789.125", "123456789.125"),
    ] {
        let v: Value = serde_json::from_str(sent).unwrap();
        assert_eq!(v.as_number().unwrap().to_string(), text, "{sent}");
    }
}
