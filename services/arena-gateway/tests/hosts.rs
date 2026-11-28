//! H0: nothing of ours is hosted on fallrush.fun (the separate live game). The defaults are a non-routable placeholder,
//! no URL may name fallrush.fun, and a real-chain (bridge) gateway refuses to start on the placeholder watchUrl.
use arena_gateway::config::{check_hosts, Config, PLACEHOLDER_HOST};

fn bridge() -> Config {
    let mut c = Config::default();
    c.chain = "bridge".into();
    c.bridge_url = Some("http://127.0.0.1:8791".into());
    c.public_url = "https://gw.ours.example".into();
    c
}

#[test]
fn defaults_name_the_placeholder_not_the_live_game() {
    let c = Config::default();
    assert!(c.byte.watch_url.starts_with(PLACEHOLDER_HOST), "{}", c.byte.watch_url);
    assert!(c.byte.watch_url.ends_with("/arena/{{rid}}"), "{}", c.byte.watch_url);
    assert!(!c.byte.watch_url.contains("fallrush"));
    assert!(check_hosts(&c).is_ok(), "mock + defaults start");
}

#[test]
fn bridge_refuses_the_placeholder_watch_url() {
    let c = bridge();
    let e = check_hosts(&c).unwrap_err();
    assert!(e.contains("ARENA_BYTE_WATCH_URL"), "{e}");
    let mut ok = bridge();
    ok.byte.watch_url = "https://spectate.ours.example/arena/{{rid}}".into();
    assert!(check_hosts(&ok).is_ok());
}

#[test]
fn bridge_on_a_loopback_public_url_is_a_local_stack() {
    let mut c = bridge();
    c.public_url = "http://127.0.0.1:8930".into();
    assert!(check_hosts(&c).is_ok(), "R5 / W5 local stacks keep the placeholder");
    c.public_url = format!("{PLACEHOLDER_HOST}");
    assert!(check_hosts(&c).unwrap_err().contains("ARENA_PUBLIC_URL"));
}

#[test]
fn no_url_may_name_fallrush_fun_on_any_chain() {
    for chain in ["mock", "bridge"] {
        for (field, url) in [("watch", "https://fallrush.fun/arena/{{rid}}"), ("public", "https://arena.fallrush.fun"), ("bridge", "http://user@FallRush.Fun.:80/x"), ("er", "https://er.fallrush.fun")] {
            let mut c = bridge();
            c.chain = chain.into();
            c.byte.watch_url = "https://spectate.ours.example/arena/{{rid}}".into();
            match field {
                "watch" => c.byte.watch_url = url.into(),
                "public" => c.public_url = url.into(),
                "bridge" => c.bridge_url = Some(url.into()),
                _ => c.er_rpc_url = Some(url.into()),
            }
            let e = check_hosts(&c).expect_err(url);
            assert!(e.contains("fallrush.fun"), "{chain} {field}: {e}");
        }
    }
    // look-alikes are not the live domain
    let mut c = bridge();
    c.byte.watch_url = "https://notfallrush.fun.ours.example/arena/{{rid}}".into();
    assert!(check_hosts(&c).is_ok());
    c.byte.watch_url = "https://ours.example/fallrush.fun".into();
    assert!(check_hosts(&c).is_ok(), "a path is not a host");
}
