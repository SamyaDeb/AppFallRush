//! frames.md v1.1 (additive): `world_bytes` + real tick on `round_start`, `world_bytes` on `beat`, the derived event
//! kinds `bump` / `lid_open` / `near_miss` / `chaos`, and the `market` / `chaos` / `crown` / `radio` messages; the
//! caster view's odds (W5 R-7); the bridge-api v1.3 pushes they come from. The v1.0 client parsers (web
//! `frames.ts`, Unity Arena Core) read the committed fixture `schema/examples/frames-v1.1.jsonl` in their own tests.
use arena_gateway::arena::{self, ArenaWorld, NewWorld, Pacing, Rounds, Source, Submission};
use arena_gateway::chain::markets::{MarketSettled, MarketView};
use arena_gateway::chain::mock::MockChain;
use arena_gateway::chain::{wire, ChainBridge, ChainEvent, MatchKeys, TxRef};
use arena_gateway::commit::SaltKey;
use arena_gateway::sim::{MapSet, Sim};
use arena_gateway::spectate::{self, Deriver};
use base64::Engine;
use rush_core::bots::intent::Intent;
use rush_core::world::{World, MAX_PLAYERS};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

fn maps() -> Arc<MapSet> {
    Arc::new(MapSet::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps")).unwrap())
}
fn seed32(seed: u64) -> [u8; 32] {
    let mut s = [0u8; 32];
    s[..8].copy_from_slice(&seed.to_le_bytes());
    s
}
fn world_of(b64: &str) -> World {
    World::from_bytes(&base64::engine::general_purpose::STANDARD.decode(b64).unwrap()).expect("canonical World bytes")
}

/// A world run on the mock to the end, with every spectator message so far in publish order (`v`) and the channel
/// still collecting (`rx`: bridge pushes and spawned Markets polls may publish after the driver returned).
struct Run {
    w: Arc<ArenaWorld>,
    chain: Arc<MockChain>,
    v: Vec<Value>,
    rx: tokio::sync::mpsc::UnboundedReceiver<Arc<str>>,
}

/// Generous bound for event-driven waits (a loaded machine is slow; a missing message is a failure, not a delay).
const WAIT: Duration = Duration::from_secs(60);

impl Run {
    /// The first message matching `p`, already collected or collected now (panics after [`WAIT`]).
    async fn wait(&mut self, what: &str, p: impl Fn(&Value) -> bool) -> Value {
        if let Some(m) = self.v.iter().find(|m| p(m)) {
            return m.clone();
        }
        let until = tokio::time::Instant::now() + WAIT;
        loop {
            let m = match tokio::time::timeout_at(until, self.rx.recv()).await {
                Ok(Some(m)) => serde_json::from_str::<Value>(&m).unwrap(),
                _ => panic!("no {what} message within {WAIT:?}"),
            };
            self.v.push(m.clone());
            if p(&m) {
                return m;
            }
        }
    }
}

/// Runs a world on the mock to the end. `before` (bets, purchases, faults) runs after create and before the driver
/// starts: nothing races the driver. Returns once the `champion` event (the driver's last message) was collected.
async fn run_collect(id: &str, rounds: Rounds, seed: u64, before: impl FnOnce(&MockChain, &MatchKeys)) -> Run {
    let chain = Arc::new(MockChain::new(maps()));
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["bolt".to_string(), "nell".to_string()]);
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: id.into(), format: "league".into(), rounds, seats, seed: Some(seed32(seed)) }, 10_000, None).await.unwrap();
    before(chain.as_ref(), &w.m);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<Arc<str>>();
    let mut sub = w.spect.subscribe();
    tokio::spawn(async move {
        loop {
            match sub.recv().await {
                Ok((_, m)) => {
                    if tx.send(m).is_err() {
                        return;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => panic!("collector lagged by {n}"),
                Err(_) => return,
            }
        }
    });
    tokio::time::timeout(Duration::from_secs(600), arena::drive(w.clone(), chain.clone() as Arc<dyn ChainBridge>, Arc::new(SaltKey::for_tests(11)), Pacing::new(Duration::from_millis(1), false))).await.unwrap();
    let mut r = Run { w, chain, v: Vec::new(), rx };
    r.wait("champion", |m| m["t"] == "event" && m["kind"] == "champion").await;
    r
}

fn of<'a>(v: &'a [Value], t: &str) -> Vec<&'a Value> {
    v.iter().filter(|m| m["t"] == t).collect()
}
fn events<'a>(v: &'a [Value], kind: &str) -> Vec<&'a Value> {
    v.iter().filter(|m| m["t"] == "event" && m["kind"] == kind).collect()
}
/// The first frame after message `i`.
fn next_frame(v: &[Value], i: usize) -> &Value {
    v[i + 1..].iter().find(|m| m["t"] == "frame").expect("a frame follows")
}

