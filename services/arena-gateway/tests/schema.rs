//! W2-0 contract: every example validates against stateview.json, stays under the size limits, and the schema
//! carries facts, not answers (AR-10).
use serde_json::Value;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn schema() -> Value {
    serde_json::from_str(&std::fs::read_to_string(root().join("schema/stateview.json")).unwrap()).unwrap()
}
fn validator() -> jsonschema::Validator {
    jsonschema::draft202012::new(&schema()).expect("schema compiles")
}
fn example(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(root().join("schema/examples").join(name)).unwrap()).unwrap()
}

#[test]
fn examples_validate_and_fit() {
    let v = validator();
    for e in ["player-final.json", "player-race.json", "caster.json"] {
        let x = example(e);
        let errs: Vec<String> = v.iter_errors(&x).map(|e| format!("{e} at {}", e.instance_path())).collect();
        assert!(errs.is_empty(), "{e}: {errs:#?}");
        let n = serde_json::to_vec(&x).unwrap().len();
        assert!(n <= 8 * 1024, "{e}: {n} bytes > 8 KB");
    }
}

#[test]
fn schema_rejects_extras_and_missing_fields() {
    let v = validator();
    let mut x = example("player-final.json");
    x["risk_score"] = Value::from(0.7);
    assert!(!v.is_valid(&x), "unknown top-level field accepted");
    let mut x = example("player-final.json");
    x["round_facts"]["final"]["safest_lid"] = Value::from(3);
    assert!(!v.is_valid(&x), "unknown round fact accepted");
    let mut x = example("player-final.json");
    x.as_object_mut().unwrap().remove("legal_intents");
    assert!(!v.is_valid(&x), "missing legal_intents accepted");
    let mut x = example("player-final.json");
    x["you"]["slot"] = Value::from(12);
    assert!(!v.is_valid(&x), "slot 12 accepted");
    let mut x = example("caster.json");
    x["you"] = example("player-final.json")["you"].clone();
    assert!(!v.is_valid(&x), "caster view with a player field accepted");
}

fn keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                out.push(k.clone());
                keys(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| keys(x, out)),
        _ => {}
    }
}

#[test]
fn facts_not_answers_and_no_credential_like_names() {
    // property names anywhere in the schema (AR-10, doc 04 §6)
    let mut k = Vec::new();
    keys(&schema(), &mut k);
    let banned = ["risk", "suggest", "recommend", "best", "advice", "should", "optimal", "safest", "danger"];
    let cred = ["secret", "token", "password", "salt", "private", "apikey", "api_key", "keypair", "seed_phrase"];
    for name in &k {
        let l = name.to_ascii_lowercase();
        for b in banned.iter().chain(cred.iter()) {
            assert!(!l.contains(b), "schema property name \"{name}\" contains \"{b}\"");
        }
    }
}
