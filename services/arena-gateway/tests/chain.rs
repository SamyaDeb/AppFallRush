//! The ChainBridge contract against the mock of the gated program (program-gated.md v1.1 + v1.2-P, bridge-api v1.2): full League matches beat by
//! beat with a scripted intent log; preview = chain every beat; replay; P0 path; AUTO paths; the program's rules.
use arena_gateway::beat::{run_beat, BeatReport, Verify};
use arena_gateway::chain::mock::MockChain;
use arena_gateway::chain::{ChainBridge, ChainError, MatchKeys, MatchSpec};
use arena_gateway::commit::{commitment, SaltKey};
use arena_gateway::sim::{MapSet, MatchSetup, Sim};
use rush_core::bots::intent::{self, code, Intent};
use rush_core::world::MAX_PLAYERS;
use std::sync::Arc;

/// D-A1-1: every seat an agent (the Arena default; normal ladder 12 → 8, 5, 3, 1).
const AGENTS: u16 = 0xFFF;
/// A mixed roster (6 agents + 6 bots; League ladder 6 → 5, 4, 3, 1): still supported, not the default.
const MIXED: u16 = 0x3F;

fn maps() -> Arc<MapSet> {
    Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap())
}
fn seed32(seed: u64) -> [u8; 32] {
    let mut s = [0u8; 32];
    s[..8].copy_from_slice(&seed.to_le_bytes());
    s
}
fn spec(seed: u64) -> MatchSpec {
    spec_m(seed, AGENTS)
}
fn spec_m(seed: u64, agent_mask: u16) -> MatchSpec {
    MatchSpec { agent_mask, window_ms: 10_000, seed: Some(seed32(seed)), final_alive: None, ..Default::default() }
}

/// `rush-sim split-check --intents --agents n`'s schedule: at every RUSH beat start, `random_intent` for the agent
/// slots (0..n) from `Rng(seed ^ 0x5911_7000)` on the gate World.
struct Script(rush_core::vectors::Rng, u16);
impl Script {
    fn new(seed: u64, agent_mask: u16) -> Script {
        Script(rush_core::vectors::Rng(seed ^ 0x5911_7000), agent_mask)
    }
    fn next(&mut self, sim: &Sim) -> [Option<Intent>; MAX_PLAYERS] {
        let mut c = [None; MAX_PLAYERS];
        if sim.in_rush() {
            for (s, x) in c.iter_mut().enumerate() {
                if self.1 >> s & 1 == 1 {
                    *x = Some(intent::random_intent(&sim.w, s, &mut self.0));
                }
            }
        }
        c
    }
}

struct Played {
    m: MatchKeys,
    beats: Vec<BeatReport>,
    sim: Sim,
}

async fn play(seed: u64, chain: &MockChain) -> Played {
    play_with(seed, AGENTS, chain, |_| {}).await
}

async fn play_with(seed: u64, agents: u16, chain: &MockChain, mut on_tick: impl FnMut(&Sim)) -> Played {
    let key = SaltKey::for_tests(3);
    let m = chain.create_match(&spec_m(seed, agents)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(seed), agents));
    let mut script = Script::new(seed, agents);
    let mut beats = Vec::new();
    let (mut beat, mut elig) = (0, agents);
    while !sim.done() {
        let chosen = script.next(&sim);
        let r = run_beat(chain, &m, &key, &mut sim, agents, elig, beat, &chosen, |s, _| on_tick(s)).await.unwrap();
        elig = r.next_elig;
        beats.push(r);
        beat += 1;
    }
    Played { m, beats, sim }
}

/// An independent copy of `rush-sim split-check --intents` (crates/rush-sim/src/qa.rs `split_check_intents`, its
/// chain world `d`: whole match, `step_slice(6000)`, intents re-drawn at each RUSH `beat_boundary`), with none of the
/// gateway's code. Returns the World at the tick the director reaches DONE: (champion, tick, hash, targets).
fn split_check_reference(seed: u64, agents: u16) -> (u8, u32, u64, [u8; 4]) {
    use arena_gateway::sim::Sha;
    use rush_core::bots::intent::BeatMark;
    use rush_core::collide::Scene;
    use rush_core::mapblob::MapView;
    use rush_core::rules::{self, director};
    use rush_core::world::{self, StepEvents, World};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps");
    let mut maps: Vec<(u8, Vec<u8>)> = Vec::new();
    let mut lobby = Vec::new();
    for e in std::fs::read_dir(&dir).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x == "mapblob") {
            let b = std::fs::read(e.path()).unwrap();
            let v = MapView::new(&b).unwrap();
            if v.mode() as u8 == rush_core::mapblob::mode::LOBBY {
                lobby = b.clone();
            }
            maps.push((v.map_id(), b));
        }
    }
    let lm = MapView::new(&lobby).unwrap();
    let mut h = Sha;
    let ids: Vec<String> = (0..12).map(|s| format!("bot:{s}")).collect();
    let e: Vec<rush_core::transcript::RosterEntry> = (0..12).map(|s| rush_core::transcript::RosterEntry { bot: true, user_id: ids[s].as_bytes(), wallet: None }).collect();
    let rh = rush_core::transcript::roster_hash(&mut h, &e);
    let mut w = World::new(&lm, 30);
    director::start_match(&mut w, &lm, &seed32(seed), 12, &rh, &mut h);
    for s in 0..12 {
        if agents >> s & 1 == 1 {
            w.players[s].bot.tier = rush_core::bots::tier::GOOD;
        }
    }
    intent::set_league(&mut w, agents);
    let targets = w.dir.targets;
    let params = rush_core::config::MovementParams::default();
    let mut cur = lobby.clone();
    let mut rng = rush_core::vectors::Rng(seed ^ 0x5911_7000);
    let mut mark: Option<BeatMark> = None;
    for _ in 0..30 * 1500 {
        if let Some(id) = director::needs_map(&w) {
            cur = maps.iter().find(|(x, _)| *x == id).unwrap().1.clone();
            director::load_round(&mut w, &MapView::new(&cur).unwrap(), &mut h);
            mark = None;
        }
        let v = MapView::new(&cur).unwrap();
        let rush = w.round.phase == rules::phase::RUSH;
        if rush && mark.as_ref().is_none_or(|m| intent::beat_boundary(&w, &v, m)) {
            for s in 0..12 {
                if agents >> s & 1 == 1 {
                    let it = intent::random_intent(&w, s, &mut rng);
                    intent::set_intent(&mut w, s, it);
                }
            }
            mark = Some(BeatMark::at(&w, &v));
        } else if !rush && mark.is_some() {
            mark = None;
        }
        let mut sc = Scene::new(v);
        let mut ev = StepEvents::default();
        let mut from = 0u8;
        loop {
            from = world::step_slice(&mut w, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ev, &mut sc, from, 6000);
            if from == 0 {
                break;
            }
        }
        if w.dir.phase >= director::phase::DONE {
            return (w.dir.champion, w.tick, w.hash(), targets);
        }
    }
    panic!("seed {seed}: no champion in 25 min");
}