/// Re-derives the v1.1 events of a whole match from its beat log alone (seed, intents, drop cuts), as `/replay`
/// does for frames.
fn rederive(w: &ArenaWorld) -> Vec<String> {
    let sh = w.shared.lock().unwrap();
    let mut sim = Sim::new_match(w.maps.clone(), w.setup);
    let mut out = Vec::new();
    for r in &sh.log {
        sim.drops = r.drops.clone();
        sim.drop_cut = r.drop_cut as usize;
        sim.set_records(r.intents);
        let mut d = Deriver::new(&sim.w, &w.maps);
        sim.run_beat(|s, _| out.extend(d.tick(s).iter().map(|e| e.to_string())));
    }
    out
}

const DERIVED: [&str; 4] = ["bump", "lid_open", "near_miss", "chaos"];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn full_match_round_start_beat_world_bytes_and_bumps() {
    let Run { w, v, .. } = run_collect("w-v11-full", Rounds::Full, 21, |_, _| {}).await;
    // round_start: the real tick (the next frame's), the World of that tick, mode / variant / round
    let rs: Vec<usize> = (0..v.len()).filter(|&i| v[i]["t"] == "event" && v[i]["kind"] == "round_start").collect();
    assert_eq!(rs.len(), 4, "4 rounds");
    let mut last_tick = 0;
    for (n, &i) in rs.iter().enumerate() {
        let e = &v[i];
        let tick = e["tick"].as_u64().unwrap();
        assert!(tick > last_tick, "real, increasing ticks (not 0)");
        last_tick = tick;
        assert_eq!(next_frame(&v, i)["tick"].as_u64().unwrap(), tick, "round_start's tick is its first frame's");
        let wb = world_of(e["world_bytes"].as_str().unwrap());
        assert_eq!(wb.tick as u64, tick);
        assert_eq!(wb.map_key as u64, e["map_key"].as_u64().unwrap());
        assert_eq!(e["round"].as_u64().unwrap(), n as u64 + 1);
        assert_eq!(e["variant"].as_u64().unwrap(), wb.variant as u64);
        assert_eq!(e["mode"], ["race", "survival", "skill", "final"][n]);
    }
    // every beat message carries the gate World (its tick; the beat's first frame is tick + 1)
    let beats: Vec<usize> = (0..v.len()).filter(|&i| v[i]["t"] == "beat").collect();
    assert!(beats.len() > 20);
    for &i in &beats {
        let b = &v[i];
        let wb = world_of(b["world_bytes"].as_str().expect("world_bytes on every beat message"));
        assert_eq!(wb.tick as u64, b["tick"].as_u64().unwrap());
        assert_eq!(next_frame(&v, i)["tick"].as_u64().unwrap(), wb.tick as u64 + 1);
        assert_eq!(next_frame(&v, i)["beat"], b["beat"]);
    }
    // bumps: two distinct actors, a then b, at a frame tick of the burst
    let bumps = events(&v, "bump");
    assert!(!bumps.is_empty(), "12 agents bump into each other somewhere in a league match");
    for b in &bumps {
        let (a, bb) = (b["a"].as_u64().unwrap(), b["b"].as_u64().unwrap());
        assert!(a < 12 && bb < 12 && a != bb);
    }
    // the Final derives lid events; their lids are valid indices into the frame nibbles
    let lid_ev: Vec<&Value> = v.iter().filter(|m| m["t"] == "event" && (m["kind"] == "lid_open" || m["kind"] == "near_miss")).collect();
    for e in &lid_ev {
        assert!(e["a"].as_u64().unwrap() < 12);
        assert!(e["lid"].as_u64().unwrap() < 225 * 4);
    }
    // derived events are a pure function of the beat log: the replay re-derives them byte for byte
    let streamed: Vec<String> = v.iter().filter(|m| m["t"] == "event" && DERIVED.contains(&m["kind"].as_str().unwrap_or(""))).map(|m| m.to_string()).collect();
    assert_eq!(rederive(&w), streamed);
    eprintln!("v1.1 full match: {} bumps, {} lid_open, {} near_miss", bumps.len(), events(&v, "lid_open").len(), events(&v, "near_miss").len());
    // derived kinds stay out of the global view `events` (≈ 100 bumps a match would push the knockouts out)
    assert!(w.shared.lock().unwrap().events.iter().all(|e| !spectate::DERIVED.iter().any(|k| e.starts_with(&format!("{k}:")))));
    // the snapshot names the schema (v stays 1)
    let snap = { let sh = w.shared.lock().unwrap(); arena_gateway::view::snapshot(&w, &sh) };
    assert_eq!(snap["v"], 1);
    assert_eq!(snap["schema"], "frames/1.1");
    assert!(snap.get("frames").is_none(), "no frames in the snapshot (the ring follows it)");
}

