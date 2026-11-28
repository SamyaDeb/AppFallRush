//! A6 finding: the gateway's HTTP client was built without TLS, so `ARENA_ER_RPC_URL=https://…` never answered (the
//! first devnet world sat at beat 0). An https request must at least try to connect (here: a closed local port), not
//! fail because the client cannot speak https at all.
#[tokio::test]
async fn the_http_client_speaks_https() {
    let e = reqwest::Client::new().get("https://127.0.0.1:9/").send().await.expect_err("nothing listens on port 9");
    let msg = format!("{e:?}");
    assert!(!msg.contains("scheme is not http") && !msg.contains("not supported"), "the client has no TLS: {msg}");
    assert!(e.is_connect(), "expected a connect error, got {msg}");
}
