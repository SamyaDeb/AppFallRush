//! Load client (W2b): N full all-agent matches in parallel against a running gateway, 12 seats acting over HTTP and
//! S spectator sockets per match; samples the gateway process (`ps`) for CPU and RSS. Run it under
//! `scripts/heavy-lock.sh` (8 GB machine). The gateway should run unpaced (`ARENA_PACE=0`) so this measures CPU, not
//! wall-clock pacing. With `ARENA_CHAIN=mock` the gateway also simulates the chain in-process (a second `Sim`), so
//! the report subtracts a separately measured preview-only cost to estimate the gateway alone.
//!
//!   arena-load --url 127.0.0.1:8790 --pid <gateway pid> --matches 4 --spectators 10
use arena_gateway::sim::{MapSet, MatchSetup, Sim};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn arg(name: &str, def: &str) -> String {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned()).unwrap_or_else(|| def.to_string())
}

fn ps(pid: &str) -> Option<(f64, f64)> {
    let o = std::process::Command::new("ps").args(["-o", "rss=,time=", "-p", pid]).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout);
    let mut it = s.split_whitespace();
    let rss_kb: f64 = it.next()?.parse().ok()?;
    let t = it.next()?; // [[dd-]hh:]mm:ss.ss
    let mut secs = 0.0;
    for p in t.split(':') {
        secs = secs * 60.0 + p.parse::<f64>().ok()?;
    }
    Some((rss_kb / 1024.0, secs))
}

async fn runner(c: reqwest::Client, base: String, token: String, world: String, seat: String, k0: usize) {
    let url = format!("http://{base}/internal/v1/worlds/{world}/seats/{seat}");
    for k in k0.. {
        let Ok(r) = c.get(format!("{url}/state")).bearer_auth(&token).send().await else { return };
        let Ok(s) = r.json::<Value>().await else { return };
        if s["status"] == "finished" || s["phase"] == "spectating" {
            return;
        }
        if s["phase"] != "decide" {
            tokio::time::sleep(Duration::from_millis(5)).await;
            continue;
        }
        let legal = s["legal_intents"].as_array().cloned().unwrap_or_default();
        if legal.is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
            continue;
        }
        let l = &legal[k % legal.len()];
        let rival = s["rivals"].as_array().and_then(|v| v.iter().find(|r| r["is_you"] == false && r["alive"] == true).map(|r| r["id"].clone()));
        let arg = match l["arg_kind"].as_str().unwrap_or("none") {
            "rival" => rival.unwrap_or(Value::Null),
            "region" => json!(["N", "CENTER", "SW", "E"][k % 4]),
            "route" => json!(["fast", "safe", "left", "right"][k % 4]),
            "side" => json!(["left", "right"][k % 2]),
            "shelf" => json!(["upper", "lower"][k % 2]),
            "star" => json!(["golden", "nearest", "far_side"][k % 3]),
            _ => Value::Null,
        };
        let _ = c.post(format!("{url}/act")).bearer_auth(&token).json(&json!({"intent": l["name"], "arg": arg})).send().await;
    }
}

async fn spectator(base: String, world: String, msgs: Arc<AtomicU64>, bytes: Arc<AtomicU64>) {
    let Ok((mut ws, _)) = tokio_tungstenite::connect_async(format!("ws://{base}/v1/watch/{world}?from_beat=0")).await else { return };
    while let Ok(Some(Ok(m))) = tokio::time::timeout(Duration::from_secs(120), ws.next()).await {
        if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
            msgs.fetch_add(1, Ordering::Relaxed);
            bytes.fetch_add(t.len() as u64, Ordering::Relaxed);
            if t.contains("\"kind\":\"champion\"") {
                return;
            }
        }
    }
}