/// `rush-sim split-check --intents --runs 4 --parts 3 --slice 1000 --agents 12` on rush-core `f2b9f68` (W1 + D-A1-1…4),
/// run on this machine 2026-11-25: (seed, ticks to DONE, champion slot). Changes whenever rush-core behaviour changes.
const SPLIT_CHECK_12: [(u64, u32, u8); 4] = [(1, 9_449, 1), (2, 4_684, 1), (3, 10_082, 9), (4, 8_742, 6)];
/// Same tool, `--agents 6` (mixed roster), seed 1.
const SPLIT_CHECK_6_SEED1: (u32, u8) = (9_470, 1);
/// The World hash at DONE, seed 1, all-agent roster (gateway preview = mock chain = the reference above).
const SEED1_DONE_HASH: u64 = 0x8ef9_a022_db9f_26a9;

/// Plays `seed` beat by beat through the mock chain; asserts preview = chain on every beat and the World at DONE =
/// the split-check reference. Returns (beats, beats with live seats, DONE state).
async fn check_match(seed: u64, agents: u16) -> (usize, usize, (u8, u32, u64)) {
    let chain = MockChain::new(maps());
    let mut done_at = None;
    let p = play_with(seed, agents, &chain, |s| {
        if s.done() && done_at.is_none() {
            done_at = Some((s.w.dir.champion, s.w.tick, s.hash()));
        }
    })
    .await;
    for b in &p.beats {
        assert!(matches!(b.verify, Verify::Ok { .. }), "seed {seed} beat {}: {:?}", b.beat, b.verify);
        assert!(b.ticks >= 1 && b.ticks <= 240, "seed {seed} beat {} ran {} ticks", b.beat, b.ticks);
    }
    let (c, t, h, _) = split_check_reference(seed, agents);
    assert_eq!(done_at, Some((c, t, h)), "seed {seed}: same match as rush-sim split-check --intents");
    assert_eq!(chain.read_world(&p.m).await.unwrap().bytes, p.sim.to_bytes(), "seed {seed}: final bytes");
    let rush = p.beats.iter().filter(|b| b.live_mask != 0).count();
    (p.beats.len(), rush, done_at.unwrap())
}

#[tokio::test(flavor = "current_thread")]
async fn all_agent_league_preview_equals_chain_every_beat() {
    for (seed, ticks, champion) in SPLIT_CHECK_12 {
        let (beats, rush, done) = check_match(seed, AGENTS).await;
        // RUSH beats = split-check's beat count (142 / 94 / 149 / 135); the rest are lobby / intro / results beats
        println!("all-agent seed {seed}: {beats} beats ({rush} with live seats), DONE at tick {}, champion {}, hash {:016x}", done.1, done.0, done.2);
        assert_eq!((done.1, done.0), (ticks, champion), "seed {seed}: the rush-sim CLI's numbers");
        if seed == 1 {
            assert_eq!(done.2, SEED1_DONE_HASH);
        }
    }
    assert_eq!(split_check_reference(1, AGENTS).3, [8, 5, 3, 1], "D-A1-1: all-agent roster plays the normal ladder");
}

#[tokio::test(flavor = "current_thread")]
async fn mixed_roster_league_preview_equals_chain_every_beat() {
    let (_, _, done) = check_match(1, MIXED).await;
    assert_eq!((done.1, done.0), SPLIT_CHECK_6_SEED1);
    assert_eq!(split_check_reference(1, MIXED).3, [5, 4, 3, 1], "mixed roster: League ladder over the agents");
}

#[tokio::test(flavor = "current_thread")]
async fn replay_from_intent_log_is_byte_exact() {
    let chain = MockChain::new(maps());
    let p = play(2, &chain).await;
    // replay = seed + setup + per-beat applied intents; no chain, no salts, no tick counts needed (G-1)
    let mut r = Sim::new_match(maps(), MatchSetup::full(seed32(2), AGENTS));
    for b in &p.beats {
        assert_eq!(r.w.tick, b.start_tick, "beat {}", b.beat);
        r.set_records(b.applied);
        assert_eq!(r.run_beat(|_, _| {}), b.ticks, "beat {}", b.beat);
        if let Verify::Ok { hash } = b.verify {
            assert_eq!(r.hash(), hash, "beat {}", b.beat);
        }
    }
    assert_eq!(r.to_bytes(), p.sim.to_bytes());
}

#[tokio::test(flavor = "current_thread")]
async fn chain_mismatch_is_p0_and_the_chain_wins() {
    let chain = MockChain::new(maps());
    chain.faults.lock().unwrap().diverge_after.insert(40);
    let p = play(3, &chain).await;
    let p0: Vec<u32> = p.beats.iter().filter(|b| matches!(b.verify, Verify::Mismatch { .. })).map(|b| b.beat).collect();
    assert_eq!(p0, vec![40], "exactly the diverged beat is a P0");
    assert!(p.beats[41..].iter().all(|b| matches!(b.verify, Verify::Ok { .. })), "after the reload the preview follows the chain");
    assert_eq!(chain.read_world(&p.m).await.unwrap().bytes, p.sim.to_bytes());
}

/// Advances AUTO beats from `beat` until the gate World is in RUSH; returns the next beat number and elig mask.
async fn to_rush(chain: &MockChain, m: &MatchKeys, key: &SaltKey, sim: &mut Sim, mut beat: u32, mut elig: u16) -> (u32, u16) {
    while !sim.in_rush() {
        elig = run_beat(chain, m, key, sim, AGENTS, elig, beat, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap().next_elig;
        beat += 1;
    }
    (beat, elig)
}

#[tokio::test(flavor = "current_thread")]
async fn failed_reveal_and_invalid_intent_play_auto_on_both_sides() {
    let chain = MockChain::new(maps());
    let key = SaltKey::for_tests(4);
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    let (beat, elig) = to_rush(&chain, &m, &key, &mut sim, 0, AGENTS).await;
    assert_eq!(sim.w.round.mode, rush_core::mapblob::mode::RACE);
    chain.faults.lock().unwrap().fail_reveal.insert((beat, 2));
    let mut chosen = [None; MAX_PLAYERS];
    chosen[0] = Some(Intent::new(code::TAKE_ROUTE, 0)); // valid in Race
    chosen[1] = Some(Intent::new(code::HUNT, 0)); // a Final intent in round 1 → AUTO
    chosen[2] = Some(Intent::new(code::ALL_IN, -1)); // reveal fails → AUTO
    chosen[3] = Some(Intent::new(code::DRAFT, 3)); // targets itself → AUTO
    chosen[4] = Some(Intent::new(code::TAKE_ROUTE, 9)); // arg out of range → AUTO
    // slot 5: missing → AUTO
    let r = run_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &chosen, |_, _| {}).await.unwrap();
    assert_eq!(r.applied[0], [code::TAKE_ROUTE, 0]);
    for s in 1..MAX_PLAYERS {
        assert_eq!(r.applied[s], Intent::AUTO.to_bytes(), "slot {s}");
    }
    assert_eq!(r.not_landed, vec![2]);
    assert!(matches!(r.verify, Verify::Ok { .. }), "{:?}", r.verify);
    assert_eq!(chain.read_world(&m).await.unwrap().auto_mask & 0b100, 0b100, "slot 2 counted AUTO on chain");
}

