//! Website of the issuer of a security (`data/securities.tsv`), for the logo of a depot
//! position. Keyed by ISIN, an exact hit: no needles, so a booking text never matches it
//! (unlike a row of the merchant dictionary).

use std::collections::HashMap;
use std::sync::OnceLock;

const SECURITIES_TSV: &str = include_str!("../data/securities.tsv");

fn by_isin() -> &'static HashMap<&'static str, &'static str> {
    static TABLE: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
    TABLE.get_or_init(|| {
        crate::data_tables::rows(SECURITIES_TSV)
            .map(|[isin, domain, _name]: [&'static str; 3]| (isin, domain))
            .filter(|(isin, domain)| !isin.is_empty() && !domain.is_empty())
            .collect()
    })
}

/// Domain of the security with this ISIN (case and blanks around it do not matter).
pub(crate) fn domain_for_isin(isin: &str) -> Option<&'static str> {
    let isin = isin.trim();
    if isin.is_empty() {
        return None;
    }
    by_isin().get(isin.to_ascii_uppercase().as_str()).copied()
}

/// Domain of the security with this WKN, for a depot that gives no ISIN (comdirect): rows keyed by
/// a 6-character WKN stand in the same table.
pub(crate) fn domain_for_wkn(wkn: &str) -> Option<&'static str> {
    let wkn = wkn.trim();
    if wkn.len() != 6 {
        return None;
    }
    by_isin().get(wkn.to_ascii_uppercase().as_str()).copied()
}

/// Every domain of the table (whitelist for the logo cache, like the merchant dictionary).
pub(crate) fn known_domains() -> impl Iterator<Item = &'static str> {
    by_isin().values().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_sorted_one_row_per_isin_with_plain_hosts() {
        use crate::data_tables::{malformed_rows, rows};
        assert_eq!(malformed_rows(SECURITIES_TSV, 2, 3), Vec::<&str>::new());
        let all: Vec<[&str; 3]> = rows(SECURITIES_TSV).collect();
        assert_eq!(all.len(), by_isin().len(), "an ISIN twice or a row dropped");
        for pair in all.windows(2) {
            assert!(
                pair[0][0] < pair[1][0],
                "not sorted: {} / {}",
                pair[0][0],
                pair[1][0]
            );
        }
        for [isin, domain, _] in all {
            assert!(
                (isin.len() == 12 || isin.len() == 6)
                    && isin
                        .chars()
                        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()),
                "{isin}: neither an ISIN nor a WKN"
            );
            assert!(
                !domain.is_empty()
                    && domain == domain.to_ascii_lowercase()
                    && !domain.starts_with("www.")
                    && domain
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-'),
                "{isin}: {domain} is not a plain host"
            );
        }
    }

    #[test]
    fn an_isin_gives_its_domain() {
        assert_eq!(domain_for_isin("US0378331005"), Some("apple.com"));
        assert_eq!(domain_for_isin(" de0007236101 "), Some("siemens.com"));
        assert_eq!(domain_for_isin("DE0000000000"), None);
        assert_eq!(domain_for_isin(""), None);
        // a depot without ISIN gives the WKN; an ISIN is no WKN
        assert_eq!(domain_for_wkn(" 716460 "), Some("sap.com"));
        assert_eq!(domain_for_wkn("a1jx52"), Some("de.vanguard"));
        assert_eq!(domain_for_wkn("DE0007164600"), None);
    }

    #[test]
    fn the_domains_are_known_to_the_logo_cache() {
        let known: Vec<_> = known_domains().collect();
        assert!(known.contains(&"sap.com"));
    }
}
