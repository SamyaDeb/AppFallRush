//! gitleaks-style scan (hard rule 4): no secret in the gateway's tracked or generated text files, logs or state JSON.
//! Runs over `services/arena-gateway/**` (except `target/`) and any `*.log` / `*.jsonl` / state `*.json` the gateway
//! writes under it. `ARENA_SCAN_DIRS` (colon-separated) adds directories, e.g. a deployment's log and state folders.
use regex::Regex;
use std::path::{Path, PathBuf};

fn rules() -> Vec<(&'static str, Regex)> {
    let r = |s: &str| Regex::new(s).unwrap();
    vec![
        ("anthropic key", r(r"sk-ant-[A-Za-z0-9_\-]{20,}")),
        ("openai key", r(r"\bsk-(proj-)?[A-Za-z0-9]{32,}")),
        ("aws key id", r(r"\bAKIA[0-9A-Z]{16}\b")),
        ("private key block", r(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
        ("solana keypair json", r(r"\[\s*(\d{1,3}\s*,\s*){63}\d{1,3}\s*\]")),
        ("bearer token", r(r"(?i)bearer\s+[A-Za-z0-9_\-\.=]{24,}")),
        // an env-style assignment of a secret-named variable to a non-empty value
        ("secret assignment", r(r#"(?im)^\s*(export\s+)?[A-Z_]*(SECRET|TOKEN|SALT_KEY|API_KEY|PASSWORD|PRIVATE)[A-Z_]*[ \t]*=[ \t]*['"]?[^\s'"$#]{8,}"#)),
        ("salt key hex in json", r(r#"(?i)"[a-z_]*(salt_key|secret)[a-z_]*"\s*:\s*"[0-9a-f]{32,}""#)),
    ]
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            if name != "target" && name != ".git" && name != "node_modules" {
                walk(&p, out);
            }
        } else {
            out.push(p);
        }
    }
}

fn scan(files: &[PathBuf]) -> Vec<String> {
    let rules = rules();
    let mut hits = Vec::new();
    for f in files {
        let Ok(text) = std::fs::read_to_string(f) else { continue }; // binary
        for (name, re) in &rules {
            if let Some(m) = re.find(&text) {
                let line = text[..m.start()].lines().count().max(1);
                hits.push(format!("{}:{line}: {name}", f.display()));
            }
        }
    }
    hits
}

#[test]
fn no_secrets_in_gateway_files_logs_or_state() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    walk(&root, &mut files);
    for d in std::env::var("ARENA_SCAN_DIRS").unwrap_or_default().split(':').filter(|d| !d.is_empty()) {
        walk(Path::new(d), &mut files);
    }
    // this file holds the patterns themselves
    files.retain(|f| !f.ends_with("tests/secrets.rs"));
    assert!(files.len() > 10, "scanned too few files: {}", files.len());
    let hits = scan(&files);
    assert!(hits.is_empty(), "possible secrets (values not shown):\n{}", hits.join("\n"));
}

#[test]
fn the_scanner_catches_planted_secrets() {
    let dir = std::env::temp_dir().join(format!("arena-gw-scan-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let planted = [
        ("a.env", "ARENA_SALT_KEY=0123456789abcdef0123456789abcdef\n".to_string()),
        ("b.log", format!("{{\"msg\":\"auth\",\"h\":\"Bearer {}\"}}\n", "x".repeat(30))),
        ("c.json", format!("[{}]", vec!["7"; 64].join(","))),
        ("d.txt", format!("key sk-ant-{}\n", "a".repeat(30))),
        ("e.json", "{\"salt_key\":\"00112233445566778899aabbccddeeff\"}".to_string()),
    ];
    let mut files = Vec::new();
    for (n, t) in &planted {
        let p = dir.join(n);
        std::fs::write(&p, t).unwrap();
        files.push(p);
    }
    let ok = dir.join("ok.env");
    std::fs::write(&ok, "ARENA_SALT_KEY=\nARENA_TOKEN_SECRET=\nARENA_BIND=0.0.0.0:8790\n").unwrap();
    files.push(ok);
    let hits = scan(&files);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(hits.len(), planted.len(), "{hits:#?}");
    assert!(hits.iter().all(|h| !h.contains("ok.env")));
}