#[tokio::test(flavor = "current_thread")]
async fn mock_enforces_the_program_rules() {
    let chain = MockChain::new(maps());
    let key = SaltKey::for_tests(5);
    let m = chain.create_match(&spec(5)).await.unwrap();
    let auto = Intent::AUTO;
    let c = |s: u8, b: u32| commitment(&m, s, b, auto.to_bytes(), &key.salt(&m, s, b));
    assert_eq!(chain.commit(&m, 1, 0, c(0, 1)).await, Err(ChainError::WrongBeat { expected: 0 }));
    assert_eq!(chain.commit(&m, 0, 12, c(0, 0)).await, Err(ChainError::SlotOut));
    let tx = chain.commit(&m, 0, 0, c(0, 0)).await.unwrap();
    // bridge-api v1.2 (CP-04): the same commitment again = the first result; another one = CommitMismatch
    assert_eq!(chain.commit(&m, 0, 0, c(0, 0)).await, Ok(tx));
    assert_eq!(chain.commit(&m, 0, 0, [7; 32]).await, Err(ChainError::CommitMismatch { existing: Some(c(0, 0)) }), "with the ring's commitment");
    assert_eq!(chain.reveal(&m, 0, 0, auto.code, auto.arg, key.salt(&m, 0, 0)).await, Err(ChainError::RevealNotOpen), "not every elig seat committed");
    assert_eq!(chain.reveal(&m, 0, 1, auto.code, auto.arg, key.salt(&m, 1, 0)).await, Err(ChainError::NoCommit));
    for s in 1..12 {
        chain.commit(&m, 0, s, c(s, 0)).await.unwrap();
    }
    assert_eq!(chain.reveal(&m, 0, 0, auto.code, auto.arg, key.salt(&m, 0, 1)).await, Err(ChainError::BadRevealHash), "wrong salt");
    assert_eq!(chain.reveal(&m, 0, 0, code::ALL_IN, -1, key.salt(&m, 0, 0)).await, Err(ChainError::BadRevealHash), "wrong values");
    chain.reveal(&m, 0, 0, auto.code, auto.arg, key.salt(&m, 0, 0)).await.unwrap();
    assert_eq!(chain.reveal(&m, 0, 0, auto.code, auto.arg, key.salt(&m, 0, 0)).await, Err(ChainError::AlreadyRevealed));
    // beat 0 is in the lobby: no live seat, so advance needs no more reveals
    chain.advance(&m, 0).await.unwrap();
    assert_eq!(chain.advance(&m, 0).await, Err(ChainError::WrongBeat { expected: 1 }));
    let cw = chain.read_world(&m).await.unwrap();
    assert_eq!((cw.beat, cw.gate_reached, cw.live_mask, cw.core_version), (1, true, 0, 3));
    // a RUSH beat with live seats and no reveals: DecisionOpen until the deadline
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(5), AGENTS));
    sim.set_records(cw.cur_intents);
    sim.run_beat(|_, _| {});
    let (beat, _) = to_rush(&chain, &m, &key, &mut sim, 1, cw.elig_mask).await;
    assert_eq!(chain.advance(&m, beat).await, Err(ChainError::DecisionOpen));
    chain.faults.lock().unwrap().expired.insert(beat);
    assert_eq!(chain.commit(&m, beat, 0, c(0, beat)).await, Err(ChainError::CommitClosed));
    chain.advance(&m, beat).await.unwrap();
    assert_eq!(chain.read_world(&m).await.unwrap().auto_mask, AGENTS, "every live seat AUTO after the deadline");
    assert_eq!(ChainError::DecisionOpen.code(), Some(6111));
}

/// program-gated.md v1.1 is the default: `elig_mask` = agent ∧ alive at every gate, and the last beat ends at the
/// tick the director reaches DONE (so the match's final World is the World at DONE, = split-check's). A v1 chain's
/// one-beat-stale `elig_mask` is still tolerated.
#[tokio::test(flavor = "current_thread")]
async fn v1_1_rules_are_the_default_and_a_v1_elig_mask_still_works() {
    for v1_elig in [false, true] {
        let chain = MockChain::new(maps());
        chain.faults.lock().unwrap().w3_v1_stale_elig = v1_elig;
        let key = SaltKey::for_tests(3);
        let m = chain.create_match(&spec(1)).await.unwrap();
        let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(1), AGENTS));
        let mut script = Script::new(1, AGENTS);
        let (mut beat, mut elig) = (0, AGENTS);
        while !sim.done() {
            let chosen = script.next(&sim);
            let r = run_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &chosen, |_, _| {}).await.unwrap();
            assert!(matches!(r.verify, Verify::Ok { .. }), "v1 elig {v1_elig}, beat {}: {:?}", r.beat, r.verify);
            if !v1_elig {
                assert_eq!(r.next_elig, AGENTS & sim.w.dir.alive, "beat {}: elig_mask = agent ∧ alive of the gate World", r.beat);
            }
            elig = r.next_elig;
            beat += 1;
        }
        assert_eq!(sim.w.tick, SPLIT_CHECK_12[0].1, "the last beat ended at the DONE tick");
        assert_eq!(sim.hash(), SEED1_DONE_HASH, "the final World is the World at DONE");
        assert_eq!(chain.read_world(&m).await.unwrap().bytes, sim.to_bytes());
        assert_eq!(chain.advance(&m, beat).await, Err(ChainError::MatchOver), "after DONE, advance fails MatchOver");
    }
}

