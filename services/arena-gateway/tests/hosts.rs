//! H0 + FIN-07: fallrush.fun is the separate live game. The one exception is our own host, exactly
//! `https://app.fallrush.fun` (https / wss, public / watch URL only); the apex, `www.` and every other subdomain stay
//! refused. A real-chain (bridge) gateway refuses to start on the non-routable placeholder.
use arena_gateway::config::{check_hosts, host_of, is_app_url, Config, APP_URL, PLACEHOLDER_HOST};

fn bridge() -> Config {
    let mut c = Config::default();
    c.chain = "bridge".into();
    c.bridge_url = Some("http://127.0.0.1:8791".into());
    c.public_url = "https://gw.ours.example".into();
    c
}

#[test]
fn defaults_name_our_app_host() {
    let c = Config::default();
    assert_eq!(c.byte.watch_url, format!("{APP_URL}/arena/{{{{rid}}}}"));
    assert_eq!(APP_URL, "https://app.fallrush.fun");
    assert!(check_hosts(&c).is_ok(), "mock + defaults start");
    let mut b = bridge();
    b.public_url = APP_URL.into();
    assert!(check_hosts(&b).is_ok(), "bridge on app.fallrush.fun + the default watchUrl starts");
}

#[test]
fn bridge_refuses_the_placeholder_watch_url() {
    let mut c = bridge();
    c.byte.watch_url = format!("{PLACEHOLDER_HOST}/arena/{{{{rid}}}}");
    let e = check_hosts(&c).unwrap_err();
    assert!(e.contains("ARENA_BYTE_WATCH_URL"), "{e}");
    let mut ok = bridge();
    ok.byte.watch_url = "https://spectate.ours.example/arena/{{rid}}".into();
    assert!(check_hosts(&ok).is_ok());
}

#[test]
fn only_an_explicit_local_stack_on_loopback_keeps_the_placeholder() {
    for public in ["http://127.0.0.1:8930", "http://localhost:8930", "http://localhost.:8930", "http://[::1]:8930"] {
        let mut c = bridge();
        c.byte.watch_url = format!("{PLACEHOLDER_HOST}/arena/{{{{rid}}}}");
        c.public_url = public.into();
        assert!(check_hosts(&c).unwrap_err().contains("ARENA_BYTE_WATCH_URL"), "{public}: loopback alone is not a local stack");
        c.local_stack = true;
        assert!(check_hosts(&c).is_ok(), "{public} + ARENA_LOCAL_STACK=1 (R5 / W5 local)");
    }
    let mut c = bridge();
    c.byte.watch_url = format!("{PLACEHOLDER_HOST}/arena/{{{{rid}}}}");
    c.local_stack = true;
    assert!(check_hosts(&c).unwrap_err().contains("ARENA_BYTE_WATCH_URL"), "ARENA_LOCAL_STACK=1 on a public host does not exempt");
    c.public_url = PLACEHOLDER_HOST.into();
    assert!(check_hosts(&c).unwrap_err().contains("ARENA_PUBLIC_URL"));
}

#[test]
fn host_of_is_strict() {
    assert_eq!(host_of("https://Ours.Example.:443/x?y#z").unwrap(), "ours.example");
    assert_eq!(host_of("wss://u:p@ours.example/v1/watch/x").unwrap(), "ours.example");
    assert_eq!(host_of("http://[::1]:8790").unwrap(), "::1");
    for bad in [
        "//fallrush.fun/x",                   // scheme-relative: no scheme
        "fallrush.fun",                       // no scheme
        "ftp://ours.example",                 // other scheme
        "https://fallrush.fun\\@ours.example", // backslash
        "https://fallrush.fun @ours.example", // whitespace
        "https://ours.example/\t",
        "https://fallrush\u{FF0E}fun",       // fullwidth dot
        "https://fallrush\u{3002}fun",       // ideographic full stop
        "https://xn--ours\u{00E9}.example",  // non-ASCII
        "https://fallrush%2Efun/x",           // percent-encoded host
        "https:///x",                         // empty host
        "https://@:443/x",
    ] {
        assert!(host_of(bad).is_err(), "{bad:?} must be refused");
    }
}

#[test]
fn check_hosts_refuses_unparseable_urls_on_any_chain() {
    for chain in ["mock", "bridge"] {
        for url in ["//fallrush.fun/x", "https://fallrush.fun\\@ours.example", "https://fallrush\u{FF0E}fun/arena/{{rid}}"] {
            let mut c = bridge();
            c.chain = chain.into();
            c.byte.watch_url = url.into();
            let e = check_hosts(&c).expect_err(url);
            assert!(e.starts_with("ARENA_BYTE_WATCH_URL "), "{chain} {url:?}: {e}");
        }
    }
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

#[test]
fn only_app_fallrush_fun_over_https_or_wss_is_allowed() {
    for url in ["https://app.fallrush.fun", "https://APP.FallRush.Fun./", "https://app.fallrush.fun:443/v1", "wss://app.fallrush.fun/relay"] {
        assert!(is_app_url(url), "{url}");
        for chain in ["mock", "bridge"] {
            let mut c = bridge();
            c.chain = chain.into();
            c.public_url = url.into();
            c.byte.watch_url = format!("{url}/arena/{{{{rid}}}}");
            assert!(check_hosts(&c).is_ok(), "{chain} {url}: {:?}", check_hosts(&c));
        }
    }
    for url in [
        "https://fallrush.fun",
        "https://www.fallrush.fun",
        "https://x.app.fallrush.fun",
        "https://arena.fallrush.fun",
        "http://app.fallrush.fun",       // https / wss only
        "ws://app.fallrush.fun/relay",
        "https://app.fallrush.fun:8443", // other port
        "https://u@app.fallrush.fun",    // user info
        "https://app.fallrush.fun.evil.example",
    ] {
        assert!(!is_app_url(url), "{url}");
        let mut c = bridge();
        c.public_url = url.into();
        if url.contains("fallrush.fun.evil") {
            assert!(check_hosts(&c).is_ok(), "{url} is not fallrush.fun at all");
        } else {
            assert!(check_hosts(&c).expect_err(url).contains("fallrush.fun"), "{url}");
        }
    }
    // a look-alike is not ours and not the live domain
    assert!(!is_app_url("https://appfallrush.fun"));
    let mut c = bridge();
    c.public_url = "https://appfallrush.fun".into();
    assert!(check_hosts(&c).is_ok(), "appfallrush.fun is another domain");
    // the bridge and the rollup RPC are never on app.fallrush.fun
    let mut c = bridge();
    c.bridge_url = Some(APP_URL.into());
    assert!(check_hosts(&c).unwrap_err().starts_with("ARENA_BRIDGE_URL"));
    let mut c = bridge();
    c.er_rpc_url = Some(APP_URL.into());
    assert!(check_hosts(&c).unwrap_err().starts_with("ARENA_ER_RPC_URL"));
}