/// A deterministic bump: two players touching, one fast; again only after they parted by the release distance.
#[test]
fn bump_is_one_event_per_contact_and_names_the_faster_as_a() {
    let maps = maps();
    let mut sim = Sim::new_match(maps.clone(), arena_gateway::sim::MatchSetup::full(seed32(1), 0xFFF));
    // two players far apart (seed: no contact), then touching
    let p0 = sim.w.players[0].m.pos;
    sim.w.players[1].m.pos = rush_core::vec::IVec3::new(p0.x + 5000, p0.y, p0.z);
    let mut d = Deriver::new(&sim.w, &maps);
    sim.w.players[1].m.pos = rush_core::vec::IVec3::new(p0.x + 100, p0.y, p0.z);
    sim.w.players[1].m.vel = rush_core::vec::IVec3::new(-4000, 0, 0);
    let close = |e: &Vec<Value>| e.iter().filter(|x| x["kind"] == "bump" && (x["a"] == 1 || x["b"] == 1)).cloned().collect::<Vec<_>>();
    let e = close(&d.tick(&sim));
    assert_eq!(e.len(), 1, "{e:?}");
    assert_eq!((e[0]["a"].as_u64(), e[0]["b"].as_u64()), (Some(1), Some(0)), "the faster one bumped the other");
    assert!(close(&d.tick(&sim)).is_empty(), "the same contact: no second bump");
    // apart but inside the release band: still the same contact
    let r = sim.w.motor_config(&rush_core::config::MovementParams::default()).radius;
    sim.w.players[1].m.pos.x = p0.x + 2 * r + 100;
    assert!(close(&d.tick(&sim)).is_empty());
    sim.w.players[1].m.pos.x = p0.x + 100;
    assert!(close(&d.tick(&sim)).is_empty(), "never released");
    sim.w.players[1].m.pos.x = p0.x + 2 * r + spectate::BUMP_RELEASE_MM as i32 + 50;
    assert!(close(&d.tick(&sim)).is_empty());
    sim.w.players[1].m.pos.x = p0.x + 100;
    assert_eq!(close(&d.tick(&sim)).len(), 1, "a new contact after parting");
    // a pair already touching at the gate is not a bump of this beat
    let mut d2 = Deriver::new(&sim.w, &maps);
    assert!(close(&d2.tick(&sim)).is_empty());
}