/// G-5 Chaos Drops: a purchase made during a decision window enters the World at the next beat's first tick (trigger
/// = start tick + 1 + TELEGRAPH), on chain and in the preview alike; preview = chain every beat; the replay (seed +
/// intents + per-beat cut + purchases) reproduces it; the drop changes the match.
#[tokio::test(flavor = "current_thread")]
async fn chaos_drop_enters_at_the_next_beat_start_on_both_sides() {
    let finalists = 0b111u16;
    let run = |buy: bool| async move {
        let chain = MockChain::new(maps());
        let key = SaltKey::for_tests(6);
        let m = chain.create_match(&MatchSpec { agent_mask: finalists, window_ms: 10_000, seed: Some(seed32(8)), final_alive: Some(finalists), ..Default::default() }).await.unwrap();
        let mut sim = Sim::new_match(maps(), MatchSetup { seed: seed32(8), agent_mask: finalists, final_alive: Some(finalists) });
        let (mut beat, mut elig) = to_rush(&chain, &m, &key, &mut sim, 0, finalists).await;
        let mut reports = Vec::new();
        let mut trigger = None;
        for k in 0..12 {
            if buy && k == 3 {
                chain.buy_drop(&m, rush_core::drops::kind::LID_FRENZY).unwrap(); // bought while beat `beat` is open
                trigger = Some(sim.w.tick + 1 + rush_core::drops::TELEGRAPH);
            }
            let r = run_beat(&chain, &m, &key, &mut sim, finalists, elig, beat, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap();
            assert!(matches!(r.verify, Verify::Ok { .. }), "beat {}: {:?}", r.beat, r.verify);
            elig = r.next_elig;
            beat += 1;
            reports.push(r);
            if sim.done() {
                break;
            }
        }
        (sim, reports, trigger)
    };
    let (with, reports, trigger) = run(true).await;
    let (without, _, _) = run(false).await;
    let q: Vec<_> = with.w.drop_queue.iter().filter(|d| d.kind != 0).map(|d| (d.kind, d.tick)).collect();
    assert_eq!(q, vec![(rush_core::drops::kind::LID_FRENZY, trigger.unwrap())], "one drop, telegraphed from the beat start");
    assert_ne!(with.hash(), without.hash(), "the drop changed the match");
    assert_eq!(reports.iter().map(|r| r.drop_cut).collect::<Vec<_>>()[..5], [0, 0, 0, 1, 1]);
    // replay from the records alone
    let mut r = Sim::new_match(maps(), MatchSetup { seed: seed32(8), agent_mask: finalists, final_alive: Some(finalists) });
    while !r.in_rush() {
        // the AUTO beats before RUSH, as to_rush ran them
        r.set_records([[0, 0xFF]; MAX_PLAYERS]);
        r.run_beat(|_, _| {});
    }
    for b in &reports {
        assert_eq!(r.w.tick, b.start_tick);
        r.drops = b.drops.clone();
        r.drop_cut = b.drop_cut as usize;
        r.set_records(b.applied);
        r.run_beat(|_, _| {});
    }
    assert_eq!(r.to_bytes(), with.to_bytes(), "replay with the per-beat drop cut is byte-exact");
}

/// Review G1: a reveal that lands but whose response is lost. The chain applies the seat's intent; the gateway thinks
/// the reveal failed. The preview must use the chain's `cur_intents` (no P0), and the difference is reported as an
/// assertion, not a mismatch.
#[tokio::test(flavor = "current_thread")]
async fn g1_a_landed_reveal_with_a_lost_response_is_no_p0() {
    let chain = MockChain::new(maps());
    let key = SaltKey::for_tests(31);
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    let (beat, elig) = to_rush(&chain, &m, &key, &mut sim, 0, AGENTS).await;
    chain.faults.lock().unwrap().lose_reveal_response.insert((beat, 0));
    let mut chosen = [None; MAX_PLAYERS];
    chosen[0] = Some(Intent::new(code::TAKE_ROUTE, 0)); // valid in Race, not AUTO
    let r = run_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &chosen, |_, _| {}).await.unwrap();
    assert!(matches!(r.verify, Verify::Ok { .. }), "no P0: {:?}", r.verify);
    assert_eq!(r.applied[0], [code::TAKE_ROUTE, 0], "the chain applied the landed reveal");
    assert_eq!(r.not_landed, vec![0], "the gateway saw a transport error");
    assert_eq!(r.intents_assert, 0b1, "the assertion names the seat");
    assert_eq!(chain.read_world(&m).await.unwrap().bytes, sim.to_bytes());
}

/// Review G2: the advance lands but its response is lost (a transport error after the advance). The failed attempt
/// leaves the preview untouched; the retry ([`resume_beat`]) sees `Arena.beat == beat + 1`, sends nothing again and
/// previews + verifies from the chain's `cur_intents`.
#[tokio::test(flavor = "current_thread")]
async fn g2_a_transport_error_after_the_advance_resumes_the_beat() {
    use arena_gateway::beat::{resume_beat, BeatError};
    let chain = MockChain::new(maps());
    let key = SaltKey::for_tests(32);
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    let (beat, elig) = to_rush(&chain, &m, &key, &mut sim, 0, AGENTS).await;
    chain.faults.lock().unwrap().lose_advance_response.insert(beat);
    let mut chosen = [None; MAX_PLAYERS];
    chosen[0] = Some(Intent::new(code::TAKE_ROUTE, 0));
    let before = sim.to_bytes();
    let e = run_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &chosen, |_, _| {}).await.unwrap_err();
    assert!(matches!(e, BeatError::Chain(ChainError::Transport(_))), "{e:?}");
    assert_eq!(sim.to_bytes(), before, "a failed attempt leaves the preview as it was");
    assert_eq!(chain.read_world(&m).await.unwrap().beat, beat + 1, "the advance landed");
    let sent = (chain.called("commit"), chain.called("reveal"), chain.called("advance"));
    let r = resume_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &chosen, |_, _| {}).await.unwrap();
    assert!(r.resumed);
    assert_eq!((chain.called("commit"), chain.called("reveal"), chain.called("advance")), sent, "nothing sent again: the retry read Arena.beat first");
    assert!(matches!(r.verify, Verify::Ok { .. }), "{:?}", r.verify);
    assert_eq!(r.applied[0], [code::TAKE_ROUTE, 0]);
    assert_eq!(chain.read_world(&m).await.unwrap().bytes, sim.to_bytes());
    // and a resume of a beat that never advanced runs it normally
    let r2 = resume_beat(&chain, &m, &key, &mut sim, AGENTS, r.next_elig, beat + 1, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap();
    assert!(!r2.resumed && matches!(r2.verify, Verify::Ok { .. }));
}

