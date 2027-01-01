# Commerzbank Firmenkartenportal (Business Card / Corporate Card)

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Commerzbank. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Commerzbank. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot – · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach –
> Features: Transactions ✓ · Balances ✓ · Securities – · Securities activity – · Transfers – · Standing orders – · PDF/post box –
<!-- sync:connector-note:end -->

Design page for `CommerzbankCardsUI.swift` and
`girocrab-core/src/connectors/commerzbank_cards.rs` (`ConnectorKind::CommerzbankCards`, key
`commerzbankcards`).

Status: **Test gesucht** – built from a browser recording (HAR) of one Corporate Card login and
run inside a development build on macOS against the live portal with that card (December 2026):
sign-in, first fetch, a second fetch without duplicates, balance, limit and the filled-in login.

Sign in through **Add bank → Commerzbank Firmenkartenportal (Business/Corporate Card)**. The
window opens `https://firmenkartenportal.commerzbank.com/login-business`. User name, password,
the invisible reCAPTCHA and a second factor happen in the embedded browser. The portal's home
page loads the booking list of the card it shows; once that request has succeeded the fetch
starts by itself, once per window. Each login keeps its web session in a data store of its own,
so a window never reads the cards of another login. The window closes on success and stays open on an error;
**Umsätze abrufen** tries again.

User name and password can be stored in the vault (**Anmeldedaten im Tresor speichern** in the
login's settings, off until they are entered). GiroCrab then types them into the sign-in form;
the user still submits it and enters the code of the second factor. Nothing is typed while the
page shows the code fields; the script that types checks this again.
On Linux the portal has no login page yet and is listed as unsupported.
Cards are kept in euros; a card charged in another currency is left out with a warning. In privacy mode the portal
page is hidden like other personal data, so it has to be off for the sign-in.

## What is imported

- **Booked card bookings** (`transactionStatus` `R`): booking date (`accountingDate`), purchase
  date (`transactionDate`), merchant, merchant city and country, amount in the card currency.
  For a payment in another currency the purpose also names the original amount. The portal's
  `transactionId` is the de-duplication key, so repeated fetches never create duplicates and
  several identical purchases on one day stay separate bookings.
- **Foreign-use fee** (`fee`, "Auslandseinsatzentgelt", 1.5 % in the recording): its own booking
  next to the charge it belongs to (key `<transactionId>:fee`). The portal lists it separately
  from the converted amount.
- **Used limit** (`spentCard`) as the card's negative balance and the **card limit**
  (`usageLimit`). If the used limit cannot be read, the balance stays unknown instead of 0; until it
  was read once, the account shows the open amount derived from its bookings.
- Not imported yet: rows that are not booked (other `transactionStatus` values; a warning says
  so when such a row already has a booking date), statement PDFs
  (`bankstatement-service`; the portal asks for a code of its own for every statement).

## Several cards

`user-status` lists the cards of a login; the requests address them by their position in that
list (`cardId` 0, 1, …), which is not a stable id. The account key is the portal's 16-digit
"Karten-ID" (`panAlias`), the account number shows the last four digits.

- Every card with `validityStatus` `ACTIVE` becomes an account. A blocked card is listed in the
  snapshot but not fetched and not imported; it is only fetched when the login has no active card.
- Cards of one billing account deliver the same list (seen with a replacement card and its
  blocked predecessor). A booking goes to the fetched card it was paid with (`cardIdValue`),
  otherwise to the card whose list delivered it first (accounts that are switched off come last);
  each `transactionId` is imported once.
  Two cards with the same last four digits each keep the bookings of their own list; if both
  deliver the same list, the card fetched first keeps them.
- A booking stays in the account it was first stored in. After a card was replaced, the new
  card's account starts with its own bookings; the history stays with the old card's account,
  also when that account is archived or deleted. Known gap: a fee the portal adds only after the
  replacement to a charge stored there is not imported. The old account also keeps its last
  balance: archive it, or the used limit may count twice in totals.
- A card that cannot be read completely is left out and named in a warning; the other cards are
  imported. This includes a card for which the portal answers with the list of another one
  (`cardId` of the answer). Bookings paid with it that another card's list delivers wait for its next fetch;
  so do all bookings paid with a card that ends the same way, or, if its digits are unknown, with
  any card. A warning names each card whose new bookings wait.
  This includes a blocked card whose status could not be read.
- A card that another login already imported waits for a choice in the account selection.

## How it works

The portal (operated by Nexi) is a React application that sends JSON with XMLHttpRequest to
`/api/services/…`. The page script (`CommerzbankCardsScripts.hook`) remembers the request
headers of the portal's own `transaction/transactions` request in a JavaScript closure and then
sends the portal's own requests with them:

| Request | Purpose |
|---|---|
| `GET login/auth/user-status` | cards of the login and the card the portal shows |
| `POST card-service/card/card-context-by-id` `{cardId}` | status, Karten-ID, used limit and limit of another card (the portal's request when its holder switches cards); sent once more at the end for the card shown before, unless the window was closed or the session was lost |
| `POST transaction/transactions` `{cardId, dateFrom, dateTo, pageLimit: 15, pageNumber}` | bookings, 15 a page as the portal asks, until a page is shorter |

The portal itself asks for the last 30 days. The script asks for 90 days first, then
30, and uses the first range that is answered and not empty. The first version asked for 400 days: the
portal answered with a server error (HTTP 5xx or 408) on every fetch checked. If the portal fails on a longer range
(HTTP 5xx) instead of refusing it, the shorter history is imported with a warning. If the last
fetch of the login is longer ago than the days a card's list covers, the sync log names the card
and the dates between which bookings may be missing. A card that failed in the meantime does not
count: its own warning named it at the time. A list of
3,000 bookings (200 full pages) is an error. The login's settings therefore offer no
period for the next fetch. A search word typed into the portal is not taken over. Only whitelisted booking fields and the card values (position,
Karten-ID, last four digits, status, used limit, limit) cross the bridge to the core; cookies,
the request headers (including the session token) and personal data (holder name, e-mail,
phone number, expiry date) stay in the page. The generic portal traffic recorder is off.

Interface: unofficial and undocumented. No FinTS or PSD2 access to these cards is known: the
bank's list of cards shown via HBCI does not name Business or Corporate Cards, and its XS2A
interface does not serve card accounts. The portal can change without notice.

## Open points (to verify with more real accounts)

- Whether the portal gives other cards more than the last 90 days.
- Sign of refunds and the status letters of rows that are not booked. Incoming amounts were
  imported in the live run; whether refunds were among them was not checked.
- Whether the used limit includes amounts that are billed but not yet settled.
- Whether the second factor can be avoided: the portal asked for a code by text message on every
  sign-in, also with the cookies of the last session kept.
- Business Cards use the same sign-in page; only a Corporate Card was recorded.
- The terms of use of the portal may restrict automated access.

## Tests

`cargo test -q -p girocrab-core --lib commerzbank_cards` (mapping, fees, several cards,
idempotent import, gap since the last fetch, rejection of broken answers) and
`swift test --package-path GiroCrabApp -q --filter CommerzbankCardsTests` and
`node --test scripts/test-commerzbank-cards-portal.cjs` (page script against a fake portal).
Fixtures contain only invented merchants, ids, card numbers and amounts.
