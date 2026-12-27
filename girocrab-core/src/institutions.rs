//! The website domain of the institution behind a bank connection or account (bank, broker, payment
//! service, building society), for its logo. Matched by a stable identifier, never by the name the
//! user sees: the connector, the institution code of the BIC, else the bank's name in the Bundesbank
//! directory (a local institute's group, a bank of the merchant dictionary). Without a German IBAN
//! the bank name the connector or import gave stands in for the directory's. Unknown or ambiguous
//! institutes give `None`.
//!
//! Only this domain is ever sent to a logo provider; the logo itself is fetched and cached by
//! `Vault::fetch_logo` (`insights.rs`), under the user's single logo setting.

use crate::connectors::fints_directory;
use crate::models::{AccountKind, ConnectorKind};

/// What a connector alone settles. Not every connector names an institute: a generic FinTS or PSD2
/// login does not, and a card login also carries other products (see `institution_domain`).
fn connector_domain(connector: ConnectorKind) -> Option<&'static str> {
    use ConnectorKind::*;
    Some(match connector {
        TradeRepublic => "traderepublic.com",
        ScalableCapital => "scalable.capital",
        Ibkr => "interactivebrokers.com",
        Dab => "dab-bank.de",
        Quirion => "quirion.de",
        Comdirect => "comdirect.de",
        // FNZ Bank and the brands behind the one login (ebase, finvesto)
        Fnz => "fnz.de",
        Direkt1822 => "1822direkt.de",
        Bunq => "bunq.com",
        PayPal => "paypal.com",
        VolksbankKasselGoettingen => "vr.de",
        AmazonOrders | AmazonVisa => "amazon.de",
        SchwaebischHall => "schwaebisch-hall.de",
        Bhw => "bhw.de",
        Advanzia => "advanzia.com",
        HanseaticBank => "hanseaticbank.de",
        Easybank => "easybank.at",
        VolkswagenBank => "volkswagenbank.de",
        UnionInvestment => "union-investment.de",
        Kontist => "kontist.com",
        Finpension => "finpension.ch",
        AmericanExpress => "americanexpress.com",
        Edenred => "edenred.de",
        // no institution behind a wallet: the logo of the Bitcoin project itself
        Bitcoin | BitcoinCore => "bitcoin.org",
        BitcoinDe => "bitcoin.de",
        _ => return None,
    })
}

/// First four letters of the BIC (the institution code) to domain; only institutions whose code is
/// theirs alone (the cooperative and savings banks share theirs).
const BY_BIC_INSTITUTION: &[(&str, &str)] = &[
    ("COBA", "commerzbank.de"),
    ("DEUT", "deutsche-bank.de"),
    ("INGD", "ing.de"),
    ("HYVE", "hypovereinsbank.de"),
    ("PBNK", "postbank.de"),
    ("NTSB", "n26.com"),
    ("CSDB", "consorsbank.de"),
    // the merchant dictionary knows "Open Bank" only as the issuer behind Zinia
    ("OPEN", "openbank.de"),
];

/// Payment services reached through another login (a card login carries PayPal and Amazon too) are
/// told apart by their exact bank name, lower case; only for payment services.
const BY_PAYMENT_SERVICE_NAME: &[(&str, &str)] =
    &[("paypal", "paypal.com"), ("amazon", "amazon.de")];

/// The domain for a connection itself (Einstellungen › Banken): only what its connector alone
/// settles. A generic FinTS login names no institute and gives `None`.
pub fn institution_domain_for_connection(connector: ConnectorKind) -> Option<String> {
    connector_domain(connector).map(str::to_string)
}