/// Review G3: `await_gate` accepts exactly `beat + 1`. A watchdog that advanced the next beat (after its deadline,
/// all AUTO) before the gateway read this gate is not a P0: the beat is `Unverified`, the next beat resumes from the
/// chain and verifies both. Two beats ahead is `Behind` (the driver resyncs).
#[tokio::test(flavor = "current_thread")]
async fn g3_a_watchdog_advance_is_a_resync_not_a_p0() {
    use arena_gateway::beat::BeatError;
    let chain = MockChain::new(maps());
    let key = SaltKey::for_tests(33);
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    let (beat, elig) = to_rush(&chain, &m, &key, &mut sim, 0, AGENTS).await;
    chain.faults.lock().unwrap().watchdog_at_gate.insert(beat);
    let r = run_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap();
    assert_eq!(r.verify, Verify::Unverified { chain_beat: beat + 2 }, "not a P0");
    let r1 = run_beat(&chain, &m, &key, &mut sim, AGENTS, r.next_elig, beat + 1, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap();
    assert!(r1.resumed, "the watchdog's advance was found, not repeated");
    assert!(matches!(r1.verify, Verify::Ok { .. }), "{:?}", r1.verify);
    assert_eq!(chain.read_world(&m).await.unwrap().bytes, sim.to_bytes(), "both beats verified at the chain's gate");
    // two watchdog beats: the chain is at beat + 4 while the gateway runs beat + 2
    for b in [beat + 2, beat + 3] {
        chain.faults.lock().unwrap().expired.insert(b);
        chain.advance(&m, b).await.unwrap();
    }
    let before = sim.to_bytes();
    let e = run_beat(&chain, &m, &key, &mut sim, AGENTS, r1.next_elig, beat + 2, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap_err();
    assert!(matches!(e, BeatError::Behind { chain_beat } if chain_beat == beat + 4), "{e:?}");
    assert_eq!(sim.to_bytes(), before);
}

/// Review G4: the local decision window follows the chain's `beat_deadline_slot`. A slow gate (the crank took 190
/// of the 200 window slots): with v1.1's rule (deadline set at advance) only ~0.5 s are left, so the local window
/// closes at once (margin 1.5 s); with v1.2 P4 (deadline extended at the gate) the full window is left.
#[tokio::test(flavor = "current_thread")]
async fn g4_a_slow_gate_and_the_chain_deadline() {
    use arena_gateway::beat::decision_close;
    use std::time::{Duration, Instant};
    let now = Instant::now();
    let (local, margin) = (Duration::from_secs(10), Duration::from_millis(1_500));
    assert_eq!(decision_close(now, local, margin, None), now + local, "no chain slots: the configured window");
    assert_eq!(decision_close(now, local, margin, Some(now + Duration::from_secs(4))), now + Duration::from_millis(2_500));
    assert_eq!(decision_close(now, local, margin, Some(now + Duration::from_secs(60))), now + local, "never longer than configured");
    assert_eq!(decision_close(now, local, margin, Some(now + Duration::from_millis(500))), now, "already past: closes now");
    for v11 in [true, false] {
        let chain = MockChain::new(maps());
        chain.faults.lock().unwrap().v11_deadline = v11;
        let key = SaltKey::for_tests(34);
        let m = chain.create_match(&spec(4)).await.unwrap(); // 10 s window = 200 slots of 50 ms
        let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
        let (beat, elig) = to_rush(&chain, &m, &key, &mut sim, 0, AGENTS).await;
        chain.faults.lock().unwrap().crank_slots.insert(beat, 190);
        let r = run_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap();
        assert!(matches!(r.verify, Verify::Ok { .. }));
        let left = r.next_close.expect("the mock reports slots").saturating_duration_since(Instant::now());
        let close = decision_close(Instant::now(), local, margin, r.next_close);
        let local_left = close.saturating_duration_since(Instant::now());
        println!("v1.1 deadline {v11}: chain window left {left:?}, local window {local_left:?}");
        if v11 {
            assert!(left <= Duration::from_millis(600), "{left:?}");
            assert_eq!(local_left, Duration::ZERO, "the local window does not outlast the chain's");
        } else {
            assert!(left >= Duration::from_millis(9_800), "v1.2: the window starts at the gate: {left:?}");
            assert!(local_left >= Duration::from_millis(8_300), "{local_left:?}");
        }
    }
}

/// Review G5: a chain with another core version is refused at the start (GatedStart), at every World read of a beat
/// and on restore — before anything is previewed.
#[tokio::test(flavor = "current_thread")]
async fn g5_core_version_is_checked_at_start_beats_and_restore() {
    use arena_gateway::arena::{self, NewWorld, Rounds};
    use arena_gateway::beat::BeatError;
    let chain = MockChain::new(maps());
    chain.faults.lock().unwrap().core_version = Some(4);
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["a".to_string()]);
    let e = arena::create(&chain, maps(), NewWorld { id: "w-cv".into(), format: "league".into(), rounds: Rounds::Full, seats: seats.clone(), seed: Some(seed32(1)) }, 10_000, None).await.err().unwrap();
    assert!(e.contains("core version 4"), "{e}");
    let key = SaltKey::for_tests(35);
    let m = chain.create_match(&spec(1)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(1), AGENTS));
    let e = run_beat(&chain, &m, &key, &mut sim, AGENTS, AGENTS, 0, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap_err();
    assert!(matches!(e, BeatError::CoreVersion(4)), "{e:?}");
    assert_eq!((chain.called("commit"), chain.called("reveal"), chain.called("advance")), (0, 0, 0), "nothing sent before the version check");
    // restore against a chain that changed its core version
    let ok = MockChain::new(maps());
    let dir = std::env::temp_dir().join(format!("arena-gw-g5-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = arena_gateway::store::Store::new(&dir).unwrap();
    let w = arena::create(&ok, maps(), NewWorld { id: "w-cv2".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed32(1)) }, 10_000, Some(store.clone())).await.unwrap();
    ok.faults.lock().unwrap().core_version = Some(4);
    let e = arena::restore(&ok, maps(), w.header(), vec![], store).await.err().unwrap();
    assert!(e.contains("CoreVersion(4)"), "{e}");
    assert_eq!((ok.called("commit"), ok.called("reveal"), ok.called("advance")), (0, 0, 0), "nothing sent on a refused restore");
    let _ = std::fs::remove_dir_all(&dir);
}

/// CP-04 (1): seat-job refusals are never beat errors. A commit that does not land keeps reveals closed
/// (`RevealNotOpen`) until the deadline; the gateway then waits for the deadline, sends those reveals again (they open
/// at the deadline) and advances: the seat without a commit plays AUTO, the others their intents. A closed commit
/// window (`CommitClosed`) is all AUTO.
#[tokio::test(flavor = "current_thread")]
async fn cp04_seat_job_refusals_wait_for_the_deadline_or_play_auto() {
    let chain = MockChain::new(maps());
    let key = SaltKey::for_tests(36);
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    let (beat, elig) = to_rush(&chain, &m, &key, &mut sim, 0, AGENTS).await;
    chain.faults.lock().unwrap().fail_commit.insert((beat, 1));
    let mut chosen = [None; MAX_PLAYERS];
    chosen[0] = Some(Intent::new(code::TAKE_ROUTE, 0));
    chosen[1] = Some(Intent::new(code::TAKE_ROUTE, 0));
    let r = run_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &chosen, |_, _| {}).await.unwrap();
    assert!(matches!(r.verify, Verify::Ok { .. }), "{:?}", r.verify);
    assert_eq!(r.applied[0], [code::TAKE_ROUTE, 0], "revealed after the deadline");
    assert_eq!(r.applied[1], Intent::AUTO.to_bytes(), "no commit: AUTO");
    assert_eq!(r.not_landed, vec![1]);
    assert_eq!(r.intents_assert, 0);
    // a closed commit window: every commit CommitClosed, the beat still resolves (all AUTO)
    let b2 = beat + 1;
    chain.faults.lock().unwrap().expired.insert(b2);
    let r2 = run_beat(&chain, &m, &key, &mut sim, AGENTS, r.next_elig, b2, &chosen, |_, _| {}).await.unwrap();
    assert!(matches!(r2.verify, Verify::Ok { .. }), "{:?}", r2.verify);
    assert!(r2.applied.iter().all(|x| *x == Intent::AUTO.to_bytes()));
    assert_eq!(r2.not_landed.len(), r.next_elig.count_ones() as usize);
}

/// CP-04 (2): the same commitment sent twice is the first result; another commitment already in the seat's ring is
/// `CommitMismatch` → a P0: the driver aborts the match on chain and stops (no `AlreadyCommitted ⇒ ours`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cp04_a_foreign_commitment_aborts_the_match() {
    use arena_gateway::arena::{self, NewWorld, Pacing, Rounds};
    use arena_gateway::beat::BeatError;
    use std::time::Duration;
    let chain = Arc::new(MockChain::new(maps()));
    let key = SaltKey::for_tests(37);
    // beat level
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    chain.faults.lock().unwrap().foreign_commit.insert((0, 5));
    let e = run_beat(chain.as_ref(), &m, &key, &mut sim, AGENTS, AGENTS, 0, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap_err();
    assert!(matches!(e, BeatError::CommitMismatch { slot: 5 }), "{e:?}");
    // driver level: P0, abort on chain, the world ends aborted
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["a".to_string()]);
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: "w-cm".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed32(2)) }, 10_000, None).await.unwrap();
    chain.faults.lock().unwrap().foreign_commit.insert((3, 2));
    let mut rx = chain.subscribe();
    let h = tokio::spawn(arena::drive(w.clone(), chain.clone() as Arc<dyn ChainBridge>, Arc::new(key), Pacing::new(Duration::from_millis(2), false)));
    tokio::time::timeout(Duration::from_secs(60), h).await.expect("the driver stops").unwrap();
    {
        let sh = w.shared.lock().unwrap();
        assert!(sh.aborted && sh.p0 == 1 && sh.finished(), "aborted {}, p0 {}", sh.aborted, sh.p0);
        assert_eq!(sh.moves, 3, "beats 0..2 resolved, beat 3 aborted");
    }
    assert_eq!(chain.read_world(&w.m).await.unwrap().over, 2, "aborted on chain");
    let mut saw_abort = false;
    while let Ok(e) = rx.try_recv() {
        saw_abort |= matches!(e, arena_gateway::chain::ChainEvent::Aborted { m, .. } if m == w.m);
    }
    assert!(saw_abort, "the Aborted event went out");
}

