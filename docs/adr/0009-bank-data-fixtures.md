# 0009 – Bank data fixtures for regression tests

**Status** · Accepted\
**Date** · 2026-12-12\
**Discussion** · [#2750](https://github.com/GiroCrab/GiroCrab/discussions/2750), [#2860](https://github.com/GiroCrab/GiroCrab/discussions/2860), #3042

## Context

Fixes for one bank keep breaking the behaviour of another. The savings plan
detection was corrected for Trade Republic and stopped recognising Scalable
Capital plans (#2762). Duplicates after the switch from MT940 to camt
(#2278, #2610, #2549) only appear across several consecutive fetches. In each
case the tests were green, because they used data written for the fix at hand.

Today bank data in tests lives inline in the test code of a connector or a
core module. Connector tests already serve these responses from local test
servers (`connectors/tests/`, `connectors/fints/tests.rs`). The files in
`girocrab-core/tests/fixtures/` cover vault migrations only. No test sends real
booking patterns of several banks through the whole chain behind a connector:
storage, content ids, pending entries, duplicates, categories and roles,
savings plans, transfers and balances.

[ADR 0001](0001-connector-architecture.md) (Confirmation) already requires each
connector to collect at least one anonymised booking pattern per bank and per
heuristic it feeds as a fixed regression test. It does not say where these
patterns live, in which format, at which level they enter the code, or who
reviews a change to them. #2750 asks for a shared regression base that every
pull request runs against, fed by the people who use each bank, and #2860 sets
up reviewers per bank. This ADR decides how that base is built.

## Decision drivers

1. A change for one bank must not silently change the result for another.
2. Users without Rust knowledge can contribute the booking patterns of their bank.
3. No personal data, credentials or session data enter the repository
   (ADR 0001, driver 4).
4. Fixtures stay valid when a connector's protocol code changes.
5. A change in results is visible and reviewable in the diff.

## Decision

- **Fixtures sit at the boundary between connector and core.** A bank data
  fixture is a sequence of one or more fetches stored as JSON. The test turns
  each into a `FetchResult` (`connectors/types.rs`) and feeds them in order
  through `store_fetch` (`connectors/persist.rs`) into a new test vault that
  holds only the starter categories and rules, as the apps create a new vault.
  This is the boundary ADR 0001 draws: "The core owns storage and identity."
- **The fixture format is its own.** It names only the fields a connector
  delivers (accounts, bookings, MT940 fallback, unknown balances, …), with
  empty defaults, and rejects unknown fields. It is not `FetchResult`
  serialised: internal fields can be added or renamed without touching every
  fixture.
- **The expected outcome is a golden file.** Next to the fetches lies
  `expected.json`: the vault content **after each fetch**, so a changed
  intermediate result (e.g. a hold that disappears before it is booked) fails
  too. It is restricted to fields with a
  business meaning as the app shows them (e.g. accounts with balance; bookings
  with date, amount, counterparty, purpose, category, flow, transfer reason,
  salary and pending flags; later holdings and savings plans), sorted and
  without row ids or timestamps. The test fails on any difference.
  `BANKDATA_UPDATE=1` rewrites the golden files when a change is intended.
- **Fixtures are files, one folder per bank and case**, under
  `girocrab-core/tests/bankdata/<bank>/<case>/` with `case.json` (connector,
  description with origin and issue, the fetches) and `expected.json`. The
  test discovers folders by itself; a new case needs no code. Because
  `store_fetch` is internal to the core, the runner is a unit test inside the
  crate (`connectors/tests/bankdata.rs`).
- **Two kinds of cases, one format.** *Standard cases* under
  `standard/<area>/<case>/` are derived systematically from use cases (what
  is booked), fetch sequences (how it is fetched) and edge cases in the data.
  Each one states in its description the property it protects; together they
  specify the intended behaviour. *Bank patterns* under `<bank>/<case>/` come
  from real fetches and cover the variants nobody specified. The catalogue of
  standard cases is kept in #3042.
- **Bank patterns are anonymised: keep the structure, remove the identity.**
  Names of private persons, IBANs, account numbers and mandate ids are
  replaced consistently within a fixture. Merchant
  and institution names, keywords in purposes, GVC and purpose codes, signs,
  equalities and date distances are kept, because the logic depends on them.
  Credentials, sessions and TANs are never included. Data that cannot be
  anonymised safely is not committed.
- **A changed golden file needs a reviewer of its area.** Each bank folder is
  assigned in `CODEOWNERS` to the reviewers of that bank, each `standard/`
  area to the reviewers of that functional area (both listed in #2860).
- **Protocol fixtures are the exception.** Raw bank responses (FinTS messages,
  camt/MT940, portal JSON) as files, served by the existing local test servers,
  are added only where parsing itself is error-prone. Their expected outcome is
  what the connector delivers, which can serve as a bank data fixture.

## Scope along the test chain

#2750 asks for a fast core test chain without UI: *anonymised bank fixture →
fetch/import → vault → category and savings plan logic → analyses*. This ADR
covers its middle part now and is built to grow along the chain: each
extension of the fixture format comes with the first case that needs it. The
order of the work is kept in #3042.

| Link | Covered by | When |
|---|---|---|
| Bank response → `FetchResult` (parsing, connector mapping) | connector tests ([ADR 0001](0001-connector-architecture.md)); protocol fixtures where parsing is error-prone | outside this ADR |
| `FetchResult` → vault (storage, content ids, duplicates, holds, balances) | bank data fixtures | now |
| Categories, roles, flows, transfers, salary | bank data fixtures | now |
| Recurring payments, savings plans, analyses (budgets, net worth history) | derived results as part of the golden file | extension, when a case needs it |
| Securities transactions and holdings | `security_transactions` in the fixture format, holdings in the golden file | extension, when a case needs it |
| File import → vault | an import file as a second kind of input to the same runner (the portal and Amazon importers write through `store_fetch`; the database and export file imports do not) | extension, when a case needs it |

Cases that depend on today's date or on a vault prepared by the user (own
rules, manual marks) need a fixed clock or a starting state in `case.json`;
these are extensions of the same kind.

## Relation to ADR 0001

- **The patterns ADR 0001 asks for live here.** Its Confirmation requires at
  least one anonymised booking pattern per bank and per heuristic the
  connector feeds. A new connector brings its first pattern with its pull
  request. Standard cases come on top; they do not replace the pattern of a
  bank.
- **Mapping tests stay with the connector.** ADR 0001 also asks for fixtures
  that test a connector's mapping. Bank data fixtures start behind the mapping
  and do not test it (see the table above).
- **Direct debits.** ADR 0001 leaves out direct debit *orders* (payment
  orders). The standard case `standard/buchung/lastschrift` is about incoming
  direct debits that the bank books and delivers as bookings in a fetch.
- **File importers.** ADR 0001 leaves them to an ADR of their own. The portal
  and Amazon importers write through `store_fetch`, so a later extension of the
  runner can replay an import file for them (table above). The database and
  export file imports (`moneymoney_db.rs`, `moneymoney_import.rs`) do not use
  `store_fetch`; replaying them means running their own import path. Such an
  extension follows that ADR once it exists.

## Not covered

- How users export and anonymise a fetch in the app. That is a separate
  feature with its own UI and is planned in #3042.
- Payment orders.

## Alternatives considered

- **Keep bank data inline in unit tests** (status quo). Each fix brings the
  data that suits it, so cross-bank regressions stay invisible (driver 1).
- **Raw protocol responses as the main fixture type.** Closest to reality, but
  each fixture depends on session handling, TAN flows and message sequences of
  one protocol and breaks with protocol code changes (driver 4). Anonymising
  raw FinTS or portal responses is harder for contributors (drivers 2, 3).
  Kept as the exception for parsers.
- **Test data written by developers for their own fix as the regression
  base.** Easy to share, but it encodes the author's assumptions, which is
  exactly what #2762 showed to fail (driver 1). Standard cases differ: they
  are derived from a shared catalogue, not from one fix, and they complement
  real bank patterns instead of replacing them. Synthetic data also stays fine
  for testing a connector's mapping, as ADR 0001 allows.
- **Only bank patterns, no standard cases.** Real data finds what nobody
  thought of, but it only protects what some user happened to contribute.
  Use cases without a contributing user stay unprotected (driver 1).
- **`FetchResult` serialised directly (serde on the internal types).** Less
  code, but every change of an internal field would touch every fixture, and
  internal fields such as session state would be one step away from the
  repository (drivers 3, 4).
- **Individual assertions instead of golden files.** Precise, but they only
  check what the author thought of. A golden file shows every change in
  results, including unexpected ones (driver 5).
- **Recording real fetches against bank test systems.** Few banks offer them,
  and their data does not show real booking patterns (driver 1).

## Consequences

- The fixture format needs a small mapping to `FetchResult` in the test. A
  field a connector starts to deliver is added there when a fixture needs it.
- Pull requests that change behaviour behind `store_fetch` will show diffs in
  golden files. Authors must explain them, and the reviewers of the area
  must accept them. This slows such changes down on purpose.
- The catalogue of standard cases needs an owner. The reviewers of the
  functional areas in #2860 keep it and add a case when a use case or edge
  case turns up in an issue.
- Fixtures need care: anonymisation is checked before merging, and outdated
  cases are removed with a reason.
- The size of the repository grows with the fixtures. Cases should be small:
  one pattern per case, not complete account histories.
- Re-evaluate if golden diffs become so frequent that reviewers accept them
  without reading, or if contributors do not supply fixtures.

## Confirmation

- The runner is part of `cargo test -p girocrab-core`, which CI runs on every
  pull request.
- `CODEOWNERS` lists the reviewers per bank folder and per `standard/` area.
  Not set up yet (#3042).
- The PR checklist asks for a bank data fixture for `fix:` changes behind
  `store_fetch` where possible.
- Fix-Proof selects changed Rust test functions only, so a `fix:` PR that adds
  just a fixture is not covered yet. Fix-Proof is to be extended to treat a
  changed fixture folder as a change of the runner test and to replay it
  against the base (#3042). Until then such a PR states
  `Fix-Proof: skip – bank data fixture` and shows the failing run without the
  fix in its description.
- A lint rejects fixtures with valid non-test IBANs or known credential fields.
