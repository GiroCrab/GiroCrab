# Scalable Capital connector – implementation plan

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Scalable Capital. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Scalable Capital. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot ✓ · Depot-Aktivitäten ✓ · Überweisung – · Dauerauftrag – · PDF/Postfach ✓
> Features: Transactions ✓ · Balances ✓ · Securities ✓ · Securities activity ✓ · Transfers – · Standing orders – · PDF/post box ✓
<!-- sync:connector-note:end -->

Living document. Update the **Status** table and the **Change log** whenever work
on the connector progresses. Everything below was derived from the open-source
[`ScalableCapital/scalable-cli`](https://github.com/ScalableCapital/scalable-cli)
(v1.3.0, Apache-2.0, snapshot of 2026-11-10) and from GiroCrab's own connector
layer. Nothing has been verified against the live Scalable backend yet.

## Status

| Phase | Scope | State |
| --- | --- | --- |
| 0 | Feasibility study (this document) | ✅ done 2026-11-11 |
| 1 | DPoP signing + device-code login against the real endpoints | ✅ verified live 2026-11-11 |
| 2 | Session persistence, refresh, 2FA-on-login | ✅ login + 2FA verified live; refresh/7-day re-login not yet observed |
| 3 | Account discovery (broker portfolio, Overnight, Fixed-Term, Wealth) | ✅ verified live (1 portfolio, 1 Overnight, 0 Fixed-Term; Wealth 2026-12-21) |
| 4 | Transaction fetch + mapping, de-duplication | ✅ verified live 2026-11-11 (full history, signs, transfers, holdings) |
| 5 | Wiring: `ConnectorKind`, descriptor, Swift UI, demo data | ✅ done 2026-11-11 (demo seed left unchanged, see below) |
| 6 | Tests, README/CONTRIBUTING update, release notes | ✅ unit tests green; README/CONTRIBUTING list Scalable Capital as supported (2026-11-11); release notes with the next release |
| 7 | Optional web mailbox & broker transaction PDFs (`scalable_postbox.rs`, #4543) | ✅ verified live 2027-01-01 (mailbox, broker trade receipts, overnight statements, depot-to-cash booking links) |

Blocking dependency for phases 1–4: a Scalable Capital account with
**Profile → Security → Agentic Investing** enabled, to validate the flow live.

## Goal and scope

Add Scalable Capital (Broker, Overnight savings, Fixed-Term savings) as a native
connector in `girocrab-core`, talking **only** to Scalable's own endpoints, read-only.

In scope:

- Device-code OAuth login with DPoP-bound tokens, as the official CLI does it.
- Accounts: broker and Wealth portfolio(s) as `AccountKind::Brokerage`, Overnight savings as
  `AccountKind::Savings`, Fixed-Term accounts as `AccountKind::Savings`.
- Transactions: broker cash + security transactions, Overnight cash transactions.
- Balances: portfolio valuation, cash balance, Overnight total, Fixed-Term deposit.

Out of scope (now or ever):

- Trading, savings-plan changes, watchlists, price alerts (write operations).
- Crypto transaction stream (can be added later; separate cursor and types).
- Transaction documents in the CLI API (not exposed by the CLI endpoint; fetched optionally via the web mailbox `scalable_postbox.rs`, #4543).

Document window of the web mailbox (#4543): it uses the shared PostBox window of
`FintsWithPostbox` (`postbox_window`, as comdirect, C24, ING and Consorsbank do). The first
fetch, and the one after the window was reset (cost information switched on, an account
reactivated), deliberately loads the full available history instead of starting at the newest
document per account (document rule 2): Scalable's listing has no per-account start date, and
documents already in the vault are skipped by their source key before any download. Later
fetches start at the last successful one minus 7 days.

## What the CLI tells us about the API

### Endpoints and OAuth client

| Item | Value (prod channel, `src/channel.rs`) |
| --- | --- |
| GraphQL | `https://de.scalable.capital/api/cli/graphql` |
| OAuth issuer | `https://secure.scalable.capital` |
| Device code | `{issuer}/oauth/device/code` |
| Token | `{issuer}/oauth/token` |
| Revoke | `{issuer}/oauth/revoke` |
| Audience | `https://de.scalable.capital/api-gateway` |
| Client ID | `yBM3BrpRgwSTJZRdJllvtD6jJEmyxWfE` (public client, no secret) |
| Scope | `offline_access openid email` |
| User-Agent | `scalable-cli/<version>` (CLI sends it; unknown whether the server checks it) |

The issuer is an Auth0-style tenant: standard RFC 8628 device flow with
`authorization_pending`, `slow_down`, `access_denied`, `expired_token` errors.

### Login flow (`src/auth.rs::login_with_device_code`)

1. Generate or load a P-256 signing key (DPoP key).
2. `POST /oauth/device/code` with form `client_id`, `audience`, `scope` and a
   `DPoP` header (proof for `POST` + that URL, no `ath`). Response:
   `device_code`, `user_code`, `verification_uri`, `verification_uri_complete`,
   `expires_in`, `interval` (default 5 s).
3. Show the user `verification_uri_complete` (or `verification_uri` + `user_code`).
4. Poll `POST /oauth/token` every `interval` seconds with
   `grant_type=urn:ietf:params:oauth:grant-type:device_code`, `device_code`,
   `client_id`, plus a fresh `DPoP` proof per request. On `slow_down` add 2 s.
5. Success returns `access_token`, `refresh_token`, `expires_in`, `token_type`
   (`DPoP`). The CLI verifies the JWT against the issuer's JWKS; GiroCrab can
   decode the claims unverified (the token came straight from the issuer over TLS).
6. Read the person ID from the access-token claim
   `https://de.scalable.capital/person_id` (fallback `…/personId`).
7. Post-login 2FA (GraphQL, same token):
   - `query Is2faOnLoginEnabled(input:{userId})` → `{enabled, hasApprovedSession}`.
   - If enabled and not approved: `mutation Start2faOnLogin(input:{userId,
     deviceName, deviceType})` → `mfaSessionId`; then poll
     `mutation Validate2faOnLogin(input:{userId, mfaSessionId})` → `status`
     (`APPROVED` / `DENY` / `TIMEOUT_RETRY`). The user approves in the Scalable app.

### DPoP (`src/dpop/mod.rs`)

Every HTTP request to the issuer **and** to GraphQL carries a `DPoP` header: a JWS
with header `{"typ":"dpop+jwt","alg":"ES256","jwk":{kty:"EC",crv:"P-256",x,y}}`
and claims `htm` (upper-case method), `htu` (URL without query/fragment), `iat`,
`jti` (random), optional `nonce`, and for GraphQL `ath` = base64url(SHA-256(access
token)). GraphQL uses `Authorization: DPoP <access_token>`.

Nonce handling: if the server answers 400/401 with a `DPoP-Nonce` header or a body
containing `use_dpop_nonce` / `invalid_dpop_proof`, retry **once** with that nonce.
The CLI only replays queries this way, never mutations.

Access tokens are bound to the key, so the private key must be persisted together
with the refresh token. The CLI's software backend (plain P-256 key in a file)
proves the server accepts any client-generated key; Secure Enclave is optional.

### Session limits (`public-docs/automation.md`)

- Access token: 20 min, refreshed via `grant_type=refresh_token` (rotating refresh token, DPoP-signed).
- Idle timeout: 24 h without an authenticated request.
- Hard maximum: 7 days from the original login, then a new device-code login.
- Disabling "Agentic Investing" in the web profile kills the session.
- Rate limits exist but are unpublished; errors come back as `rate_limited`.

### GraphQL operations needed

All queries take `$accountId` = person ID. Operation names matter: the backend
distinguishes allowed operations by name (the CLI blocks unnamed mutations).

| Purpose | Operation (file in CLI) | Key fields |
| --- | --- | --- |
| Identity | `WhoAmI(id)` → `personOverview` (`graphql.rs`) | `id`, `personalDetails.firstName/lastName` |
| Portfolio IDs | `ResolveBrokerIds(id)` → `account{id, brokerPortfolios{id}}` (`broker_commands.rs`) | portfolio IDs |
| Valuation | `BrokerOverview(accountId, portfolioId, includeYearToDate)` (`broker_queries.rs`) | `valuation.valuation`, `securitiesValuation`, `cryptoValuation`, `timestampUtc.time` |
| Cash | cash-breakdown query (`broker_queries.rs`, `BrokerLimits`) | `cash_balance`, `buying_power…` |
| Transactions | `BrokerTransactions(accountId, portfolioId, brokerInput, cryptoInput, includeCrypto)` | see below |
| Overnight accounts | `DiscoverOvernightAccounts(accountId)` (`overnight_queries.rs`) | `savingsAccounts{id, owners, personalizations.name, state}` |
| Overnight balance | `OvernightSummary(accountId, savingsAccountId)` | `totalAmount`, `interests.*` |
| Overnight transactions | `OvernightTransactions(accountId, savingsAccountId, input)` | same shape as broker cash transactions |
| Fixed-Term | `ListFixedTermAccounts(accountId)`, `GetFixedTermAccount(...)` (`fixed_term_queries.rs`) | deposit, term, rates, maturity |
| Wealth | `WealthPortfolios(accountId)`, `WealthOverview(portfolioId)` (`wealth/`, v1.4.0) | portfolio IDs, names, `realTimeValuation.valuation` |

`BrokerTransactionInput` (built in `broker_queries.rs` ~line 1400):
`{pageSize, cursor, status: [..], types: [..], searchTerm, fromTime, toTime}` with
times in **epoch seconds**. Response: `moreTransactions{cursor, total, transactions[]}`.

Transaction union members and fields:

- common: `__typename, id, currency, type, status, isCancellation, lastEventDateTime, description, custodian`
- `BrokerSecurityTransactionSummary`: `isin, securityTransactionType, quantity, amount, side, limitPrice, stopPrice`
- `BrokerCashTransactionSummary`: `relatedIsin, cashTransactionType, amount`
- `BrokerNonTradeSecurityTransactionSummary`: `isin, nonTradeSecurityTransactionType, quantity, amount`
- `BrokerEltifTransactionSummary`: `isin, securityTransactionType, eltifQuantity, amount, side`

Monetary values arrive as decimal strings or numbers; never trust floats, parse to
`i64` cents (see `trade_republic.rs::amount_cents` for the rounding helper).

## Design in GiroCrab

### Identity

- `ConnectorKind::ScalableCapital`, key `"scalable"` (`models.rs::as_str/all`).
- `BankDescriptor` in `connectors/catalog.rs::descriptor()`: name "Scalable Capital",
  protocol "OAuth 2.0 Device-Flow + GraphQL (offizielle CLI-API)", `login_label`
  = e-mail (display only; the browser does the real login), `secret_label` empty,
  `required_settings: []`, note explaining the "Agentic Investing" switch and the
  7-day re-login.
- New file `girocrab-core/src/connectors/scalable.rs` (connector) and
  `girocrab-core/src/connectors/dpop.rs` (reusable DPoP signer).

### Connector phases

`begin(ctx)`:

1. If `ctx.state` holds a usable session (refresh token + DPoP key, not older than
   7 days): refresh if the access token expires within 60 s → `Phase::Ready`.
2. Otherwise start the device flow, keep `device_code`/`interval`/`expires_at` in
   memory and return `Phase::Challenge` with `ChallengeKind::DecoupledPush`,
   `redirect_url = verification_uri_complete`, `message` containing the user code,
   `poll_interval_seconds = interval`, `expires_in_seconds = expires_in`.

`respond(ctx, _)` (called by the UI poll loop):

1. Poll the token endpoint once. `Pending`/`SlowDown` → `Phase::Pending(challenge)`.
2. On success: decode person ID, run the 2FA-on-login check. If a second factor is
   required, return a second `DecoupledPush` challenge ("Freigabe in der
   Scalable-App") and keep polling `Validate2faOnLogin` on later `respond` calls.
3. → `Phase::Ready`.

`fetch(ctx)`:

1. `ResolveBrokerIds` → portfolio IDs; `DiscoverOvernightAccounts`; `ListFixedTermAccounts`.
2. Per portfolio: `BrokerOverview` + cash breakdown → `RemoteAccount` (Brokerage,
   balance = `valuation`), plus `BrokerTransactions` paged with `fromTime =
   ctx.since` at 00:00 UTC, `pageSize` 100, follow `cursor` until exhausted.
3. Per Overnight account: `OvernightSummary` → `RemoteAccount` (Savings, balance =
   `totalAmount`), `OvernightTransactions` paged the same way.
4. Per Fixed-Term account: `GetFixedTermAccount` → `RemoteAccount` (Savings,
   balance = deposit + accrued interest). No transactions.
5. Return `FetchResult` with `state = Some(updated session JSON)`.

### State JSON (persisted encrypted in the vault)

```json
{
  "dpop_key_hex": "<32-byte P-256 scalar, hex>",
  "access_token": "...",
  "access_expires_at": 1762900000,
  "refresh_token": "...",
  "login_at": 1762300000,
  "person_id": "...",
  "portfolio_ids": ["..."]
}
```

Never log any of these. The access token is kept only to avoid a refresh per sync.

### Mapping rules

| Scalable | GiroCrab `RemoteAccount` / `RemoteTransaction` |
| --- | --- |
| broker portfolio | `external_ref = "sc:portfolio:<id>"`, `kind = Brokerage`, `name = "Scalable Depot"`, `iban = ""`, `currency = "EUR"` |
| Overnight account | `external_ref = "sc:overnight:<id>"`, `kind = Savings`, name from `personalizations.name` or "Scalable Overnight" |
| Fixed-Term account | `external_ref = "sc:fixedterm:<id>"`, `kind = Savings`, name "Scalable Festgeld <term>" |
| Wealth portfolio | `external_ref = "sc:wealth:<id>"`, `kind = Brokerage`, name from `personalizations.name`, the strategy name or "Wealth" |
| transaction `id` | `external_id = "sc:<id>"` (stable → de-dup on re-sync) |
| `lastEventDateTime` | `booking_date` and `value_date` (date part, local to Europe/Berlin) |
| `amount` | `amount_cents`; sign: buys and withdrawals negative, sells, deposits, dividends, interest positive. Verify against live data; the CLI shows `side` for securities and `cashTransactionType` for cash |
| `description` | `purpose` |
| `securityTransactionType` / `cashTransactionType` / `nonTradeSecurityTransactionType` | `booking_text` |
| `isin` + `quantity` | appended to `purpose` ("ISIN …, 1,234 Stk") until GiroCrab has first-class security positions |
| `status` ≠ executed/settled, or `isCancellation` | skip (pending orders are not bookings) |

Open question: whether `amount` already carries the sign. The Trade Republic
connector had the same ambiguity; resolve with live data in phase 4.

### UI changes (Swift, `GiroCrabApp/Sources/GiroCrabUI`)

- `Formatting.swift`: `displayName` "Scalable Capital", `tintHex` `#0E2A47`
  (Scalable navy), `monogram` "SC".
- `ConnectionsUI.swift`: `keys` → `[]`; **not** in `usesPin`.
- `AppModel.swift` sync entry: treat `.scalableCapital` like a connector without a
  PIN that always goes through `begin()` (the connector decides whether a login is
  needed from its state). No web-login sheet.
- `TwoFactorSheet.swift`: the `.decoupledPush` branch must additionally render
  `c.redirectUrl` as an "Im Browser anmelden" button when present. Currently only
  the `.redirect` branch does that. This is the only UI feature gap.
- `BankPicker.swift`: add "Scalable Capital" to `suggestions` and to the dedicated-
  connector add form (no login input needed; the e-mail field is optional).
- `generated/` bindings: `ConnectorKind` is a UniFFI enum, so the xcframework must
  be rebuilt once (`./build-xcframework.sh`).

### Dependencies (`girocrab-core/Cargo.toml`)

- `p256 = { version = "0.13", features = ["ecdsa"] }` for ES256 signing and the
  public JWK. (`jsonwebtoken` is already present but only configured for RSA/HMAC;
  building the DPoP JWS by hand with `p256` + `base64` is ~60 lines and avoids
  pulling a second backend.)
- `rand` and `sha2` are already present. `sha2` is 0.10 here vs 0.11 in the CLI; the
  API used (`Sha256::digest`) is identical.

### Demo mode

Add a `DemoAccountSpec` for `ConnectorKind::ScalableCapital` in `demo.rs`
(one brokerage "Scalable Depot", one savings "Scalable Overnight") and make
`make_connector_for(kind, key, demo = true)` return the demo stub, as for Trade Republic.

## Implementation plan

Each step ends with `cargo check -q -p girocrab-core` (Rust) or `swift build -q`
(Swift only). Commit granularity: one commit per step.

### Phase 1 – DPoP + device-code login (Rust only, ~250 lines)

1. `connectors/dpop.rs`: `DpopKey::generate()`, `from_hex()`, `to_hex()`,
   `public_jwk()`, `proof(method, url, nonce, access_token) -> String`. Unit tests:
   header/claims shape, `ath` value for a known token, `htu` strips query.
2. `connectors/scalable.rs`: constants (endpoints, client ID, audience, scope),
   `oauth_post(form, key, nonce_retry)` helper with the single nonce retry,
   `request_device_code()`, `poll_device_token()`, `refresh_token()`.
3. `begin()` returning the `DecoupledPush` challenge; `respond()` polling.
4. Manual live test with a real account behind a feature flag / `cargo test --
   --ignored scalable_live` reading credentials from env. Record the exact
   responses (sanitised) in this document under **Live findings**.

### Phase 2 – Session, refresh, 2FA-on-login (~120 lines)

5. State struct ⇄ `ctx.state` JSON, 7-day and 24-hour expiry checks, refresh
   before every `fetch`, `FetchResult.state` round-trip.
6. 2FA-on-login: `Is2faOnLoginEnabled` → `Start2faOnLogin` → poll `Validate2faOnLogin`
   as a second `DecoupledPush` challenge. Use `deviceName = "GiroCrab"`, `deviceType = "CLI"`
   (the backend may only accept the CLI's values; verify live).
7. Error mapping: `access_denied`/`expired_token` → `CoreError::Authentication`;
   `rate_limited` → retryable error with the server's retry delay in the message.

### Phase 3 – Account discovery (~100 lines)

8. `graphql(query, operation_name, variables)` helper with DPoP + `ath` + nonce retry.
9. `ResolveBrokerIds`, `BrokerOverview`, cash breakdown → brokerage `RemoteAccount`.
10. `DiscoverOvernightAccounts` + `OvernightSummary` → savings accounts.
11. `ListFixedTermAccounts` + `GetFixedTermAccount` → savings accounts (balance only).

### Phase 4 – Transactions (~150 lines)

12. `BrokerTransactions` paging with `fromTime`, union-type parsing, mapping table above.
13. `OvernightTransactions` paging and mapping.
14. Sign/status rules confirmed with live data; unit tests from recorded JSON fixtures
    (sanitised) in `connectors/scalable.rs::tests`.

### Phase 5 – Wiring (~80 lines Rust, ~40 lines Swift)

15. `models.rs`: enum variant, `as_str`, `all`. `connectors/catalog.rs`: descriptor,
    `make_connector_for`. `vault/connections.rs`: no login normalisation needed.
16. `demo.rs` demo accounts; `make_connector_for(.., demo = true)` stub.
17. Rebuild xcframework; Swift: `Formatting.swift`, `ConnectionsUI.swift`,
    `AppModel.swift`, `BankPicker.swift`, `TwoFactorSheet.swift` (redirect button in
    the push branch).
18. Localisation strings (DE/EN) for the descriptor note and challenge texts.

### Phase 6 – Tests and docs

19. `cargo test -q -p girocrab-core scalable` green; `swift build -q` green;
    `cargo run -- --demo-seed` shows the demo Scalable accounts.
20. README (both languages): move Scalable Capital from "Help wanted" to supported
    with status "⚠️ Unterstützt, inoffizieller Client der offiziellen CLI-API".
    CONTRIBUTING: drop from the wanted list. Release notes entry.

## Risks and open questions

| # | Risk / question | Mitigation |
| --- | --- | --- |
| R1 | Scalable may restrict the public client ID to its own binary (User-Agent, DPoP key attestation, or token claims). Nothing in the CLI source suggests this, but it cannot be excluded. | Verify in phase 1 before investing further. Send the CLI's User-Agent format initially; switch to a GiroCrab UA once confirmed irrelevant. |
| R2 | Schema or JSON changes without notice (Scalable says so explicitly). | Parse defensively, never fail the whole sync on one unknown union member; log the operation name. |
| R3 | 7-day forced re-login and 24-hour idle timeout. | Surface a clear "Erneut anmelden" state in the UI; automatic refresh on every sync keeps the idle window alive for daily users. |
| R4 | Sign convention of `amount` unknown. | Phase 4 live check; add fixtures. |
| R5 | `Start2faOnLogin` may reject non-CLI `deviceName`/`deviceType`. | Try "GiroCrab"/"CLI" first, fall back to the CLI's literal values. |
| R6 | Terms of service: using the API outside the official CLI. | Read-only use of a user's own data with the user's explicit opt-in switch; document it in the connector note like the Trade Republic disclaimer. |
| Q1 | Does `BrokerOverview.valuation` include cash, or only securities? | Compare with `cash_balance` live; choose the figure that matches the app's "Gesamtwert". |
| Q2 | Does `lastEventDateTime` reflect booking or execution time? | Compare with the Scalable app's transaction dates. |

## Implementation notes (what the code does today)

Files: `girocrab-core/src/connectors/dpop.rs` (signer, 3 unit tests),
`girocrab-core/src/connectors/scalable.rs` (connector, 5 unit tests), wiring in
`models.rs`, `connectors/catalog.rs`, `connectors/demo.rs`, `i18n.rs`; Swift in
`Formatting.swift`, `ConnectionsUI.swift`, `BankPicker.swift`, `TwoFactorSheet.swift`
and `Xcode/App/Localizable.xcstrings`.

Decisions that differ from the original plan:

- **Account layout per broker portfolio**: two accounts like the Trade Republic
  connector, `sc:cash:<pid>` "Verrechnungskonto" (Checking, balance =
  `payments.buyingPower.cashBalance`) carrying all bookings, and `sc:depot:<pid>`
  "Depot" (Brokerage, balance = `securitiesValuation + cryptoValuation`, falling
  back to `valuation`) carrying the holdings from `BrokerHoldings`.
- **User-Agent**: GiroCrab's own (`GiroCrab/<version>`), not the CLI's. Switch to
  `scalable-cli/<version>` only if the live test shows the backend rejects it.
- **Demo seed unchanged**: the curated demo (5 accounts, 50 bookings, asserted by a
  test) does not get Scalable accounts. The demo connector only simulates the
  browser login challenge for a Scalable connection added in demo mode.
- **Session refresh**: `begin()` reuses a stored session when the access token is
  still valid for more than a minute, otherwise refreshes; any OAuth error on refresh
  (idle timeout, 7-day limit, revoked) falls back to a new device-code login instead
  of failing. A 401 during fetch triggers one refresh and retry.
- **2FA-on-login**: if the state query itself fails, the connector logs it and
  continues to fetch rather than blocking (the fetch will surface a real auth problem).
- **Amount sign**: positive amounts of outflow types (`BUY`, `SAVINGS_PLAN`,
  `WITHDRAWAL`, `FEE`, `TAX`, `SWAP_OUT`, `TRANSFER_OUT`, `CASH_TRANSFER_OUT`,
  `REINVESTMENT`, or `side = BUY`) are negated; already-signed amounts are kept.
  Open statuses (`CREATED`, `REQUESTED`, `PENDING`, `PARTIAL_FILLED`, `CANCELLED`,
  `CANCEL_REQUESTED`, `EXPIRED`, `REJECTED`) and `isCancellation` rows are skipped.
- **Security transactions (`map_security_transaction`)**: in addition to trades and
  `NON_TRADE` rows, `BrokerCashTransactionSummary` (`type = CASH_TRANSACTION`) is
  classified via `cashTransactionType`:
  - `DISTRIBUTION` / `DIVIDEND` with `isin` or `relatedIsin` → `SecurityDirection::Dividend`
    (`value_cents = abs(amount)`; rows without ISIN are skipped).
  - `FEE` → `SecurityDirection::Fee`, `TAX` → `SecurityDirection::Tax`,
    `TAX_RETURN` / `TAX_REFUND` → `SecurityDirection::TaxRefund`
    (also without ISIN; fallback name from `kind_label`: "Gebühr" / "Steuer" / "Steuererstattung";
    zero-amount rows are skipped; `price_cents = 0`).
    All three store `value_cents = abs(amount)` (direction carries the semantics:
    `Fee`/`Tax` expect a negative cash booking, `TaxRefund` e.g. `+42.00` → `4200`
    links against the positive cash credit via `expected_cash = +value`).
    `TaxRefund` is shown in depot activities (under the costs filter) but excluded
    from cost/tax totals, because a refund can also cover interest tax.
  - `INTEREST`, `DEPOSIT`, `CASH_TRANSFER_IN`/`OUT` remain plain cash bookings (`None`).
  - `REINVESTMENT` trades (`quantity > 0`) map to `SecurityDirection::Buy`.
  - **Transaction detail enrichment (`BrokerTransactionDetails` / `transactionDetails(id:)`)**:
    - Sequentially fetches `account.brokerPortfolio.transactionDetails(id:)` (no batching
      or query aliasing) for new broker security transactions in the sync window, capped at
      `DETAIL_BATCH = 50` calls per sync.
    - **Trades (`Buy`/`Sell`)**: `averagePrice > 0` (or `nonTradeAveragePrice` /
      `executionPrice`) becomes the execution price (`price_cents`); `marketValuation` →
      `value_cents`, `tradeTransactionAmounts.transactionFee + venueFee + cryptoSpreadFee`
      → `fees_cents`, and `tradeTransactionAmounts.taxAmount` (falling back to
      `aggregatedTransactionTaxes.totalTax` / `financialTransactionTax`) → `taxes_cents`.
      Reconciliation gates `value_cents`, `fees_cents`, and `taxes_cents` (plus the
      derived fallback price when no positive execution price is reported) against the
      summary cash amount via `expected_cash` (`Buy: value + fees + taxes`, `Sell: value
      - fees - taxes`, 1-cent rounding tolerance only when no unique exact match exists,
      requiring a unique match in both passes), preventing double-counting when
      `TAX`/`FEE` rows are booked separately. A positive execution price (`price_cents`)
      is adopted independently and can therefore change even when `value_cents`,
      `fees_cents`, and `taxes_cents` remain unchanged. When `marketValuation` is missing,
      `value_cents` stays the cash amount instead of estimating `averagePrice * quantity`.
    - **Cash items (`DISTRIBUTION` / `Dividend`)**: `grossAmount` → `value_cents`,
      `sddiDetails.fee` → `fees_cents`, and `taxDetails.taxAmount` → `taxes_cents` are
      only adopted when reconciled against the cash payout using the Sell-equivalent
      check (`gross - fees - taxes == cash`; nothing is adopted without `grossAmount`),
      following `SecurityTransaction`'s gross convention. Note that
      `security_transactions::expected_cash(Dividend)` computes `value - taxes` and
      ignores `fees_cents`, so it matches the cash payout exactly only when
      `fees_cents == 0`; the direct `cash_external_id` (`sc:{id}`) link carries the
      consistency even when a fee is present. Un-enriched or un-reconciled rows keep the
      net summary `amount` with zero fees and taxes.
    - **`security` / `linkedTransactions`**: used only as an informative ISIN/name fallback
      for ISIN-less rows (`TAX`/`FEE`/`TAX_RETURN`), preferring linked rows with an ISIN
      over name-only links; `cash_external_id` remains `sc:{id}`.
    - **Budget, state, and impoverishment protection**: bare summary rows are emitted
      immediately only for IDs not previously enriched (so the first sync delivers all
      depot rows right away, while later syncs — including full fetches — never overwrite
      already-enriched rows with bare summaries via `upsert`). `enriched_detail_ids` is
      capped at `MAX_ENRICHED_IDS` (20,000) without evicting existing IDs (once full,
      further new rows are emitted bare without fetching details, while reloads of
      previously enriched rows keep their reserved slot). Pending retry IDs are
      stored compactly in `detail_retry` (`portfolio_id`, `id`, `attempts`, plus optional
      `was_enriched` for full-fetch reloads; pruned when portfolios disappear, skipped on
      an empty portfolio list, preserved across 7-day re-logins); each ID gives up after 3
      failed attempts (new IDs stay bare, previously enriched IDs return to
      `enriched_detail_ids` without emitting bare), and a pass stops after 5 consecutive
      transport/server errors or on rate-limit (`HTTP 429` or GraphQL `extensions.code` /
      `message`, mapped uniformly in `graphql()` for all operations). Rejected payloads
      (empty, `isCancellation`, or non-settled status) also count as a failed attempt
      (bounded by 3 and surfaced via `FetchResult.warnings`) without incrementing
      `consecutive_errors`. Isolated detail failures, rate limits, and HTTP 401 after a
      successful token refresh are surfaced via `FetchResult.warnings`: an HTTP 401 after
      refresh stops the detail pass cleanly (preserving base data, the rotated refresh
      token, and queued retries without consuming attempts), whereas
      `CoreError::Authentication` (e.g. failed refresh) propagates out of `fetch()`.
      Overnight, Fixed-Term, and base data of all broker portfolios are fetched before the
      detail pass so a stop during `transactionDetails` does not affect other portfolios.
    - **Full fetch & backfill**: on `first_sync` or a full fetch (`ctx.full_fetch`),
      window IDs are removed from `enriched_detail_ids` so details are reloaded; IDs that
      were already enriched carry `was_enriched = true` in `detail_retry` whenever they
      are not re-enriched in the same pass (budget exhausted, rate limit, or error), so
      they are retried on subsequent syncs without ever being emitted bare. While
      `detail_retry` has entries for a portfolio, `BrokerTransactions` paging reaches past
      `since` until all pending IDs are found, and `history_incomplete` enables continuing
      in batches of 50. If paging reaches `MAX_PAGES` before all pending IDs are seen,
      unseen `was_enriched` retries restore their `enriched_detail_ids` protection marker
      (avoiding impoverishment or endless full scans), while unseen new (`!was_enriched`)
      retries are dropped because their bare rows were already emitted.
- **Overnight accounts** with a `state` other than `ACTIVE` are skipped; Fixed-Term
  accounts only in `PENDING` / `ACTIVE` / `CANCELLATION_REQUESTED`.
- **Wealth portfolios** (#3397) bring only their value as the balance; the API has no
  positions or bookings for them. Only `configuration` `SINGLE`, as in the CLI;
  cancelled ones with nothing invested are fetched only while stored, so they drop to 0.
  One without a readable value is still listed (`balances_unknown`): a stored balance stays, a
  new account starts at 0. A failed query adds a sync warning; a rate limit, session or
  connection error also stops the remaining Wealth queries. Wealth never takes over an
  imported account: nothing identifies which depot the import is. If the portfolio list fails
  (`depots_incomplete`), the broker depot does not take one over either.
- **Debug log**: every step logs to the depot debug log with the prefix `scalable:`;
  tokens and codes are never logged, error texts of Wealth queries neither.

## Live test protocol (for the first run on a real account)

1. On scalable.capital: Profile → Security → enable "Agentic Investing".
2. GiroCrab (non-demo): add bank "Scalable Capital", any e-mail as label, "Abrufen".
3. Expected: sheet "Bei Scalable Capital im Browser anmelden" with code and a
   button "Im Browser anmelden". Complete the login in the browser; the sheet
   should close by itself within the poll interval (5 s default).
4. If 2FA-on-login is enabled, a second sheet asks for approval in the Scalable app.
5. Expected result: accounts "Verrechnungskonto" + "Depot" per portfolio, plus
   Overnight / Fixed-Term accounts if present, with bookings since the sync window.
6. Record in **Live findings**: did the device-code call succeed (R1 cleared?),
   DPoP nonce behaviour, the exact amount sign convention observed, whether
   `valuation` includes cash (Q1), status values seen.

## Live findings

First live run on 2026-11-11 (macOS, GiroCrab debug build):

- **R1 cleared**: the device-code request, token polling and all GraphQL
  operations are accepted with GiroCrab's own User-Agent and the CLI's public
  client ID. No client fingerprinting observed.
- **"Agentic Investing" switch is mandatory**: with it off, the browser shows
  "Activation denied – We are not able to activate your device" after the code is
  confirmed. The device-code request itself still succeeds, so the connector cannot
  detect this earlier; the descriptor note tells the user to enable it first.
- **Device flow**: `interval` 5 s, `expires_in` 900 s.
- **2FA-on-login**: `enabled=true, hasApprovedSession=false` on a fresh login.
  `Start2faOnLogin` accepted `deviceName = "GiroCrab"`, `deviceType = "CLI"` (R5
  cleared). `Validate2faOnLogin.status` went `PENDING` → `SUCCESS` (not `APPROVED`
  as guessed; the connector accepts both).
- **Fetch**: `ResolveBrokerIds` returned 1 portfolio; `BrokerOverview` delivered
  `valuation` and `securitiesValuation`; `BrokerLimits` delivered `cashBalance`;
  `BrokerHoldings` yielded 3 positions; `BrokerTransactions` 12 bookings in one page
  for the default 90-day window; `DiscoverOvernightAccounts` 1 account with
  `OvernightSummary.totalAmount`; `ListFixedTermAccounts` 0 accounts.
- DPoP nonce challenges: none observed (no retry needed on any call).
- **Amounts are unsigned.** Overnight withdrawals ("Internal Transfer",
  "Auszahlung" in a reference export) arrived positive in the first import. The sign now
  derives from *all* kind fields (`type`, `cashTransactionType`,
  `securityTransactionType`, `nonTradeSecurityTransactionType`) with keyword rules
  (`WITHDRAW`, `_OUT`, `FEE`, `TAX`, `BUY`, `SAVINGS_PLAN`, …). The exact enum
  values are logged as counts (`broker tx kinds:` / `overnight tx kinds:`) and
  will be pinned down in the next run.
- **Titles**: the booking kind ("Einzahlung", "Auszahlung", "Zinsen", "Kauf" …) is
  now the counterparty line, the API `description` ("Internal Transfer",
  "Umbuchung Tagesgeld") the purpose – matching the reference export.
- Bookings are stored with `INSERT OR IGNORE`, so rows imported with a wrong sign
  are not corrected by a re-sync: delete the connection and add it again.
- Dates matched the reference export for all visible rows (3.11., 1.11., 12.10., 10.10., 5.10.).
- **Depot value**: the three holdings' `portfolioIsinPerformance.valuation` sum
  exactly to the depot balance (`securitiesValuation`), so Q1 is answered for the
  depot account: securities only. `quoteTick.midPrice` was missing for 2 of 3
  positions; the price is now derived from valuation / quantity in that case.
- **Classification**: buys arrived with an empty `description` for some rows, so
  the merchant matcher could not recognise them as investments and the app counted
  them as spending. Trades now carry the security name (looked up from the holdings
  by ISIN when the description is empty) as title and `Wertpapierkauf` /
  `Wertpapierverkauf` / `Sparplan ausgeführt` as booking text, which the matcher
  classifies as investment; cash rows whose description says "Internal Transfer" or
  "Umbuchung" get booking text `Umbuchung` and classify as transfers.
- Note for users: "Investiert" on the Verrechnungskonto only sums bookings inside
  the sync window (90 days on first sync); the depot balance is the market value of
  all positions, so the two figures are not expected to match.
- **History**: the first sync of a connection (no `login_at` in the stored state)
  now loads the complete transaction history (no `fromTime`), because the app-wide
  "Tage beim ersten Abruf" window (90 days) hides a depot's purchase history. Later
  syncs stay incremental via `ctx.since`.
- **Deposits/withdrawals are transfers**: the merchant matcher classifies on the
  German keywords `einzahlung` / `umbuchung` / `übertrag` in counterparty +
  purpose + booking text. With an English UI the translated title "Deposit" did not
  match, so reference-account deposits counted as income. Booking text now always
  carries `Einzahlung`, `Auszahlung Übertrag auf Referenzkonto` or `Umbuchung`
  regardless of UI language, so the Income tile only shows interest/dividends.
- Still open: status values seen.

## Change log

- 2026-11-11 – Initial feasibility study and plan written from scalable-cli v1.3.0 source.
- 2026-11-11 – Phases 1–5 implemented (DPoP signer, device-code login, refresh, 2FA-on-login, broker/Overnight/Fixed-Term fetch, holdings, Swift wiring). Unit tests green. Awaiting first live test.
- 2026-11-11 – Scalable Capital added to the bank search directory (was not findable in "Add Bank").
- 2026-11-11 – First live run succeeded end to end: login, 2FA, 1 portfolio, 12 bookings, 3 holdings, 1 Overnight account. See Live findings.
- 2026-11-11 – Fix: unsigned API amounts; sign now derived from every kind field; booking kind as title, description as purpose; kind statistics logged.
- 2026-11-11 – Fix: trades titled with the security name and classified as investment via German booking text; internal transfers classified as Umbuchung; holding price fallback when the quote is missing.
- 2026-11-11 – First sync loads the full history instead of the 90-day window.
- 2026-11-11 – Fix: deposits/withdrawals classified as transfers via language-independent booking text.
- 2026-11-11 – Connector merged upstream (#54). README (DE/EN) and CONTRIBUTING updated: Scalable Capital moved from "Help wanted" to supported (⚠️ unofficial client of the official CLI API, read-only, Agentic Investing required).
- 2026-12-03 – Fix: classify `BrokerCashTransactionSummary` distributions (`DISTRIBUTION` with `relatedIsin`), fees (`FEE`), taxes (`TAX`) and tax refunds (`TAX_RETURN`/`TAX_REFUND` → `SecurityDirection::TaxRefund`, excluded from cost totals) as `security_transactions` with positive `value_cents = abs(amount)`, optional ISIN for fees/taxes/refunds, and zero-amount filtering.
- 2026-12-03 – Feat: enrich broker `security_transactions` sequentially via `BrokerTransactionDetails` (`transactionDetails(id:)`): real `averagePrice`, `marketValuation`, fees and taxes reconciled via `expected_cash` (preventing double-counting with separate `TAX`/`FEE` rows), `sddiDetails`/`taxDetails` on distributions (net `value_cents` kept), informative `linkedTransactions` ISIN/name fallback, per-sync budget (50), state tracking (`enriched_detail_ids` + `detail_retry`), HTTP 429 stop with warning, and `history_incomplete` retry without overwriting enriched rows.
- 2026-12-13 – Fix (#2927): day change of depot positions from `quoteTick.performancesByTimeframe` (`ONE_DAY`, fields as in the CLI's `BrokerQuote`). Filled only when `performance` agrees with `simpleAbsoluteReturn` per piece and the quote is in EUR; the previous value scales `portfolioIsinPerformance.valuation` by the price ratio. If the backend rejects the fields on inventory items, `BrokerHoldings` is asked again without them. The depot log (`GIROCRAB_DEPOT_DEBUG=1`) names the timeframes, `performanceDate` and why positions got no day change.
- 2026-12-15 – Fix (#2927): the day change reads `INTRADAY` instead of `ONE_DAY`. A live depot log showed that the backend accepts the fields on inventory items but sends no `ONE_DAY` (only `INTRADAY`, `TWO_DAYS`, `ONE_WEEK` … `MAX`, `SINCE_BUY`). `INTRADAY` is measured against the previous close, not the day's opening: in a public capture of a real quote (2026-09-17) `midPrice` minus `simpleAbsoluteReturn` is the chart's `closingReferencePoint` of the evening before. Not yet confirmed on a live depot.
- 2026-12-21 – Feat (#3397): Wealth portfolios as depots via `WealthPortfolios` / `WealthOverview` (scalable-cli v1.4.0), value only. Verified live.
- 2027-01-01 – Feat (#4543): Optional web mailbox and broker transaction PDF retrieval (`scalable_postbox.rs` via `PostboxSource`, off by default) using an in-app browser login (`ScalableWebLoginSheet`) whose session cookies are kept encrypted in the vault until rejected by Scalable or cleared; covers the new Scalable Capital depot (`custodianBank == SCALABLE`), overnight savings, fixed-term and wealth accounts; ex-ante order cost disclosures skipped by default (opt-in toggle); broker receipts paged up to 20,000 transactions per portfolio (`TX_MAX_PAGES` 400 × 50), beyond that the listing is marked incomplete and the mailbox window stays open. Verified live.
