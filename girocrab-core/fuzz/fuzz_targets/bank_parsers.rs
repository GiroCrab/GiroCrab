#![no_main]
//! One multiplexed target: the first byte picks the parser, the rest is its input.

use girocrab_core::fuzz_hooks;
use libfuzzer_sys::fuzz_target;

/// Larger inputs only slow the run down (and allocate) without new coverage.
const MAX_INPUT: usize = 256 * 1024;

fuzz_target!(|data: &[u8]| {
    if data.len() > MAX_INPUT {
        return;
    }
    let Some((&selector, rest)) = data.split_first() else {
        return;
    };
    match selector % 4 {
        0 => fuzz_hooks::fints_syntax(rest),
        1 => fuzz_hooks::mt940(&String::from_utf8_lossy(rest)),
        2 => fuzz_hooks::camt(&String::from_utf8_lossy(rest)),
        _ => fuzz_hooks::payment(&String::from_utf8_lossy(rest)),
    }
});
