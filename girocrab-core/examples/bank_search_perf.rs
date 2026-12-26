//! Times the bank search behind „Bank hinzufügen“ (`search_banks`), per keystroke.
//! Usage: cargo run --release -q -p girocrab-core --example bank_search_perf
//!
//! Reference (M-series Mac, release build, ms per call; a busy machine gives several
//! times these): no live list about 0.06 ("spark") to 0.15 ("zzzz"); 2,500 live banks
//! about 1.5 to 1.9.
//! Before the tables were folded once and the live list was merged by key (fc55d625),
//! measured on the same machine: about 1.5 to 3.5 without a live list and 200 to 290
//! with 2,500 live banks.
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

fn main() {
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