/// bridge-api v1.2: an `Aborted` event (an abort the gateway did not ask for) stops the driver; the world ends
/// without a champion and runs count as finished.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_aborted_event_stops_the_driver() {
    use arena_gateway::arena::{self, NewWorld, Pacing, Rounds};
    use std::time::Duration;
    let chain = Arc::new(MockChain::new(maps()));
    chain.faults.lock().unwrap().latency = Some(Duration::from_millis(1));
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["a".to_string()]);
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: "w-ab".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed32(3)) }, 10_000, None).await.unwrap();
    let h = tokio::spawn(arena::drive(w.clone(), chain.clone() as Arc<dyn ChainBridge>, Arc::new(SaltKey::for_tests(38)), Pacing::new(Duration::from_millis(2), false)));
    let mut res = w.resolved.subscribe();
    tokio::time::timeout(Duration::from_secs(60), res.wait_for(|n| *n >= 5)).await.unwrap().unwrap();
    // only the event: the chain state does not show the abort, so nothing but the listener can stop the driver
    chain.push_event(arena_gateway::chain::ChainEvent::Aborted { m: w.m, tx: arena_gateway::chain::TxRef("t".into()) });
    tokio::time::timeout(Duration::from_secs(30), h).await.expect("the driver stops").unwrap();
    let sh = w.shared.lock().unwrap();
    assert!(sh.aborted && sh.finished() && sh.champion.is_none());
    assert!(sh.moves < 60, "stopped early: {} beats", sh.moves);
    assert_eq!(sh.phase, arena_gateway::arena::Phase::Ended);
}

/// The program's own `start_final(slots: [u8; 3])` refusals, as the mock models them: not 3 distinct slots =
/// `InvalidChampion`, a slot ≥ 12 = `SlotNotAlive` (bridge-api v1.2 §2.0).
#[tokio::test(flavor = "current_thread")]
async fn the_program_refuses_a_final_without_three_slots() {
    let chain = MockChain::new(maps());
    let mk = |fa: u16| MatchSpec { agent_mask: fa, window_ms: 10_000, seed: Some(seed32(1)), final_alive: Some(fa), ..Default::default() };
    assert_eq!(chain.create_match(&mk(0b11)).await.err(), Some(ChainError::InvalidChampion));
    assert_eq!(chain.create_match(&mk(0b1111)).await.err(), Some(ChainError::InvalidChampion));
    let over12 = MatchSpec { agent_mask: 0xFFF, window_ms: 10_000, seed: Some(seed32(1)), final_alive: Some(0b11 | 1 << 12), ..Default::default() };
    assert_eq!(chain.create_match(&over12).await.err(), Some(ChainError::SlotNotAlive), "a slot ≥ 12");
    assert!(chain.create_match(&mk(0b1011)).await.is_ok());
    // (the bridge refuses a malformed mask with GateBadArg before any transaction: bridge_contract.rs)
}

/// Review C2 (pin): the program sets `w.intents` **before** the director's `load_round`, the gateway after. Equal
/// today (nothing in rush-core clears or reads intents in `load_round`); this pins it over a whole all-agent match
/// with random intents: a tick with the program's order gives the same World bytes as `Sim::tick` at every tick
/// (including every map load). A rush-core change that breaks it fails here.
#[tokio::test(flavor = "current_thread")]
async fn c2_intents_before_or_after_load_round_give_the_same_world() {
    use arena_gateway::sim::{map_id_of, Sha, SLICE_BUDGET};
    use rush_core::collide::Scene;
    use rush_core::mapblob::MapView;
    use rush_core::rules::director;
    use rush_core::world::{self, StepEvents};
    // the program's order: intents raw into the World, then the map load, then step_slice from part 0
    fn tick_program_order(s: &mut Sim) -> bool {
        let maps = s.maps().clone();
        let mut h = Sha;
        for slot in 0..MAX_PLAYERS {
            s.w.intents[slot] = Intent::from_bytes(s.records[slot]);
        }
        let mut loaded = false;
        if let Some(id) = director::needs_map(&s.w) {
            director::load_round(&mut s.w, &MapView::new(maps.by_id(id).unwrap()).unwrap(), &mut h);
            loaded = true;
        }
        let v = MapView::new(maps.by_id(map_id_of(&s.w)).unwrap()).unwrap();
        let params = rush_core::config::MovementParams::default();
        let mut from = 0u8;
        loop {
            let mut sc = Scene::new(v);
            let mut ev = StepEvents::default();
            from = world::step_slice(&mut s.w, &[None; MAX_PLAYERS], &v, &params, &mut h, &mut ev, &mut sc, from, SLICE_BUDGET);
            if from == 0 {
                return loaded;
            }
        }
    }
    let setup = MatchSetup::full(seed32(1), AGENTS);
    let (mut a, mut b) = (Sim::new_match(maps(), setup), Sim::new_match(maps(), setup));
    let mut script = Script::new(1, AGENTS);
    let (mut ticks, mut loads) = (0u32, 0u32);
    while !a.done() {
        let chosen = script.next(&a);
        let rv: [Option<Intent>; MAX_PLAYERS] = core::array::from_fn(|s| chosen[s]);
        let (cur, _) = a.gate(AGENTS, &rv);
        a.set_records(cur);
        b.records = cur; // set raw, applied by tick_program_order before the map load
        let mark = a.mark();
        loop {
            let o = a.tick();
            let loaded = tick_program_order(&mut b);
            assert_eq!(o.map_loaded.is_some(), loaded, "tick {}", a.w.tick);
            assert_eq!(a.to_bytes(), b.to_bytes(), "tick {}: intents before vs after load_round", a.w.tick);
            ticks += 1;
            loads += loaded as u32;
            if a.boundary(&mark) || a.done() {
                break;
            }
        }
    }
    println!("C2: {ticks} ticks, {loads} map loads, equal at every tick");
    assert_eq!(a.w.tick, SPLIT_CHECK_12[0].1);
    assert!(loads >= 4, "every round's map load was covered");
}