/// Final-only with crowd bets and a Chaos Drop: market odds (messages, snapshot, caster view R-7), the chaos
/// message with its buyer, the chaos ingest event, the crown on settle and the vault Crown; then the fixture the
/// v1.0 parsers read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn final_only_markets_chaos_crown() {
    const BUYER: &str = "Buyer1111111111111111111111111111111111111";
    let mut run = run_collect("w-v11-final", Rounds::FinalOnly, 8, |c, m| {
        // the Qualify bets are placed first: with one `market` per Market a v1.0 client would end on them
        c.place_bet(m, 4, 2, 9_000_000);
        c.place_bet(m, 3, 1, 7_000_000);
        c.place_bet(m, 2, 0, 5_000_000);
        c.place_bet(m, 0, 0, 3_000_000);
        c.place_bet(m, 0, 1, 1_000_000);
        c.place_bet(m, 1, 2, 2_000_000);
        // a purchase before the start: cut at beat 0's advance, in the World from its first tick (deterministic)
        c.buy_drop_by(m, rush_core::drops::kind::LID_FRENZY, BUYER).unwrap();
    })
    .await;
    let (w, chain) = (run.w.clone(), run.chain.clone());
    // the crown on settle (the mock settles at DONE; the listener publishes it)
    let cr = run.wait("crown settled", |m| m["t"] == "crown" && m["stage"] == "settled").await;
    // the bridge's DropBought push (the one at purchase time came before the driver's listener existed)
    chain.push_event(ChainEvent::DropBought { m: w.m, index: 0, kind: rush_core::drops::kind::LID_FRENZY, by: BUYER.into(), tick: 0, beat_seen: Some(0) });
    run.wait("chaos", |m| m["t"] == "chaos").await;
    // a later bet moves the odds: the next Markets read publishes it (retried: a spawned poll may still hold the read)
    chain.place_bet(&w.m, 0, 1, 1_000_000);
    let until = tokio::time::Instant::now() + WAIT;
    loop {
        spectate::poll_markets(w.clone(), chain.clone() as Arc<dyn ChainBridge>, 10_000).await;
        while let Ok(m) = run.rx.try_recv() {
            run.v.push(serde_json::from_str(&m).unwrap());
        }
        if run.v.iter().any(|m| m["t"] == "market" && m["pool"] == "5000000") {
            break;
        }
        assert!(tokio::time::Instant::now() < until, "the later bet was never published");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let v = run.v.clone();
    // market messages: odds per seat id (numbers only), amounts as strings
    let mk = of(&v, "market");
    assert!(!mk.is_empty());
    let champ: Vec<&&Value> = mk.iter().filter(|m| m["market"] == "champion").collect();
    let first = champ[0];
    assert_eq!(first["k"], 0);
    assert_eq!(first["pool"], "4000000");
    // review 5: the caster view's chaos_queue (the drop is in the World by the end: empty) and its rule
    assert_eq!(cv_queue(&w), json!([]));
    assert_eq!(first["odds"][w.seat_id(0)], 1.333);
    assert_eq!(first["odds"][w.seat_id(1)], 4.0);
    assert!(first["odds"].as_object().unwrap().values().all(|x| x.is_number()));
    assert_eq!(champ.last().unwrap()["pool"], "5000000", "the later bet moved the odds");
    assert_eq!(champ.last().unwrap()["odds"][w.seat_id(1)], 2.5);
    // review 1: a v1.0 client keeps the odds of the last `market` message (web playback `odds = m.odds`, Unity
    // MatchState.OnMarket `Odds = m.Odds`): replayed through that rule, the Champion odds survive every beat
    let mut v10: Option<&Value> = None;
    for m in &v {
        if m["t"] == "market" {
            v10 = Some(&m["odds"]);
            assert_eq!(m["market"], "champion", "only the primary Market is a `market` message");
        }
    }
    assert_eq!(v10.unwrap(), &champ.last().unwrap()["odds"]);
    let book = of(&v, "market_book");
    assert_eq!(book.iter().map(|m| m["k"].as_u64().unwrap()).collect::<std::collections::BTreeSet<_>>(), [1, 2, 3, 4].into(), "the other Markets as market_book");
    assert_eq!(book.iter().find(|m| m["k"] == 1).unwrap()["odds"][w.seat_id(2)], 1.0);
    // caster view (W5 R-7) and snapshot carry the Champion odds
    let cv = arena_gateway::byte::caster_view(&w, "rid-1", None);
    assert_eq!(cv["odds"][w.seat_id(1)], 2.5);
    let snap = { let sh = w.shared.lock().unwrap(); arena_gateway::view::snapshot(&w, &sh) };
    assert_eq!(snap["odds"][w.seat_id(0)], 1.666);
    // chaos: the purchase (buyer, kind) and the tick it entered the World
    let ch = of(&v, "chaos");
    assert_eq!(ch.len(), 1, "{ch:?}");
    assert_eq!(ch[0]["buyer"], "Buyer1111111111111111111111111111111111111");
    assert_eq!(ch[0]["drop"], "lid_frenzy");
    assert_eq!(ch[0]["name"], "Lid Frenzy");
    let ing = events(&v, "chaos");
    assert_eq!(ing.len(), 1, "the drop entered the World once");
    assert_eq!(ing[0]["a"], 255);
    assert_eq!(ing[0]["at"].as_u64().unwrap(), ing[0]["tick"].as_u64().unwrap() + rush_core::drops::TELEGRAPH as u64, "trigger = ingest tick + 1 + TELEGRAPH");
    // the crown on settle: champion + finalize tx, once
    assert_eq!(of(&v, "crown").len(), 1);
    let champ_slot = w.shared.lock().unwrap().champion.unwrap();
    assert_eq!(cr["champion"], champ_slot);
    assert_eq!(cr["id"], w.seat_id(champ_slot as usize));
    assert!(cr["tx"].as_str().unwrap().starts_with("mock:settle"));
    // bridge pushes after the end: markets settled, the vault Crown
    chain.push_event(ChainEvent::MarketsSettled { m: w.m, markets: vec![MarketSettled { k: 0, status: Some(3), label: 1, refund: 0, winners: 1 << champ_slot, pool: 5_000_000, winning_stake: 3_000_000, bets: 3 }], txs: vec!["s1".into()] });
    chain.push_event(ChainEvent::CrownToVault { m: w.m, asset: "Asset111".into(), vault: "Vault111".into(), tx: TxRef("mint1".into()) });
    let after = vec![
        run.wait("market paid", |m| m["t"] == "market" && m["status"] == "paid").await,
        run.wait("crown vault", |m| m["t"] == "crown" && m["stage"] == "vault").await,
    ];
    assert_eq!(after[0]["t"], "market");
    assert_eq!(after[0]["status"], "paid");
    assert_eq!(after[0]["winners"], json!([w.seat_id(champ_slot as usize)]));
    assert_eq!(after[0]["refund"], false);
    assert_eq!(after[1], json!({"t": "crown", "stage": "vault", "asset": "Asset111", "vault": "Vault111", "tx": "mint1", "champion": champ_slot, "id": w.seat_id(champ_slot as usize), "name": w.seats[champ_slot as usize].name}));

    // the fixture for the v1.0 parsers: one of each v1.1 shape, from this run
    let mut fx: Vec<Value> = Vec::new();
    let pick = |p: &dyn Fn(&Value) -> bool| v.iter().find(|m| p(m)).cloned();
    fx.push(snap.clone());
    for p in [
        &(|m: &Value| m["t"] == "event" && m["kind"] == "round_start") as &dyn Fn(&Value) -> bool,
        &|m: &Value| m["t"] == "beat",
        &|m: &Value| m["t"] == "frame" && m.get("lids").is_some(),
        &|m: &Value| m["t"] == "market",
        &|m: &Value| m["t"] == "market_book",
        &|m: &Value| m["t"] == "chaos",
        &|m: &Value| m["t"] == "event" && m["kind"] == "chaos",
        &|m: &Value| m["t"] == "event" && m["kind"] == "lid_open",
        &|m: &Value| m["t"] == "event" && m["kind"] == "near_miss",
        &|m: &Value| m["t"] == "crown",
    ] {
        if let Some(m) = pick(p) {
            fx.push(m);
        }
    }
    fx.push(after[0].clone());
    fx.push(after[1].clone());
    fx.push(json!({"t": "event", "tick": 1234, "kind": "bump", "a": 3, "b": 5}));
    fx.push(spectate::radio(7, 1, &w.seat_id(1), "Nell clings on!"));
    check_fixture(&fx);
}

