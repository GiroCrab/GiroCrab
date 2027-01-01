//! Which logo provider `Vault::fetch_logo` asks, over its real requests.
// the lookups need a process with its own proxy setting, see the test
#![allow(clippy::disallowed_types)]

use crate::vault::Vault;

/// #4431: DuckDuckGo had no usable logo of a bank, and the switch to Google asked nobody for a week.
/// The lookups run in a process of their own whose HTTPS proxy is a listener of this test: it notes
/// the host `fetch_logo` wants to reach and refuses, so nothing leaves the machine.
#[test]
fn a_missing_logo_counts_only_for_the_provider_that_was_asked() {
    const CHILD: &str = "GIROCRAB_TEST_LOGO_LOOKUPS";
    if std::env::var_os(CHILD).is_some() {
        return look_up_missing_logos();
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://{}", listener.local_addr().unwrap());
    let (tx, requests) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use std::io::{BufRead, Write};
        for stream in listener.incoming() {
            let mut reader = std::io::BufReader::new(stream.unwrap());
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut header = String::new();
            while reader.read_line(&mut header).unwrap() > 2 {
                header.clear();
            }
            tx.send(request).unwrap();
            let _ = reader
                .get_mut()
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
        }
    });
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "--nocapture"])
        .arg("insights::logo_provider_tests::a_missing_logo_counts_only_for_the_provider_that_was_asked")
        .env(CHILD, "1")
        .envs([("HTTPS_PROXY", &proxy), ("https_proxy", &proxy)])
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&run.stderr);
    assert!(run.status.success(), "{errors}");
    let asked: Vec<String> = requests
        .try_iter()
        .map(|r: String| r.trim_end().to_string())
        .collect();
    assert_eq!(
        asked,
        [
            // new.example: each provider once, its own failure is remembered
            "CONNECT icons.duckduckgo.com:443 HTTP/1.1",
            "CONNECT www.google.com:443 HTTP/1.1",
            // old.example: one more try
            "CONNECT icons.duckduckgo.com:443 HTTP/1.1",
        ]
    );
}

fn look_up_missing_logos() {
    let p_dir = crate::test_support::TempDir::new("girocrab-logo-provider");
    let p = p_dir.join("v.db");
    let v = Vault::open(p.to_string_lossy().to_string(), vec![5u8; 32]).unwrap();
    // a failure as stored before the fix: without a provider
    v.db()
        .unwrap()
        .execute(
            "INSERT INTO merchant_logo_cache(domain, source, updated_at) VALUES ('old.example', '', strftime('%s','now'))",
            [],
        )
        .unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    for (provider, domain) in [
        ("duckduckgo", "new.example"),
        ("google", "new.example"),
        ("duckduckgo", "old.example"),
    ] {
        v.set_setting("merchants.online_logos".into(), provider.into())
            .unwrap();
        for _ in 0..2 {
            assert_eq!(rt.block_on(v.fetch_logo(domain.into())).unwrap(), None);
        }
    }
}
