//! `arena-gateway` binary: reads the `ARENA_*` environment, loads the maps, picks the chain (mock or the W4 bridge)
//! and serves. Secrets come only from the environment and are never printed.
use arena_gateway::arena::Pacing;
use arena_gateway::auth::Secret;
use arena_gateway::chain::mock::MockChain;
use arena_gateway::commit::SaltKey;
use arena_gateway::config::Config;
use arena_gateway::http::{router, App};
use arena_gateway::sim::MapSet;
use std::sync::Arc;

fn die(msg: &str) -> ! {
    eprintln!("arena-gateway: {msg}");
    std::process::exit(2)
}

#[tokio::main]
async fn main() {
    let cfg = Config::from_env().unwrap_or_else(|e| die(&e));
    // FIN-01: a public key, logged in full so a changed key is visible in the logs
    match cfg.house_claim {
        Some(k) => eprintln!("arena-gateway: house seats carry claim key {} (house champion, operator-claimed)", arena_gateway::auth::bs58(&k)),
        None => eprintln!("arena-gateway: house seats carry no claim key (a house champion's receipt is NO_CROWN)"),
    }
    let salt = SaltKey::from_env().unwrap_or_else(|e| die(e));
    let service = Secret::from_env("ARENA_SERVICE_TOKEN").unwrap_or_else(|e| die(&e)).unwrap_or_else(|| die("ARENA_SERVICE_TOKEN is not set"));
    let maps = Arc::new(MapSet::load(&cfg.maps_dir).unwrap_or_else(|e| die(&format!("maps: {e}"))));
    let mut events = None;
    let chain: Arc<dyn arena_gateway::chain::ChainBridge> = match cfg.chain.as_str() {
        "mock" => Arc::new(MockChain::new(maps.clone())),
        _ => {
            let tok = Secret::from_env("ARENA_BRIDGE_TOKEN").unwrap_or_else(|e| die(&e)).unwrap_or_else(|| die("ARENA_CHAIN=bridge needs ARENA_BRIDGE_TOKEN"));
            let mut b = arena_gateway::chain::bridge::HttpBridge::new(cfg.bridge_url.as_deref().unwrap_or_default(), tok.clone());
            b.every = cfg.world_poll;
            if let Some(u) = &cfg.er_rpc_url {
                let mut r = arena_gateway::chain::rpc::RpcReader::new(u);
                r.every = cfg.world_poll;
                b.rpc = Some(r);
            }
            events = Some((b.sender(), tok));
            Arc::new(b)
        }
    };
    let pacing = Pacing::new(cfg.beat_deadline, std::env::var("ARENA_PACE").map(|v| v != "0").unwrap_or(true));
    let bind = cfg.bind.clone();
    let store = arena_gateway::store::Store::new(&cfg.state_dir).unwrap_or_else(|e| die(&format!("state dir: {e}")));
    let token = Secret::from_env("ARENA_TOKEN_SECRET").unwrap_or_else(|e| die(&e)).unwrap_or_else(|| die("ARENA_TOKEN_SECRET is not set"));
    let mut app = App::new(cfg, maps, chain, salt, service, token, pacing, Some(store));
    app.chain_events = events;
    let app = Arc::new(app);
    let (ok, bad) = arena_gateway::http::resume(&app).await;
    for e in &bad {
        eprintln!("arena-gateway: not resumed: {e}");
    }
    eprintln!("arena-gateway: resumed {} world(s)", ok.len());
    let l = tokio::net::TcpListener::bind(&bind).await.unwrap_or_else(|e| die(&format!("bind {bind}: {e}")));
    eprintln!("arena-gateway: listening on {bind} (chain: {})", app.cfg.chain);
    axum::serve(l, router(app)).await.unwrap_or_else(|e| die(&format!("serve: {e}")));
}