#[tokio::main]
async fn main() {
    let base = arg("--url", "127.0.0.1:8790");
    let pid = arg("--pid", "");
    let n: usize = arg("--matches", "4").parse().unwrap();
    let spect: usize = arg("--spectators", "10").parse().unwrap();
    let maps_dir = arg("--maps", "../../maps");
    let token = std::env::var("ARENA_SERVICE_TOKEN").expect("ARENA_SERVICE_TOKEN (the gateway's) in the env");
    let c = reqwest::Client::new();
    let before = ps(&pid);
    let t0 = Instant::now();
    let mut worlds = Vec::new();
    for i in 0..n {
        let mut seed = [0u8; 32];
        seed[0] = 100 + i as u8;
        let w: Value = c.post(format!("http://{base}/internal/v1/worlds")).bearer_auth(&token).json(&json!({"rounds": "full", "seed": hex::encode(seed)})).send().await.unwrap().json().await.unwrap();
        worlds.push(w);
    }
    let (msgs, bytes) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
    let mut tasks = Vec::new();
    for w in &worlds {
        let id = w["id"].as_str().unwrap().to_string();
        for _ in 0..spect {
            tasks.push(tokio::spawn(spectator(base.clone(), id.clone(), msgs.clone(), bytes.clone())));
        }
        for (k, s) in w["seats"].as_array().unwrap().iter().enumerate() {
            tasks.push(tokio::spawn(runner(c.clone(), base.clone(), token.clone(), id.clone(), s["id"].as_str().unwrap().to_string(), k)));
        }
    }
    // sample the gateway while the matches run
    let peak = Arc::new(std::sync::Mutex::new(0f64));
    let sampler = {
        let (pid, peak) = (pid.clone(), peak.clone());
        tokio::spawn(async move {
            loop {
                if let Some((rss, _)) = ps(&pid) {
                    let mut p = peak.lock().unwrap();
                    *p = p.max(rss);
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
    };
    for t in tasks {
        let _ = t.await;
    }
    let wall = t0.elapsed().as_secs_f64();
    sampler.abort();
    let after = ps(&pid);
    // the matches as played
    let mut ticks = 0u64;
    let mut beats = 0u64;
    let mut verified = 0u64;
    let mut replays = Vec::new();
    for w in &worlds {
        let id = w["id"].as_str().unwrap();
        let rp: Value = c.get(format!("http://{base}/replay/{id}")).send().await.unwrap().json().await.unwrap();
        for b in rp["beats"].as_array().unwrap() {
            ticks += b["ticks"].as_u64().unwrap();
            beats += 1;
            verified += (b["verified"] == true) as u64;
        }
        replays.push(rp);
    }
    // preview-only cost: replay the same matches in this process, one core
    let maps = Arc::new(MapSet::load(std::path::Path::new(&maps_dir)).unwrap());
    let tp = Instant::now();
    for rp in &replays {
        let seed: [u8; 32] = hex::decode(rp["seed"].as_str().unwrap()).unwrap().try_into().unwrap();
        let mut sim = Sim::new_match(maps.clone(), MatchSetup::full(seed, rp["setup"]["agent_mask"].as_u64().unwrap() as u16));
        for b in rp["beats"].as_array().unwrap() {
            let raw = hex::decode(b["intents"].as_str().unwrap()).unwrap();
            sim.drops = hex::decode(b["drops"].as_str().unwrap()).unwrap();
            sim.drop_cut = b["drop_cut"].as_u64().unwrap() as usize;
            sim.set_records(core::array::from_fn(|s| [raw[2 * s], raw[2 * s + 1]]));
            sim.run_beat(|_, _| {});
        }
    }
    let preview_s = tp.elapsed().as_secs_f64();
    let cpu = match (before, after) {
        (Some(a), Some(b)) => b.1 - a.1,
        _ => f64::NAN,
    };
    let us_tick_total = cpu * 1e6 / ticks as f64;
    let us_tick_preview = preview_s * 1e6 / ticks as f64;
    // the gateway alone ≈ total − one mock Sim (same cost as the preview)
    let us_tick_gw = (us_tick_total - us_tick_preview).max(us_tick_preview);
    let report = json!({
        "matches": n, "spectators_per_match": spect, "seats_per_match": 12,
        "wall_s": (wall * 10.0).round() / 10.0, "beats": beats, "beats_verified": verified, "ticks": ticks,
        "gateway_cpu_s": (cpu * 100.0).round() / 100.0,
        "gateway_cpu_us_per_tick_incl_mock_chain": us_tick_total.round(),
        "gateway_cpu_ms_per_beat_incl_mock_chain": ((cpu * 1e3 / beats as f64) * 100.0).round() / 100.0,
        "preview_only_us_per_tick": us_tick_preview.round(),
        "gateway_alone_us_per_tick_est": us_tick_gw.round(),
        "gateway_peak_rss_mb": (*peak.lock().unwrap() * 10.0).round() / 10.0,
        "spectator_msgs": msgs.load(Ordering::Relaxed), "spectator_mb": bytes.load(Ordering::Relaxed) as f64 / 1e6,
        "realtime_matches_per_core_est": (1e6 / (30.0 * us_tick_gw)).floor(),
    });
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