/// The domain for an account: its connector, else the BIC code of its IBAN, else the bank's name
/// (see `bank_domain_by_name`). `None` when the institute is unclear.
pub fn institution_domain(
    connector: Option<ConnectorKind>,
    kind: AccountKind,
    iban: String,
    bank_name: String,
) -> Option<String> {
    if let Some(connector) = connector {
        // A card login also carries other products (PayPal, Amazon): only its cards are the card
        // issuer's, the rest is told apart by name.
        if connector == ConnectorKind::AmericanExpress && kind != AccountKind::CreditCard {
            return payment_service_domain(kind, &bank_name);
        }
        if let Some(domain) = connector_domain(connector) {
            return Some(domain.to_string());
        }
    }
    if let Some(domain) = payment_service_domain(kind, &bank_name) {
        return Some(domain);
    }
    let Some(bic) = fints_directory::bic_for_iban(iban.clone()) else {
        // No German IBAN (Revolut's are Lithuanian, a card has none): the bank's name as its
        // connector or the import gave it, never the user's own label (`bank_label`).
        return bank_domain_by_name(&bank_name);
    };
    // comdirect shares COBA with Commerzbank. Its eight-character BIC also covers branch codes.
    if bic
        .get(..8)
        .is_some_and(|b| b.eq_ignore_ascii_case("COBADEHD"))
    {
        return Some("comdirect.de".to_string());
    }
    if let Some(code) = bic.get(..4)
        && let Some((_, domain)) = BY_BIC_INSTITUTION
            .iter()
            .find(|(c, _)| c.eq_ignore_ascii_case(code))
    {
        return Some((*domain).to_string());
    }
    fints_directory::bank_name_for_iban(iban).and_then(|name| bank_domain_by_name(&name))
}

/// A local institute's group, else a bank of the merchant dictionary that the name stands for
/// (DKB behind "Deutsche Kreditbank Berlin", whose BIC code belongs to the BayernLB). The group
/// comes first: "Frankfurter Sparkasse" is a Sparkasse, although the dictionary also knows it as
/// the bank behind 1822direkt.
fn bank_domain_by_name(name: &str) -> Option<String> {
    group_brand_domain(name)
        .or_else(|| crate::merchants::bank_domain_by_name(name).map(str::to_string))
}

fn payment_service_domain(kind: AccountKind, bank_name: &str) -> Option<String> {
    if kind != AccountKind::PaymentService {
        return None;
    }
    let name = bank_name.trim().to_lowercase();
    BY_PAYMENT_SERVICE_NAME
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, d)| (*d).to_string())
}

/// A local institute (Sparkasse Frankfurt, Volksbank Göttingen, Sparda-Bank Hessen) shows the logo
/// of its group.
/// Matched on the bank's name in the Bundesbank directory, not on what the user typed. The words are
/// narrow on purpose: a Bausparkasse is no Sparkasse, and anything else stays unmapped.
fn group_brand_domain(directory_name: &str) -> Option<String> {
    let name = directory_name.to_lowercase();
    if name.contains("sparkasse") && !name.contains("bausparkasse") {
        return Some("sparkasse.de".to_string());
    }
    // the Sparda-Banks share the cooperative BIC code GENO, so only their name tells them apart
    if name.contains("sparda") {
        return Some("sparda.de".to_string());
    }
    ["volksbank", "raiffeisenbank", "vr bank", "vr-bank"]
        .iter()
        .any(|w| name.contains(w))
        .then(|| "vr.de".to_string())
}

