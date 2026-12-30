//! Whether this device's clock is right, judged by the `Date` header of the servers the app talks
//! to anyway: no request is made for it. A merge with another device keeps the value with the
//! later stamp, so a wrong clock can cost an edit (#1840).
//!
//! It only warns. Without a connection nobody knows the right time, and a wrong clock is no reason
//! to refuse the user's edits.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use crate::dates::now_ms;
use crate::i18n::trf;

/// Less is no reason to warn: seconds pass between the header and the reading of it.
const TOLERATED_MS: i64 = 2 * MINUTE;
/// An older answer says nothing about the clock of now, it may have been set since.
const KEEP_MS: i64 = 60 * MINUTE;
const MINUTE: i64 = 60_000;

/// What one server's last answer said.
#[derive(Clone, Copy)]
struct Seen {
    /// This device's clock minus the server's.
    ahead_ms: i64,
    at_ms: i64,
}

static SEEN: Mutex<Option<HashMap<String, Seen>>> = Mutex::new(None);

/// Compares the clock with the time in a server's answer.
pub(crate) fn observe(resp: &reqwest::Response) {
    let header = |name| resp.headers().get(name).and_then(|v| v.to_str().ok());
    // a cache hands on the time at which it stored the answer
    if header(reqwest::header::AGE).is_some_and(|age| age.trim() != "0") {
        return;
    }
    // plain http is a computer at home (Bitcoin Core), not a time to trust; tests have no TLS
    if resp.url().scheme() != "https" && !cfg!(test) {
        return;
    }
    let Some(server) = header(reqwest::header::DATE).and_then(parse) else {
        return;
    };
    let now = now_ms();
    let seen = Seen {
        ahead_ms: now - server,
        at_ms: now,
    };
    let mut all = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    all.get_or_insert_default()
        .insert(resp.url().authority().to_string(), seen);
}

fn parse(date: &str) -> Option<i64> {
    let at = jiff::fmt::rfc2822::parse(date).ok()?;
    Some(at.timestamp().as_millisecond())
}

/// How far the clock is off by all servers seen lately, if that is too much. One server that
/// agrees with the clock is enough: then the others are wrong.
fn off(seen: impl Iterator<Item = Seen>, now: i64) -> Option<i64> {
    // an answer from the future: the clock has been set back since
    seen.filter(|s| (0..=KEEP_MS).contains(&(now - s.at_ms)))
        .map(|s| s.ahead_ms)
        .min_by_key(|ms| ms.abs())
        .filter(|ms| ms.abs() > TOLERATED_MS)
}

/// Milliseconds this device's clock is ahead (negative: behind), or `None` if it is right as far
/// as the app can tell.
pub(crate) fn clock_off_ms() -> Option<i64> {
    let all = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    off(all.iter().flat_map(HashMap::values).copied(), now_ms())
}

/// "10 Minuten", "3 Stunden", "2 Tage": never one, so no singular is needed.
pub(crate) fn duration(ms: i64) -> String {
    let minutes = ms.abs() / MINUTE;
    match minutes {
        0..120 => trf("{0} Minuten", &[&minutes]),
        120..2880 => trf("{0} Stunden", &[&(minutes / 60)]),
        _ => trf("{0} Tage", &[&(minutes / 1440)]),
    }
}

/// What to tell the user if this device's clock is wrong, for the views about syncing with other
/// devices. `None` while the clock is right or no server has answered lately.
pub fn clock_warning() -> Option<String> {
    clock_off_ms().map(warning)
}

fn warning(ms: i64) -> String {
    let text = if ms > 0 {
        "Die Uhr dieses Geräts geht {0} vor. Beim Abgleich mit Ihren anderen Geräten können dadurch Änderungen verloren gehen. Stellen Sie Datum und Uhrzeit auf automatisch."
    } else {
        "Die Uhr dieses Geräts geht {0} nach. Beim Abgleich mit Ihren anderen Geräten können dadurch Änderungen verloren gehen. Stellen Sie Datum und Uhrzeit auf automatisch."
    };
    trf(text, &[&duration(ms)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, with_language};

    const NOW: i64 = 1_800_000_000_000;

    fn seen(ahead_minutes: i64, minutes_ago: i64) -> Seen {
        Seen {
            ahead_ms: ahead_minutes * MINUTE,
            at_ms: NOW - minutes_ago * MINUTE,
        }
    }

    fn off_minutes(all: &[Seen]) -> Option<i64> {
        off(all.iter().copied(), NOW).map(|ms| ms / MINUTE)
    }

    #[test]
    fn a_wrong_clock_is_noticed_in_both_directions() {
        assert_eq!(off_minutes(&[seen(10, 0)]), Some(10));
        assert_eq!(off_minutes(&[seen(-10, 0)]), Some(-10));
        assert_eq!(off_minutes(&[seen(1, 0)]), None);
        assert_eq!(off_minutes(&[]), None);
    }

    #[test]
    fn one_server_with_a_wrong_clock_does_not_blame_the_device() {
        assert_eq!(off_minutes(&[seen(600, 0), seen(0, 5)]), None);
    }

    #[test]
    fn an_old_answer_says_nothing_about_the_clock_of_now() {
        assert_eq!(off_minutes(&[seen(10, 61)]), None);
        // right an hour ago, set wrong since
        assert_eq!(off_minutes(&[seen(0, 61), seen(10, 0)]), Some(10));
        // ten minutes ahead, set right three minutes later
        assert_eq!(off_minutes(&[seen(10, -7)]), None);
    }

    #[test]
    fn the_date_of_a_server_is_read() {
        assert_eq!(
            parse("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777_000)
        );
        assert_eq!(parse("gestern"), None);
    }

    #[test]
    fn the_warning_says_how_far_and_in_which_direction() {
        with_language(Lang::De, || {
            assert!(warning(10 * MINUTE).starts_with("Die Uhr dieses Geräts geht 10 Minuten vor."));
            assert!(
                warning(-180 * MINUTE).starts_with("Die Uhr dieses Geräts geht 3 Stunden nach.")
            );
        });
        with_language(Lang::En, || {
            let text = warning(3 * 1440 * MINUTE);
            assert!(
                text.starts_with("This device's clock is 3 days fast."),
                "{text}"
            );
            assert!(warning(-10 * MINUTE).starts_with("This device's clock is 10 minutes slow."));
        });
    }

    /// Answers one request with `head` and returns what was noted about that server.
    async fn answered(head: String) -> Option<Seen> {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let host = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let _ = s.read(&mut [0u8; 4096]);
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n{head}\r\nok");
        });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let resp = client.get(format!("http://{host}")).send().await.unwrap();
        crate::connectors::read_body_limited(resp, 10)
            .await
            .unwrap();
        // taken out again: the other tests share the process
        let mut all = SEEN.lock().unwrap();
        all.as_mut().and_then(|all| all.remove(&host))
    }

    #[tokio::test]
    async fn every_answer_that_is_read_is_compared() {
        let date = "Date: Sun, 06 Nov 1994 08:49:37 GMT\r\n";
        let seen = answered(date.into()).await.expect("compared");
        assert!(seen.ahead_ms > 30 * 365 * 1440 * MINUTE);
        assert!(answered(String::new()).await.is_none());
        assert!(answered(format!("{date}Age: 86400\r\n")).await.is_none());
    }
}