/// `schema/examples/frames-v1.1.jsonl`: written with `ARENA_WRITE_FIXTURES=1`; otherwise every committed line must
/// have a live counterpart of the same type (t + kind/stage) with the same keys.
fn check_fixture(live: &[Value]) {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/examples/frames-v1.1.jsonl");
    let key = |m: &Value| format!("{}:{}", m["t"].as_str().unwrap_or(""), m["kind"].as_str().or(m["stage"].as_str()).or(m["status"].as_str()).unwrap_or(""));
    let _ = &key;
    let shorten = |m: &Value| {
        let mut m = m.clone();
        for k in ["world_bytes"] {
            if m.get(k).is_some() {
                m[k] = Value::from(m[k].as_str().unwrap().to_string());
            }
        }
        m
    };
    if std::env::var("ARENA_WRITE_FIXTURES").is_ok() {
        let s: String = live.iter().map(|m| shorten(m).to_string() + "\n").collect();
        std::fs::write(&p, s).unwrap();
        return;
    }
    let committed = std::fs::read_to_string(&p).expect("committed fixture (ARENA_WRITE_FIXTURES=1 cargo test --test frames_v11)");
    for line in committed.lines() {
        let c: Value = serde_json::from_str(line).unwrap();
        let l = live.iter().find(|m| key(m) == key(&c)).unwrap_or_else(|| panic!("no live {} message", key(&c)));
        let ks = |m: &Value| m.as_object().unwrap().keys().cloned().collect::<std::collections::BTreeSet<_>>();
        assert_eq!(ks(&c), ks(l), "{}: same keys as the gateway sends now", key(&c));
    }
}

/// radio: the house agents' `say` lines of the beat (moderated by the house runner); Byte seats' lines are not
/// broadcast.
#[tokio::test(flavor = "current_thread")]
async fn radio_carries_house_say_lines_only() {
    let chain = Arc::new(MockChain::new(maps()));
    let mut seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["bolt".to_string()]);
    seats[1].kind = arena_gateway::roster::Kind::Byte;
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: "w-radio".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed32(2)) }, 10_000, None).await.unwrap();
    let sub = |say: &str| Some(Submission { intent: Intent::AUTO, source: Source::Llm, say: Some(say.into()), thought: None, key: ("auto".into(), None), hold: 0 });
    let mut subs: Vec<Option<Submission>> = vec![None; MAX_PLAYERS];
    subs[0] = sub("Coming through!");
    subs[1] = sub("byte line");
    let mut rx = w.spect.subscribe();
    spectate::after_beat(&w, 4, &subs, &[]);
    let (_, m) = rx.try_recv().unwrap();
    let m: Value = serde_json::from_str(&m).unwrap();
    assert_eq!(m, json!({"t": "radio", "beat": 4, "slot": 0, "from": w.seat_id(0), "text": "Coming through!"}));
    assert!(rx.try_recv().is_err(), "the Byte seat's line is not broadcast; no markets (none opened)");
}