/// Domain whose logo stands for a securities position (ETF issuer, listed company), `None`
/// when the tables do not know it. Needs no network: only the domain leaves the core later,
/// never ISIN, name or quantity (see `docs/LOGOS_UI.md`). The first hit wins: ISIN or WKN of a
/// merchant row, ISIN or WKN of `securities.tsv`, the issuer named in the position's name.
pub fn security_logo_domain(isin: String, wkn: String, name: String) -> Option<String> {
    crate::merchants::security_domain_by_id(&isin, &wkn)
        .or_else(|| crate::securities::domain_for_isin(&isin))
        .or_else(|| crate::securities::domain_for_wkn(&wkn))
        .or_else(|| crate::merchants::security_domain_by_name(&name))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn domain(
        c: Option<ConnectorKind>,
        kind: AccountKind,
        iban: &str,
        name: &str,
    ) -> Option<String> {
        institution_domain(c, kind, iban.into(), name.into())
    }

    #[test]
    fn broker_and_card_map_by_connector() {
        use ConnectorKind::*;
        assert_eq!(
            domain(Some(TradeRepublic), AccountKind::Brokerage, "", "").as_deref(),
            Some("traderepublic.com")
        );
        assert_eq!(
            domain(Some(Fnz), AccountKind::Brokerage, "", "").as_deref(),
            Some("fnz.de")
        );
        assert_eq!(
            institution_domain_for_connection(Fnz).as_deref(),
            Some("fnz.de")
        );
        assert_eq!(
            domain(Some(AmericanExpress), AccountKind::CreditCard, "", "").as_deref(),
            Some("americanexpress.com")
        );
        assert_eq!(
            domain(Some(SchwaebischHall), AccountKind::Loan, "", "").as_deref(),
            Some("schwaebisch-hall.de")
        );
        assert_eq!(
            domain(Some(Edenred), AccountKind::PaymentService, "", "").as_deref(),
            Some("edenred.de")
        );
        for wallet in [Bitcoin, BitcoinCore] {
            assert_eq!(
                domain(Some(wallet), AccountKind::Brokerage, "", "").as_deref(),
                Some("bitcoin.org")
            );
        }
        assert_eq!(
            institution_domain_for_connection(Edenred).as_deref(),
            Some("edenred.de")
        );
    }

    #[test]
    fn payment_service_behind_a_card_login_is_told_apart_by_name() {
        let c = Some(ConnectorKind::AmericanExpress);
        let k = AccountKind::PaymentService;
        assert_eq!(domain(c, k, "", "PayPal").as_deref(), Some("paypal.com"));
        assert_eq!(domain(c, k, "", " Amazon ").as_deref(), Some("amazon.de"));
        assert_eq!(domain(c, k, "", "Sonstiges"), None);
        // a payment service's name decides nothing for a bank account
        assert_eq!(
            domain(
                Some(ConnectorKind::FinTsGeneric),
                AccountKind::Checking,
                "",
                "PayPal"
            ),
            None
        );
    }

    #[test]
    fn comdirect_bic_with_or_without_branch_maps_to_comdirect() {
        let fints = Some(ConnectorKind::FinTsGeneric);
        for iban in ["DE60200411770000000001", "DE78200411110000000001"] {
            assert_eq!(
                domain(fints, AccountKind::Checking, iban, "").as_deref(),
                Some("comdirect.de")
            );
        }
    }

    #[test]
    fn bank_maps_by_bic_institution_code() {
        let fints = Some(ConnectorKind::FinTsGeneric);
        // the well-known sample IBAN of a private bank; a savings bank's code is shared
        assert_eq!(
            domain(fints, AccountKind::Checking, "DE89370400440532013000", "").as_deref(),
            Some("commerzbank.de")
        );
        assert_eq!(
            domain(fints, AccountKind::Checking, "DE75512108001245126199", ""),
            None
        );
        assert_eq!(domain(None, AccountKind::Cash, "", ""), None);
    }

    #[test]
    fn consorsbank_settlement_account_maps_by_bic() {
        let fints = Some(ConnectorKind::FinTsGeneric);
        assert_eq!(
            domain(fints, AccountKind::Checking, "DE11760300800000000001", "").as_deref(),
            Some("consorsbank.de")
        );
    }

    #[test]
    fn local_institutes_show_their_group_logo() {
        assert_eq!(
            group_brand_domain("Frankfurter Sparkasse").as_deref(),
            Some("sparkasse.de")
        );
        assert_eq!(
            group_brand_domain("Kreissparkasse Göttingen").as_deref(),
            Some("sparkasse.de")
        );
        assert_eq!(
            group_brand_domain("Volksbank Kassel Göttingen").as_deref(),
            Some("vr.de")
        );
        assert_eq!(
            group_brand_domain("Raiffeisenbank Seligenstadt").as_deref(),
            Some("vr.de")
        );
        assert_eq!(
            group_brand_domain("Sparda-Bank Hessen").as_deref(),
            Some("sparda.de")
        );
        assert_eq!(
            group_brand_domain("Landesbausparkasse Hessen-Thüringen"),
            None
        );
        assert_eq!(group_brand_domain("Volkswagen Bank"), None);
    }

    #[test]
    fn local_institute_is_found_by_its_iban() {
        // test IBANs built from the BLZ of a savings bank and a cooperative bank
        assert_eq!(
            domain(None, AccountKind::Checking, "DE98500502010000012345", "").as_deref(),
            Some("sparkasse.de")
        );
        assert_eq!(
            domain(None, AccountKind::Checking, "DE93520900000000012345", "").as_deref(),
            Some("vr.de")
        );
        // Sparda-Bank Hessen: a cooperative BIC code (GENO), its own group
        assert_eq!(
            domain(
                Some(ConnectorKind::FinTsGeneric),
                AccountKind::Checking,
                "DE86500905000000012345",
                ""
            )
            .as_deref(),
            Some("sparda.de")
        );
    }

    #[test]
    fn a_bank_without_a_bic_code_of_its_own_is_found_by_its_name() {
        use AccountKind::*;
        let fints = Some(ConnectorKind::FinTsGeneric);
        let psd2 = Some(ConnectorKind::EnableBanking);
        // DKB shares the BIC code BYLA with the BayernLB: the directory's name decides, not the
        // account's
        let dkb = "DE76120300000000012345";
        assert_eq!(domain(fints, Checking, dkb, "").as_deref(), Some("dkb.de"));
        assert_eq!(
            domain(fints, Checking, dkb, "Revolut").as_deref(),
            Some("dkb.de")
        );
        // Revolut's German branch, and a Lithuanian IBAN that no directory knows: the bank name
        // the connector gave
        assert_eq!(
            domain(None, Checking, "DE03100101780000012345", "").as_deref(),
            Some("revolut.com")
        );
        let lt = "LT05325000000000012345";
        assert_eq!(
            domain(psd2, Checking, lt, "Revolut").as_deref(),
            Some("revolut.com")
        );
        // a savings bank's card has no IBAN; the dictionary also knows Frankfurter Sparkasse as
        // the bank behind 1822direkt, its group comes first
        assert_eq!(
            domain(fints, CreditCard, "", "Frankfurter Sparkasse").as_deref(),
            Some("sparkasse.de")
        );
        // Open Bank by its own BIC code, not as the issuer behind Zinia
        assert_eq!(
            domain(fints, Checking, "DE44500342000000012345", "").as_deref(),
            Some("openbank.de")
        );
        // a name of two banks: the table's order does not decide
        assert_eq!(
            domain(None, CreditCard, "", "Postbank Ndl der Deutsche Bank"),
            None
        );
        // an unknown bank, no name or a shop: no guess
        assert_eq!(domain(psd2, Checking, lt, "Musterbank"), None);
        assert_eq!(domain(psd2, Checking, lt, ""), None);
        assert_eq!(domain(None, Checking, "", "Amazon"), None);
    }

    #[test]
    fn a_connection_maps_by_its_connector_alone() {
        use ConnectorKind::*;
        assert_eq!(
            institution_domain_for_connection(AmericanExpress).as_deref(),
            Some("americanexpress.com")
        );
        assert_eq!(
            institution_domain_for_connection(VolksbankKasselGoettingen).as_deref(),
            Some("vr.de")
        );
        assert_eq!(institution_domain_for_connection(FinTsGeneric), None);
    }

    #[test]
    fn a_position_gets_the_logo_of_its_etf_or_issuer() {
        let d = |isin: &str, wkn: &str, name: &str| {
            security_logo_domain(isin.into(), wkn.into(), name.into())
        };
        // by ISIN, whatever the name says
        assert_eq!(
            d("ie00b4l5y983", "", "Fondsname der Bank").as_deref(),
            Some("ishares.com")
        );
        // by WKN
        assert_eq!(d("", "A2PB5L", "").as_deref(), Some("franklintempleton.de"));
        // issuers named in the ETF's name (the ESMA list of 2026-12-05 names them first)
        for (name, domain) in [
            ("SS SPDR MSCI Europe Value UCITS ETF", "ssga.com"),
            ("Lyxor Core STOXX Europe 600 (DR)", "amundi.com"),
            ("Franklin FTSE China UCITS ETF", "franklintempleton.de"),
            ("Invesco Cybersecurity UCITS ETF", "invesco.com"),
            ("WisdomTree Europe High Dividend UCITS ETF", "wisdomtree.eu"),
            ("Deka DAX UCITS ETF", "deka.de"),
            ("UBS MSCI World UCITS ETF", "ubs.com"),
            (
                "Levler EuroDefence Tech by Xtrackers UCITS ETF",
                "deutsche-am.com",
            ),
        ] {
            assert_eq!(d("", "", name).as_deref(), Some(domain), "{name}");
        }
        // a depot that gives only the WKN and no name (comdirect): `securities.tsv`
        assert_eq!(d("", "716460", "716460").as_deref(), Some("sap.com"));
        assert_eq!(
            d("IE00BP3QZ601", "", "Edge Quality").as_deref(),
            Some("ishares.com")
        );
        // by the ETF's own name, before its issuer's
        assert_eq!(
            d("", "", "Vanguard FTSE All-World UCITS ETF").as_deref(),
            Some("de.vanguard")
        );
        assert_eq!(
            d("", "", "Xtrackers MSCI World Swap UCITS ETF 1C").as_deref(),
            Some("deutsche-am.com")
        );
        // by the ISIN of the securities table, whatever the name says
        assert_eq!(
            d("US0378331005", "", "Apple Inc.").as_deref(),
            Some("apple.com")
        );
        // the merchant row stands before the table, the table before the name
        assert_eq!(
            d("IE00B4L5Y983", "", "Vanguard Sammlung").as_deref(),
            Some("ishares.com")
        );
        // unknown: no guess
        assert_eq!(d("DE0001234567", "", "Musterfonds Welt"), None);
        assert_eq!(d("", "", ""), None);
    }

    #[test]
    fn a_position_with_an_abbreviated_etf_name_gets_the_issuer_logo() {
        let d = |name: &str| security_logo_domain(String::new(), String::new(), name.into());
        // short names of the Xetra instrument list
        for (name, domain) in [
            ("ISHSIII-S+P SM.CAP600 DLD", "ishares.com"),
            ("ISHSIV-DIGITALISATION DLA", "ishares.com"),
            ("ISHSV-EM DIVID.U.ETF DLD", "ishares.com"),
            ("X(IE) - MSCI USA 1C", "deutsche-am.com"),
            ("X(I)-AI+BIG DATA ETF 1CDL", "deutsche-am.com"),
            ("AIS-A.CAC 40 ESG CEOA", "amundi.com"),
            ("AIS-AM.MSCI EM EOC", "amundi.com"),
            ("MUL AMUN DAX III ETF ACC", "amundi.com"),
            ("MUL-AMUN ST600 BANK ETF A", "amundi.com"),
            ("AME-MWSCPAAL DLA", "amundi.com"),
            ("AME-MSCIUSAESGSEL.UE DL A", "amundi.com"),
            ("VANG.FTSE A.-WO.U.ETF DLD", "de.vanguard"),
            ("FT ICAV-F.EUR S.M.ETF EOA", "franklintempleton.de"),
            ("UBS(I)ETF-JP C.P.A. YNA", "ubs.com"),
            ("UBS(Lux)Fund Solutions MSCI EMU", "ubs.com"),
            ("UBSMSCIEMSOCRES DLA", "ubs.com"),
        ] {
            assert_eq!(d(name).as_deref(), Some(domain), "{name}");
        }
        // the abbreviation stands before the name of another issuer's ETF row
        assert_eq!(d("AIS-AM.MSCI WORLD USD").as_deref(), Some("amundi.com"));
        // only the whole abbreviation at the start of the name
        for name in [
            "ISHS Holding AG",
            "Matrix(IE) Fund",
            "X(I) Holding",
            "AIS Holding AG",
            "Thais-Airways",
            "MUL Invest AG",
            "Formul Amun",
            "AME-Holding",
            "Frame-Meta Fund",
            "VANG. Holding AB",
            "Soft ICAV-Fund",
            "UBS(I) Holding",
            "Hubsmsci AG",
            "Fonds UBSMSCI",
        ] {
            assert_eq!(d(name), None, "{name}");
        }
    }

    #[test]
    fn a_payees_brand_does_not_lend_its_logo_to_a_position() {
        // "Amazon" and "Netflix" are merchants, not securities
        assert_eq!(
            security_logo_domain(String::new(), String::new(), "Amazon Aktie".into()),
            None
        );
    }
}
