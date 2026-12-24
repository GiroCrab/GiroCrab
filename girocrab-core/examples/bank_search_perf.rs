//! Times the bank search behind „Bank hinzufügen“ (`search_banks`), per keystroke.
//! Usage: cargo run --release -q -p girocrab-core --example bank_search_perf
//!
//! Reference (M-series Mac under load, release build, ms per call), before → after the
//! tables were folded once and the live list was merged by key:
//! no live list: "spark" 8.4 → 0.06, "zzzz" 17.2 → 0.2; 2,500 live banks: 800–1,030 → 1.8–4.1.
//! `-- dump` prints every result row for a fixed set of queries: run it on two versions
//! and compare the output to show that a change keeps the results and their order.
use girocrab_core::connectors::bank_directory::{Psd2Bank, search_banks};
use std::time::Instant;

fn live(n: usize) -> Vec<Psd2Bank> {
    (0..n)
        .map(|i| Psd2Bank {
            name: format!("Bank Nummer {i} AG"),
            country: ["DE", "AT", "FR", "ES", "IT", "NL"][i % 6].to_string(),
            aspsp: format!("Bank Nummer {i} AG"),
            connector: None,
            live: true,
            tested: String::new(),
        })
        .collect()
}

fn time(label: &str, runs: u32, f: impl Fn() -> usize) {
    f();
    let t = Instant::now();
    let mut rows = 0;
    for _ in 0..runs {
        rows = f();
    }
    println!(
        "{label:<44} {:>9.3} ms  ({rows} rows)",
        t.elapsed().as_secs_f64() * 1000.0 / runs as f64
    );
}

/// `-- dump`: every row the search returns for a fixed set of queries and live lists,
/// to compare two versions of the search (same output = same results in the same order).
fn dump() {
    let mut mixed = live(40);
    for (name, country) in [
        ("N26", "DE"),
        ("n26", "de"),
        ("Revolut", "DE"),
        ("Revolut", "FR"),
        ("bunq", "NL"),
        ("Sparkasse Köln Bonn", "DE"),
        ("Sparkasse Köln Bonn", "DE"),
        ("SPARKASSE KÖLN BONN", "DE"),
        ("ING", "DE"),
        ("ING", "NL"),
        ("Bank Austria", "AT"),
        ("Crédit Agricole", "FR"),
        ("Érste Bank", "AT"),
    ] {
        mixed.push(Psd2Bank {
            name: name.to_string(),
            country: country.to_string(),
            aspsp: name.to_string(),
            connector: None,
            live: true,
            tested: String::new(),
        });
    }
    let queries = [
        "",
        " ",
        "s",
        "S",
        "sp",
        "spark",
        "SPARK",
        "sparkasse",
        "sparkasse köln",
        "sparkasse koeln",
        "köln sparkasse",
        "volksbank",
        "vr bank",
        "ing",
        "ING",
        "ing diba",
        "n26",
        "N26",
        "revolut",
        "bunq",
        "paypal",
        "trade",
        "dkb",
        "comdirect",
        "postbank",
        "consors",
        "c24",
        "scalable",
        "bank",
        "bank nummer",
        "bank nummer 1",
        "bank nummer 12 ag",
        "nummer 3",
        "austria",
        "bank austria",
        "credit",
        "crédit",
        "erste",
        "érste",
        "at",
        "de",
        "fr",
        "nl",
        "zzzz",
        "5",
        "500",
        "50010517",
        "5001051",
        "37040044",
        "DE89370400440532013000",
        "de89 3704 0044 0532 0130 00",
        "AT611904300234573201",
        "a b",
        "-",
        ".",
        "ö",
        "ß",
        "commerzbank",
        "deutsche bank",
        "flatex",
        "amex",
        "amazon",
    ];
    for (label, list) in [("none", Vec::new()), ("mixed", mixed), ("many", live(300))] {
        for limit in [1u32, 3, 12] {
            for q in queries {
                println!("## live={label} limit={limit} q={q:?}");
                for r in search_banks(q.to_string(), list.clone(), limit) {
                    println!("{r:?}");
                }
            }
        }
    }
}

fn main() {
    if std::env::args().any(|a| a == "dump") {
        return dump();
    }
    for n in [0usize, 2500] {
        println!("-- live PSD2 list: {n} banks");
        let l = live(n);
        for q in [
            "s",
            "spark",
            "sparkasse köln",
            "volksbank",
            "ing",
            "bank austria",
            "zzzz",
            "50010517",
        ] {
            time(
                &format!("search_banks({q:?})"),
                if n == 0 { 20 } else { 3 },
                || search_banks(q.to_string(), l.clone(), 12).len(),
            );
        }
        time("clone of the live list alone", 20, || l.clone().len());
    }
}