/// Review G2: a gate that never comes (every attempt times out) does not loop forever: after `max_attempts` resumed
/// attempts the driver marks the world stuck and stops (the bridge's stuck verdict aborts the match, A4 §4).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn g2_a_gate_that_never_comes_stops_the_driver() {
    use arena_gateway::arena::{self, NewWorld, Pacing, Rounds};
    use std::time::Duration;
    let chain = Arc::new(MockChain::new(maps()));
    chain.faults.lock().unwrap().stuck_gate.insert(4);
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["a".to_string()]);
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: "w-stuck".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed32(3)) }, 10_000, None).await.unwrap();
    let mut pace = Pacing::new(Duration::from_millis(2), false);
    pace.max_attempts = 3;
    let h = tokio::spawn(arena::drive(w.clone(), chain.clone() as Arc<dyn ChainBridge>, Arc::new(SaltKey::for_tests(39)), pace));
    tokio::time::timeout(Duration::from_secs(30), h).await.expect("the driver gives up").unwrap();
    {
        let sh = w.shared.lock().unwrap();
        assert_eq!(sh.moves, 4, "beats 0..3 resolved");
        assert!(sh.stalled.as_deref().is_some_and(|s| s.contains("stuck after 3 attempts")), "{:?}", sh.stalled);
        // M1: a terminal state: runs finish, the world is not resumed
        assert!(sh.phase == arena_gateway::arena::Phase::Ended && sh.aborted && sh.finished());
    }
    assert_eq!(chain.called("abort"), 1, "the stuck match was aborted on chain");
    assert_eq!(chain.read_world(&w.m).await.unwrap().over, 2);
    assert_eq!(chain.read_world(&w.m).await.unwrap().beat, 5, "the advance of beat 4 was sent once (resumes skipped it)");
}

/// Review G4 at the driver: `drive_from` passes the chain's close to the next beat's window. With v1.1's deadline
/// rule and a crank that eats the whole window every beat, the chain leaves no decision time, so a match whose local
/// window is 30 s still runs its RUSH beats at once; without the chain close each RUSH beat would wait 30 s.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn g4_the_driver_closes_the_window_at_the_chain_deadline() {
    use arena_gateway::arena::{self, NewWorld, Pacing, Rounds};
    use std::time::Duration;
    let chain = Arc::new(MockChain::new(maps()));
    {
        let mut f = chain.faults.lock().unwrap();
        f.v11_deadline = true;
        f.crank_slots_all = 400; // > the 200-slot window
    }
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["a".to_string()]);
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: "w-g4".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed32(4)) }, 10_000, None).await.unwrap();
    let h = tokio::spawn(arena::drive(w.clone(), chain.clone() as Arc<dyn ChainBridge>, Arc::new(SaltKey::for_tests(40)), Pacing::new(Duration::from_secs(30), false)));
    // reach and pass several RUSH beats (live seats) within a few seconds
    let t0 = std::time::Instant::now();
    let mut res = w.resolved.subscribe();
    let mut rush_beats = 0;
    while rush_beats < 5 {
        let n = *res.borrow();
        tokio::time::timeout(Duration::from_secs(10), res.wait_for(|x| *x > n)).await.expect("a beat resolves well before the 30 s local window").unwrap();
        let sh = w.shared.lock().unwrap();
        rush_beats = sh.log.iter().filter(|r| r.live_mask != 0).count();
    }
    assert!(t0.elapsed() < Duration::from_secs(20), "{:?}", t0.elapsed());
    h.abort();
}

/// Review H1 (recovery): the gateway lost its record of a beat's intents (a restart without the write-ahead line)
/// and commits AUTO for a seat that had committed another intent. The bridge's `CommitMismatch` carries the ring's
/// commitment; the gateway finds its own `(code, arg)` under the seat's deterministic salt, reveals that, no P0.
#[tokio::test(flavor = "current_thread")]
async fn h1_a_commitment_from_before_a_restart_is_recognised() {
    let chain = MockChain::new(maps());
    let key = SaltKey::for_tests(41);
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    let (beat, elig) = to_rush(&chain, &m, &key, &mut sim, 0, AGENTS).await;
    let before = Intent::new(code::TAKE_ROUTE, 0);
    chain.commit(&m, beat, 0, commitment(&m, 0, beat, before.to_bytes(), &key.salt(&m, 0, beat))).await.unwrap();
    let r = run_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap();
    assert!(matches!(r.verify, Verify::Ok { .. }), "{:?}", r.verify);
    assert_eq!(r.applied[0], before.to_bytes(), "the pre-restart intent was revealed");
    assert_eq!(chain.called("abort"), 0);
    // a commitment that is not ours (another salt) is still a P0
    chain.faults.lock().unwrap().foreign_commit.insert((beat + 1, 1));
    let e = run_beat(&chain, &m, &key, &mut sim, AGENTS, r.next_elig, beat + 1, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap_err();
    assert!(matches!(e, arena_gateway::beat::BeatError::CommitMismatch { slot: 1 }), "{e:?}");
}

/// Review H1 (write-ahead): the gateway dies after a beat's commits (seat 0 committed a non-AUTO intent) and before
/// the advance. The restarted gateway re-uses the intents written to the store before the commits: the same
/// commitments, no `CommitMismatch`, no P0, no abort, and the beat verifies with seat 0's intent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn h1_a_restart_between_commit_and_advance_resends_the_same_commitments() {
    use arena_gateway::arena::{self, NewWorld, Pacing, Phase, Rounds, Source};
    use arena_gateway::chain::ChainEvent;
    use std::time::Duration;
    let dir = std::env::temp_dir().join(format!("arena-gw-h1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = arena_gateway::store::Store::new(&dir).unwrap();
    let chain = Arc::new(MockChain::new(maps()));
    let key = Arc::new(SaltKey::for_tests(42));
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["a".to_string()]);
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: "w-h1".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed32(4)) }, 10_000, Some(store.clone())).await.unwrap();
    let mut ev = chain.subscribe();
    let h = tokio::spawn(arena::drive(w.clone(), chain.clone() as Arc<dyn ChainBridge>, key.clone(), Pacing::new(Duration::from_millis(400), false)));
    // the first decision beat: seat 0 picks a non-AUTO intent; the advance is slowed so we can kill the gateway
    let beat = loop {
        tokio::time::sleep(Duration::from_millis(2)).await;
        let sh = w.shared.lock().unwrap();
        if sh.phase == Phase::Decide && sh.live & 1 == 1 {
            break sh.beat;
        }
    };
    chain.faults.lock().unwrap().advance_delay = Some(Duration::from_secs(3));
    assert_eq!(w.submit(0, "take_route", Some("fast"), Some(beat), Source::Llm, None, None), Ok(beat));
    loop {
        match tokio::time::timeout(Duration::from_secs(10), ev.recv()).await.expect("seat 0 commits").unwrap() {
            ChainEvent::IntentCommitted { beat: b, slot: 0, .. } if b == beat => break,
            _ => continue,
        }
    }
    h.abort(); // the gateway dies before the advance lands
    let _ = h.await;
    let header = w.header();
    drop(w);
    chain.faults.lock().unwrap().advance_delay = None;
    assert_eq!(chain.read_world(&header_m(&header)).await.unwrap().beat, beat, "not advanced");
    let (h0, log) = store.load_open().into_iter().next().unwrap();
    assert_eq!(h0, header);
    let (w2, start) = arena::restore(chain.as_ref(), maps(), h0, log, store.clone()).await.unwrap();
    assert_eq!(start.beat, beat);
    let preset = start.preset.expect("the write-ahead intents of the open beat");
    assert_eq!(preset[0], Intent::new(code::TAKE_ROUTE, 0));
    let h2 = tokio::spawn(arena::drive_from(w2.clone(), chain.clone() as Arc<dyn ChainBridge>, key.clone(), Pacing::new(Duration::from_millis(5), false), start));
    let mut res = w2.resolved.subscribe();
    tokio::time::timeout(Duration::from_secs(30), res.wait_for(|n| *n > beat)).await.unwrap().unwrap();
    {
        let sh = w2.shared.lock().unwrap();
        let rec = &sh.log[beat as usize];
        assert!(rec.verified, "the beat verified");
        assert_eq!(rec.intents[0], [code::TAKE_ROUTE, 0], "seat 0's committed intent was revealed");
        assert_eq!(sh.p0, 0);
        assert!(!sh.aborted);
    }
    assert_eq!(chain.called("abort"), 0, "no abort");
    h2.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