/// bridge-api v1.3 pushes: the JSON shapes of markets.md §9.3 parse, and every new event round-trips.
#[test]
fn v13_bridge_events_parse_and_round_trip() {
    let m = MatchKeys { arena: [1; 32], match_: [2; 32] };
    let wm = serde_json::to_value(wire::WireMatch::of(&m)).unwrap();
    let docs = [
        json!({"kind": "MarketsOpened", "m": wm, "tx": "sig", "markets": ["a", "b", "c", "d", "e"], "drop_queue": "dq"}),
        json!({"kind": "DropBought", "m": wm, "index": 0, "kind_id": 2, "by": "Wal", "tick": 5123, "beat_seen": 41}),
        json!({"kind": "MarketsSettled", "m": wm, "markets": [{"k": 0, "status": 3, "label": 1, "refund": 0, "winners": 8, "pool": "5000000", "winning_stake": "3000000", "bets": 3}, {"k": 1, "status": null}], "txs": ["s"]}),
        json!({"kind": "CrownToVault", "m": wm, "asset": "A", "vault": "V", "tx": "t"}),
        json!({"kind": "EconCommitted", "m": wm, "txs": ["x"], "topup": "", "accounts": []}),
    ];
    for d in &docs {
        let e = wire::event_of(d).unwrap_or_else(|| panic!("{d}"));
        assert_eq!(wire::event_of(&wire::event_json(&e)), Some(e.clone()), "{d}");
    }
    assert!(matches!(wire::event_of(&docs[1]), Some(ChainEvent::DropBought { index: 0, kind: 2, tick: 5123, beat_seen: Some(41), .. })));
    match wire::event_of(&docs[2]) {
        Some(ChainEvent::MarketsSettled { markets, .. }) => {
            assert_eq!(markets[0].pool, 5_000_000);
            assert_eq!(markets[1].status, None);
        }
        e => panic!("{e:?}"),
    }
}

/// The Market account decoder (markets.md §3.1 offsets) and the odds rule (`pool / stake`, 3 decimals, down).
#[test]
fn market_account_decodes_and_prices() {
    let mut mk = MarketView { k: 0, match_account: [9; 32], pool: 7_000_000, status: 1, n_bets: 3, ..Default::default() };
    mk.stake[2] = 3_000_000;
    mk.stake[5] = 4_000_000;
    let mut b = mk.encode();
    b.extend(vec![0u8; 64 * 48]); // the bet records (3,288 B account)
    assert_eq!(b.len(), 3288);
    let d = MarketView::decode(0, &b).unwrap();
    assert_eq!(d, mk);
    assert_eq!(d.odds(2), Some(2.333));
    assert_eq!(d.odds(5), Some(1.75));
    assert_eq!(d.odds(0), None);
    assert!(MarketView::decode(0, &b[..215]).is_none());
    let msg = spectate::market(|s| format!("seat-{s}"), 3, &d, true);
    assert_eq!(msg["odds"], json!({"seat-2": 2.333, "seat-5": 1.75}));
    assert_eq!(msg["status"], "open");
    assert!(msg.get("winners").is_none());
}


/// W5 R-6: the bumped seat's player view says who bumped it (`bumped_by: <id>`, the schema example's line), the
/// bumper's says `bumped: <id>`; only the last resolved beat's.
#[tokio::test(flavor = "current_thread")]
async fn player_view_names_who_bumped_you() {
    let chain = Arc::new(MockChain::new(maps()));
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["bolt".to_string()]);
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: "w-r6".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed32(2)) }, 10_000, None).await.unwrap();
    w.shared.lock().unwrap().moves = 6; // beats 0..=5 resolved
    let out = [json!({"t": "event", "tick": 900, "kind": "bump", "a": 1, "b": 3}), json!({"t": "event", "tick": 901, "kind": "near_miss", "a": 3, "lid": 4})];
    spectate::after_beat(&w, 5, &[], &out);
    spectate::after_beat(&w, 4, &[], &[json!({"t": "event", "tick": 800, "kind": "bump", "a": 2, "b": 3})]);
    let v = arena_gateway::view::player(&w, 3, None, None);
    let ev: Vec<&str> = v["events"].as_array().unwrap().iter().map(|e| e.as_str().unwrap()).collect();
    assert_eq!(ev, [format!("bumped_by: {}", w.seat_id(1)), format!("near_miss: {}", w.seat_id(3))]);
    let v1 = arena_gateway::view::player(&w, 1, None, None);
    assert!(v1["events"].as_array().unwrap().iter().any(|e| e == &json!(format!("bumped: {}", w.seat_id(3)))));
    assert!(arena_gateway::view::player(&w, 0, None, None)["events"].as_array().unwrap().is_empty());
}

