# Raisin / WeltSparen browser connector

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Raisin. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Raisin. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot ✓ · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities ✓ · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

Status: **Test gesucht** – gebaut nach einer anonymisierten Netzwerk-Aufzeichnung (Issue
[#2364](https://github.com/GiroCrab/GiroCrab/issues/2364)), noch nicht mit einem echten Konto geprüft.
`ConnectorKind::Raisin` (Schlüssel `raisin`), Auswertung in `girocrab-core/src/connectors/raisin.rs`,
Browserfenster und Abruf-Skript in `GiroCrabApp/Sources/GiroCrabUI/RaisinUI.swift`.

Sign in through **Add bank → Raisin / WeltSparen** (also searchable as WeltSparen). E-mail, password
and SMS code are entered in the embedded browser on `www.raisin.com`. After login, choose
**Bestand abrufen**. The portal is the only interface (no FinTS, no PSD2); the embedded browser is
needed on every fetch, there is no background sync (macOS "Sync all" skips it).

## What is imported

One account per product, plus a separate liquidity account when a portfolio has cash:

| Portal | GiroCrab account | Balance |
| --- | --- | --- |
| Clearing account (`TA_INTERNAL`, Raisin Bank) | Girokonto, with IBAN | `balance.current` |
| Call money (`OVERNIGHT`) at a partner bank | Tagesgeld, one per deposit | `accounting.available_balance`, else `balance` |
| Fixed term (`TERM`) | Festgeld with maturity in the name | `accounting.balance` |
| Notice deposit (`NOTICE`) | Tagesgeld | `accounting.balance` |
| Investment portfolio (`product_instance`) | Depot, one per portfolio | `portfolio_value` |

The external reference account (the user's own bank) is not imported, so nothing is counted twice.
Only deposits in state `OPENED` and active portfolios are read. A balance is in the currency the
portal reports **for the balance**: a deposit at a Swedish bank is priced in SEK but paid out in
EUR; the balance is EUR. Currencies are never added together.

A balance the portal did not report is stored as *unknown*, never as 0.
The Rust snapshot includes booked transactions from `clearing_bookings` and `deposit_bookings`
in each booking's reported currency, and holdings from `positions`. If a portfolio's positions
cannot be fetched or reconciled, the other products are still imported and the sync log names the
skipped portfolio. An authentication failure stops the fetch.

## Browser flow and technical validation

The page script remembers the customer id (`BAC_…`) and the authorization header that the portal
itself sends to `https://api2.weltsparen.de`, in a JavaScript closure; they never reach Swift, logs
or the vault. The sign-in requests are neither read nor replayed. The script then sends fixed `GET`
requests (`credentials` `omit` with the header, otherwise `include`, `redirect: 'error'`):

| Path | Purpose |
| --- | --- |
| `/tams/v1/accounts?filter=customerId eq {id} & type eq TA_INTERNAL` | List clearing accounts |
| `/tams/v1/accounts/{id}?embed=balance` | IBAN and balance |
| `/dbff/v1/public/deposits/dashboard/active?customer_id={id}` | Call and fixed-term deposits, `total` is checked against the list |
| `/pia/api/v2/product_instance?customer_domain_id={id}&pageId=…` | Portfolios (403/404 = none) |
| `/tams/v1/accounts/{id}/transactions` | Clearing account bookings |
| `/dbff/v1/public/deposits/{id}` | Deposit bookings |
| `/pia/api/v3/product-instance/{id}/details?embed=model_portfolio` | Positions and security metadata |

Only selected account, balance, booking and holding fields cross the bridge. No name, address,
birth date, tax or identity data from the portal's customer endpoints is requested.

## Open points (please check with a real account)

- **Call-money balance.** In the recording the `balance` of the call-money deposits is masked
  (`00.00`); `available_balance` is the value whose sum equals the portal's booked call-money total
  (`deposits/dashboard/types/summary`). The connector therefore prefers `available_balance` for
  `OVERNIGHT`. If a real account shows a difference, this rule is the first place to look.
- **HAR coverage.** The original recording does not contain booking lists or portfolio positions.
  A follow-up recording with *Preserve log* enabled while opening those pages would help verify
  the implemented mappings against a real account.
- **Sign-in domains.** The recording starts after the login. The login host is assumed to be on
  `raisin.com`; if the sign-in leaves it, `PortalDomains` in `PortalUI.swift` needs the host.
- **Authorization.** It is not visible in the (anonymised) recording whether the API is called with
  a bearer header or with cookies; the script handles both.
- Linux/Windows/Android have the import call (Linux) or nothing yet; the sign-in needs the macOS app.