fn header_m(h: &arena_gateway::store::Header) -> MatchKeys {
    let k = |s: &str| -> [u8; 32] { hex::decode(s).unwrap().try_into().unwrap() };
    MatchKeys { arena: k(&h.arena), match_: k(&h.match_) }
}

/// Review M2 + the restore P0 record: a World restored when the chain differs at the current gate is a counted P0
/// whose chain World is recorded (the next restart loads it, no P0 again); a restored World that is already DONE ends
/// with phase `Ended` and its champion.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restore_mismatch_is_recorded_and_a_done_world_ends() {
    use arena_gateway::arena::{self, NewWorld, Pacing, Phase, Rounds};
    use std::time::Duration;
    let dir = std::env::temp_dir().join(format!("arena-gw-m2-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = arena_gateway::store::Store::new(&dir).unwrap();
    let chain = Arc::new(MockChain::new(maps()));
    let key = Arc::new(SaltKey::for_tests(43));
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 3, &["a".to_string()]);
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: "w-m2".into(), format: "league".into(), rounds: Rounds::FinalOnly, seats, seed: Some(seed32(6)) }, 10_000, Some(store.clone())).await.unwrap();
    let h = tokio::spawn(arena::drive(w.clone(), chain.clone() as Arc<dyn ChainBridge>, key.clone(), Pacing::new(Duration::from_millis(1), false)));
    let mut res = w.resolved.subscribe();
    tokio::time::timeout(Duration::from_secs(30), res.wait_for(|n| *n >= 6)).await.unwrap().unwrap();
    h.abort();
    let _ = h.await;
    let header = w.header();
    drop(w);
    chain.nudge(&header_m(&header));
    let (h0, log) = store.load_open().into_iter().next().unwrap();
    let n = log.len();
    let (w2, start) = arena::restore(chain.as_ref(), maps(), h0, log, store.clone()).await.unwrap();
    assert_eq!(w2.shared.lock().unwrap().p0, 1, "the mismatch at the current gate is counted");
    drop((w2, start));
    let (h1, log1) = store.load_open().into_iter().next().unwrap();
    assert_eq!(log1.len(), n);
    assert!(log1.last().unwrap().reload.is_some() && !log1.last().unwrap().verified, "the chain World was recorded");
    let (w3, start3) = arena::restore(chain.as_ref(), maps(), h1, log1, store.clone()).await.unwrap();
    assert_eq!(w3.shared.lock().unwrap().p0, 0, "the next restart loads the recorded World: no P0 again");
    // play to the end, then restore the finished World again: it ends at once with its champion
    let h3 = tokio::spawn(arena::drive_from(w3.clone(), chain.clone() as Arc<dyn ChainBridge>, key.clone(), Pacing::new(Duration::from_millis(1), false), start3));
    tokio::time::timeout(Duration::from_secs(60), h3).await.unwrap().unwrap();
    let champ = w3.shared.lock().unwrap().champion;
    assert!(champ.is_some());
    std::fs::remove_file(dir.join("w-m2.done")).unwrap();
    let (h4, log4) = store.load_open().into_iter().next().unwrap();
    let (w4, start4) = arena::restore(chain.as_ref(), maps(), h4, log4, store.clone()).await.unwrap();
    assert!(start4.sim.done());
    arena::drive_from(w4.clone(), chain.clone() as Arc<dyn ChainBridge>, key.clone(), Pacing::new(Duration::from_millis(1), false), start4).await;
    let sh = w4.shared.lock().unwrap();
    assert_eq!((sh.phase, sh.champion), (Phase::Ended, champ), "M2: a restored DONE World ends with its champion");
    drop(sh);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Review M3: a reveal refused `BadRevealHash`, `SessionInvalid` or `Unauthorized` is that seat playing AUTO, never a
/// beat error.
#[tokio::test(flavor = "current_thread")]
async fn m3_a_refused_reveal_plays_auto() {
    let chain = MockChain::new(maps());
    let key = SaltKey::for_tests(44);
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    let (beat, elig) = to_rush(&chain, &m, &key, &mut sim, 0, AGENTS).await;
    {
        let mut f = chain.faults.lock().unwrap();
        f.refuse_reveal.insert((beat, 0), ChainError::BadRevealHash);
        f.refuse_reveal.insert((beat, 1), ChainError::SessionInvalid);
        f.refuse_reveal.insert((beat, 2), ChainError::Unauthorized);
    }
    let mut chosen = [None; MAX_PLAYERS];
    for c in chosen.iter_mut().take(4) {
        *c = Some(Intent::new(code::TAKE_ROUTE, 0));
    }
    let r = run_beat(&chain, &m, &key, &mut sim, AGENTS, elig, beat, &chosen, |_, _| {}).await.unwrap();
    assert!(matches!(r.verify, Verify::Ok { .. }), "{:?}", r.verify);
    for s in 0..3 {
        assert_eq!(r.applied[s], Intent::AUTO.to_bytes(), "seat {s}");
    }
    assert_eq!(r.applied[3], [code::TAKE_ROUTE, 0]);
    assert_eq!(r.not_landed, vec![0, 1, 2]);
}

/// LOW: bridge-supplied data is validated. A World with an unknown map is refused (no panic at the next tick);
/// `cur_intents` the chain cannot hold are refused before the preview; a purchase list shorter than the cut is
/// re-read, never previewed with fewer drops.
#[tokio::test(flavor = "current_thread")]
async fn untrusted_chain_data_is_validated() {
    use arena_gateway::beat::BeatError;
    // an unknown map key
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(1), AGENTS));
    let mut b = sim.to_bytes();
    b[6] = 1; // round_index ≥ 1: the World steps on map_key
    b[7] = 200; // a map id the set does not have
    assert!(Sim::from_bytes(maps(), &b).is_none());
    assert!(!sim.reload(&b), "refused, the preview unchanged");
    // impossible cur_intents
    let chain = MockChain::new(maps());
    let key = SaltKey::for_tests(45);
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    chain.faults.lock().unwrap().corrupt_cur_intents = true;
    let e = run_beat(&chain, &m, &key, &mut sim, AGENTS, AGENTS, 0, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap_err();
    assert!(matches!(e, BeatError::BadChainIntents { slot: 0 }), "{e:?}");
    // a short purchase list: re-read
    let chain = MockChain::new(maps());
    let m = chain.create_match(&spec(4)).await.unwrap();
    let mut sim = Sim::new_match(maps(), MatchSetup::full(seed32(4), AGENTS));
    chain.buy_drop(&m, rush_core::drops::kind::LID_FRENZY).unwrap();
    chain.faults.lock().unwrap().short_drops_reads = 3;
    let r = run_beat(&chain, &m, &key, &mut sim, AGENTS, AGENTS, 0, &[None; MAX_PLAYERS], |_, _| {}).await.unwrap();
    assert_eq!((r.drop_cut, r.drops.len()), (1, 1));
    assert!(matches!(r.verify, Verify::Ok { .. }), "{:?}", r.verify);
}