/// The HTTP bridge client reads the 5 Markets that the bridge's `MarketsOpened` named, from the rollup RPC
/// (`getMultipleAccounts`), and keeps only this match's.
#[tokio::test(flavor = "current_thread")]
async fn http_bridge_reads_markets_named_by_markets_opened() {
    use axum::{routing::post, Json, Router};
    use base64::Engine;
    let m = MatchKeys { arena: [1; 32], match_: [2; 32] };
    let mut champ = MarketView { k: 0, match_account: m.match_, pool: 2_000_000, status: 1, ..Default::default() };
    champ.stake[4] = 2_000_000;
    let other = MarketView { k: 1, match_account: [7; 32], pool: 9, status: 1, ..Default::default() };
    let data = [champ.encode(), other.encode()];
    let app = Router::new().route("/", post(move |Json(rq): Json<Value>| {
        let data = data.clone();
        async move {
            let keys = rq["params"][0].as_array().unwrap().clone();
            let value: Vec<Value> = keys.iter().map(|k| match k.as_str().unwrap() {
                "mk0" => json!({"data": [base64::engine::general_purpose::STANDARD.encode(&data[0]), "base64"]}),
                "mk1" => json!({"data": [base64::engine::general_purpose::STANDARD.encode(&data[1]), "base64"]}),
                _ => Value::Null,
            }).collect();
            Json(json!({"jsonrpc": "2.0", "id": 1, "result": {"context": {"slot": 5}, "value": value}}))
        }
    }));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    let mut b = arena_gateway::chain::bridge::HttpBridge::new("http://127.0.0.1:1", arena_gateway::auth::Secret::new(b"bridge-token-0123456789abcdef"));
    assert!(b.markets(&m).await.unwrap().is_empty(), "no rollup reader: none");
    b.rpc = Some(arena_gateway::chain::rpc::RpcReader::new(&format!("http://{addr}/")));
    assert!(b.markets(&m).await.unwrap().is_empty(), "no MarketsOpened yet: none");
    b.ingest(ChainEvent::MarketsOpened { m, markets: ["mk0", "mk1", "mk2", "mk3", "mk4"].map(String::from).to_vec(), drop_queue: "dq".into(), tx: TxRef("t".into()) });
    let got = b.markets(&m).await.unwrap();
    assert_eq!(got, vec![champ], "only this match's Market, decoded");
    assert_eq!(got[0].odds(4), Some(1.0));
}

fn cv_queue(w: &ArenaWorld) -> Value {
    arena_gateway::byte::caster_view(w, "rid-q", None)["chaos_queue"].clone()
}

/// Review 5: `chaos_queue` lists the purchases the World does not hold yet, with drop, name and buyer.
#[test]
fn chaos_queue_lists_purchases_not_in_the_world_yet() {
    let mut st = spectate::SpectState::default();
    st.drops.push(spectate::ChaosBuy { index: 0, kind: 1, by: "W1".into(), beat_seen: Some(3) });
    st.drops.push(spectate::ChaosBuy { index: 1, kind: 3, by: "W2".into(), beat_seen: Some(5) });
    assert_eq!(st.chaos_queue(0), json!([{"index": 0, "drop": "lid_frenzy", "name": "Lid Frenzy", "buyer": "W1"}, {"index": 1, "drop": "wind_gust", "name": "Wind Gust", "buyer": "W2"}]));
    assert_eq!(st.chaos_queue(1), json!([{"index": 1, "drop": "wind_gust", "name": "Wind Gust", "buyer": "W2"}]));
    assert_eq!(st.chaos_queue(2), json!([]));
}

