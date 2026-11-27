//! program-gated.md v1.1 §8: the event byte layouts (frozen), checked against the committed IDL
//! (`schema/idl/fall_rush_arena.json` = `docs/arena/interfaces/fall_rush_arena.json` at `arena-w3` `998bf93`).
use arena_gateway::chain::events::{decode, decode_log, disc, encode, ProgramEvent, NAMES, SIZES};
use arena_gateway::chain::wire::{event_of, WireMatch};
use arena_gateway::chain::{ChainEvent, MatchKeys, TxRef};
use base64::Engine;
use serde_json::{json, Value};

fn idl() -> Value {
    serde_json::from_str(&std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("schema/idl/fall_rush_arena.json")).unwrap()).unwrap()
}

fn size_of(t: &Value) -> usize {
    match t {
        Value::String(s) => match s.as_str() {
            "u8" | "i8" | "bool" => 1,
            "u16" | "i16" => 2,
            "u32" | "i32" => 4,
            "u64" | "i64" => 8,
            "pubkey" => 32,
            x => panic!("unexpected type {x}"),
        },
        Value::Object(o) if o.contains_key("array") => size_of(&o["array"][0]) * o["array"][1].as_u64().unwrap() as usize,
        x => panic!("unexpected type {x}"),
    }
}

#[test]
fn layouts_and_discriminators_match_the_idl() {
    let d = idl();
    let types: Vec<&Value> = d["types"].as_array().unwrap().iter().collect();
    for (i, name) in NAMES.iter().enumerate() {
        let ev = d["events"].as_array().unwrap().iter().find(|e| e["name"] == *name).unwrap_or_else(|| panic!("{name} not in the IDL"));
        let want: Vec<u8> = ev["discriminator"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap() as u8).collect();
        assert_eq!(disc(name).to_vec(), want, "{name}: sha256(\"event:{name}\")[..8] = the IDL's discriminator");
        let fields = types.iter().find(|t| t["name"] == *name).unwrap()["type"]["fields"].as_array().unwrap();
        let size: usize = fields.iter().map(|f| size_of(&f["type"])).sum();
        assert_eq!(size, SIZES[i], "{name}: IDL payload size");
    }
    // the field order the decoder reads (v1.1 §8 table)
    let order = |n: &str| -> Vec<String> { types.iter().find(|t| t["name"] == n).unwrap()["type"]["fields"].as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap().to_string()).collect() };
    assert_eq!(order("GatedStart"), ["arena", "match_account", "agent_mask", "core_version", "window_slots", "deadline_slot"]);
    assert_eq!(order("IntentCommitted"), ["arena", "beat", "slot", "commit"]);
    assert_eq!(order("IntentRevealed"), ["arena", "beat", "slot", "code", "arg"]);
    assert_eq!(order("BeatAdvanced"), ["arena", "beat", "start_tick", "deadline_slot", "live_mask", "auto_mask", "intents", "drop_cut"]);
    assert_eq!(order("GateReached"), ["arena", "beat", "tick"]);
}

fn samples() -> Vec<ProgramEvent> {
    let a = [7u8; 32];
    vec![
        ProgramEvent::GatedStart { arena: a, match_: [8; 32], agent_mask: 0xFFF, core_version: 3, window_slots: 250, deadline_slot: 123_456_789 },
        ProgramEvent::IntentCommitted { arena: a, beat: 41, slot: 11, commit: [0xAB; 32] },
        ProgramEvent::IntentRevealed { arena: a, beat: 41, slot: 11, code: 14, arg: -1 },
        ProgramEvent::BeatAdvanced { arena: a, beat: 42, start_tick: 4_321, deadline_slot: 9_999, live_mask: 0x0F0F, auto_mask: 3, intents: core::array::from_fn(|s| [s as u8, 0xFF]), drop_cut: 1 },
        ProgramEvent::GateReached { arena: a, beat: 42, tick: 4_380 },
    ]
}

#[test]
fn round_trip_exact_sizes_and_log_lines() {
    for (i, e) in samples().iter().enumerate() {
        let b = encode(e);
        assert_eq!(b.len(), 8 + SIZES[i]);
        assert_eq!(decode(&b).as_ref(), Some(e));
        let line = format!("Program data: {}", base64::engine::general_purpose::STANDARD.encode(&b));
        assert_eq!(decode_log(&line).as_ref(), Some(e));
        // one byte more or less is refused (frozen layout)
        assert_eq!(decode(&b[..b.len() - 1]), None);
        assert_eq!(decode(&[b.clone(), vec![0]].concat()), None);
    }
    assert_eq!(decode_log("Program data: AAAAAAAAAAAAAAAA"), None, "another event / program");
    // the field offsets of v1.1 §8: BeatAdvanced drop_cut at 76, intents at 52; GatedStart deadline_slot at 72
    let b = encode(&samples()[3]);
    assert_eq!(b[8 + 76], 1);
    assert_eq!(&b[8 + 52..8 + 54], &[0, 0xFF]);
    let g = encode(&samples()[0]);
    assert_eq!(u64::from_le_bytes(g[8 + 72..8 + 80].try_into().unwrap()), 123_456_789);
}

#[test]
fn raw_program_logs_become_chain_events() {
    let m = MatchKeys { arena: [7; 32], match_: [8; 32] };
    let wm = serde_json::to_value(WireMatch::of(&m)).unwrap();
    let line = format!("Program data: {}", base64::engine::general_purpose::STANDARD.encode(encode(&samples()[3])));
    let e = event_of(&json!({"kind": "ProgramData", "m": wm, "data": line, "tx": "5Kx"})).unwrap();
    match e {
        ChainEvent::BeatAdvanced { beat, start_tick, drop_cut, tx, .. } => assert_eq!((beat, start_tick, drop_cut, tx), (42, 4_321, 1, TxRef("5Kx".into()))),
        x => panic!("{x:?}"),
    }
    // another arena's log is ignored; GatedStart carries no seed, so it is not a gateway event
    let other = MatchKeys { arena: [9; 32], match_: [8; 32] };
    assert!(event_of(&json!({"kind": "ProgramData", "m": serde_json::to_value(WireMatch::of(&other)).unwrap(), "data": line})).is_none());
    let gs = format!("Program data: {}", base64::engine::general_purpose::STANDARD.encode(encode(&samples()[0])));
    assert!(event_of(&json!({"kind": "ProgramData", "m": wm, "data": gs})).is_none());
}
