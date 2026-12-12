# Bank data fixtures

Standard cases and anonymised booking patterns of real banks as regression tests
(ADR 0009, proposed in #3043; plan in #3042).
The runner (`src/connectors/tests/bankdata.rs`) replays every case through
`store_fetch` into an empty vault and compares the vault after each fetch
with `expected.json`.

```
standard/<area>/<case>/        standard cases derived from use cases, fetch sequences, edge cases
<bank>/<case>/                 anonymised patterns from real fetches

<...>/<case>/case.json         connector, description, fetches in order
<...>/<case>/expected.json     golden file: accounts and bookings after each fetch
```

Run: `cargo test -p girocrab-core --lib bankdata`.
After an intended change: `BANKDATA_UPDATE=1 cargo test -p girocrab-core --lib bankdata`,
then a reviewer of that bank checks the diff of `expected.json`.

## Starting state and environment

`case.json` holds only the input. The rest is fixed by the runner (`run()` in
`bankdata.rs`) and is the same for every case:

- **Vault:** a new, empty vault with the current schema and one bank
  connection of the case's `connector` (empty name, login `login`).
- **Built-in defaults:** whatever a new vault brings, e.g. the bundled merchant
  table and default settings. A change to them shows up as a diff in
  `expected.json`; the reviewer checks whether it is intended.
- **Clock:** not fixed. `store_fetch` reads the real date and time
  (`dates::today()`, `dates::now_ms()`) and the system time zone.
  `expected.json` leaves out timestamps, so the current cases do not depend on
  the clock. Cases whose result depends on today's date (bookings dated in the
  future, the open balance of a card, holds across the date) cannot be added
  yet.
- **Not supported yet:** a vault prepared before the first fetch (own rules,
  settings, bookings from an earlier import).

## Adding a case

1. Create `<bank>/<case>/case.json`. `connector` is the connector id
   (`fints`, `comdirect`, `ayvens`, …), `description` says what the case shows
   and where it comes from (issue, access path). Unknown fields are rejected.
   `store_fetch` has paths of its own for some connectors, so a case always
   names one. A standard case uses `fints`, unless it protects such a path:
   then it uses that connector and says so in `description`.
2. Run with `BANKDATA_UPDATE=1` and check that `expected.json` is what the bank
   really shows.
3. One pattern per case, a few bookings, not a whole account history.

## Anonymisation: keep the structure, remove the identity

| Field | Treatment |
|---|---|
| Names of private persons | pseudonyms, the same person gets the same pseudonym everywhere in the case |
| Merchants, companies, banks, brokers | keep |
| IBAN, account number, mandate and creditor id | valid test IBANs or pseudo ids, consistent within the case |
| Purpose | keep keywords and layout (`EREF+`, `SVWZ+`, "Sparplan", …), replace personal parts |
| Amounts | shift or scale consistently; keep signs and equal amounts equal |
| Dates | shift consistently; keep weekdays and distances |
| GVC, purpose code, booking text, end-to-end id layout | keep |
| Credentials, sessions, TANs | never |

Data that cannot be anonymised safely does not belong here.