/// Review 2: the Markets read is off the beat's critical path: a rollup RPC that hangs on every read does not slow
/// the match (one read in flight at a time, dropped after 250 ms).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_slow_markets_read_does_not_delay_the_beats() {
    let t0 = std::time::Instant::now();
    let Run { w, chain, .. } = run_collect("w-v11-slow", Rounds::FinalOnly, 8, |c, m| {
        c.faults.lock().unwrap().markets_latency = Some(Duration::from_secs(5));
        c.place_bet(m, 0, 0, 1_000_000);
    })
    .await;
    let (beats, took) = (w.shared.lock().unwrap().moves, t0.elapsed());
    assert!(beats > 30, "{beats} beats");
    // awaited in the beat (the old path: ≥ 1 s per beat even with its timeout) this match takes > 60 s; off the
    // path it takes ~1–2 s. The bound only has to separate the two, with room for a loaded machine.
    assert!(took < Duration::from_secs(beats as u64 / 2), "{beats} beats took {took:?}");
    let until = std::time::Instant::now() + WAIT;
    while chain.called("markets") == 0 {
        assert!(std::time::Instant::now() < until, "the Markets were never read");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Review 3: the v1.1 listener stops when the world is aborted (no task keeps the world alive).
#[tokio::test(flavor = "current_thread")]
async fn listener_stops_when_the_world_is_aborted() {
    let chain = Arc::new(MockChain::new(maps()));
    let seats = arena_gateway::roster::fill(&[], arena_gateway::config::SeatFill::House, 12, &["bolt".to_string()]);
    let w = arena::create(chain.as_ref(), maps(), NewWorld { id: "w-listen".into(), format: "league".into(), rounds: Rounds::Full, seats, seed: Some(seed32(2)) }, 10_000, None).await.unwrap();
    let h = tokio::spawn(spectate::listen(w.clone(), chain.subscribe()));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(Arc::strong_count(&w), 2);
    w.aborted.send_replace(true);
    tokio::time::timeout(WAIT, h).await.expect("the listener exits").unwrap();
    assert_eq!(Arc::strong_count(&w), 1);
}

/// Review 5: `lid_open` / `near_miss` meaning, scripted on a real Lid Flip tick: the player standing on a lid that
/// flips gets `lid_open {a, lid}`; one that stepped off it to a solid lid within 0.5 s gets `near_miss {a, lid}`;
/// a player elsewhere gets nothing.
#[test]
fn lid_open_and_near_miss_name_the_actor_and_the_lid() {
    use rush_core::hazards::defs::HazardType;
    use rush_core::hazards::lid::{lid_solid, LidState};
    let maps = maps();
    let mut sim = Sim::new_match(maps.clone(), arena_gateway::sim::MatchSetup { seed: seed32(8), agent_mask: 0b111, final_alive: Some(0b111) });
    let st = |l: &[u8], i: usize| LidState::from_u8((l[i / 2] >> ((i & 1) * 4)) & 0xF);
    // the first tick where a lid of grid 0 flips open
    let (prev, next, lid) = loop {
        let prev = sim.w;
        let a = arena_gateway::frames::lids(&prev, &maps);
        sim.tick();
        assert!(sim.w.tick < 30 * 120, "a lid flips within 2 min");
        if let (Some(a), Some(b)) = (a, arena_gateway::frames::lids(&sim.w, &maps)) {
            if let Some(i) = (0..a.len().min(b.len()) * 2).find(|&i| lid_solid(st(&a, i)) && st(&b, i) == LidState::Flipped) {
                break (prev, sim.w, i);
            }
        }
    };
    let cur = arena_gateway::frames::lids(&next, &maps).unwrap();
    let b = maps.by_id(arena_gateway::sim::map_id_of(&next)).unwrap();
    let map = rush_core::mapblob::MapView::new(b).unwrap();
    let d = next.hazards(&map).lid_grid(0);
    assert!(lid < d.count() as usize && next.hazards(&map).count(HazardType::LidFlip) >= 1);
    let solid = (0..d.count() as usize).find(|&i| i != lid && lid_solid(st(&cur, i))).unwrap();
    let at = |w: &mut World, slot: usize, l: usize| {
        let (x, _, z) = d.lid_center(l as i32);
        w.players[slot].m.pos = rush_core::vec::IVec3::new(x, d.top, z);
        w.players[slot].m.flags &= !rush_core::motor::flag::RESPAWNING;
    };
    let far = (0..d.count() as usize).rev().find(|&i| i != lid && i != solid && lid_solid(st(&cur, i))).unwrap();
    // seed: slot 0 on the lid, slot 1 on it too (it steps off next), slot 2 elsewhere
    let mut w0 = prev;
    at(&mut w0, 0, lid);
    at(&mut w0, 1, lid);
    at(&mut w0, 2, far);
    sim.w = w0;
    let mut der = Deriver::new(&sim.w, &maps);
    // slot 1 steps to a solid lid (same lid states: nothing flips yet)
    let mut w1 = prev;
    at(&mut w1, 0, lid);
    at(&mut w1, 1, solid);
    at(&mut w1, 2, far);
    sim.w = w1;
    assert!(der.tick(&sim).iter().all(|e| e["kind"] != "lid_open" && e["kind"] != "near_miss"));
    // the lid flips
    let mut w2 = next;
    at(&mut w2, 0, lid);
    at(&mut w2, 1, solid);
    at(&mut w2, 2, far);
    sim.w = w2;
    let ev: Vec<Value> = der.tick(&sim).into_iter().filter(|e| e["kind"] == "lid_open" || e["kind"] == "near_miss").collect();
    assert_eq!(ev, vec![json!({"t": "event", "tick": next.tick, "kind": "lid_open", "a": 0, "lid": lid}), json!({"t": "event", "tick": next.tick, "kind": "near_miss", "a": 1, "lid": lid})]);
}
