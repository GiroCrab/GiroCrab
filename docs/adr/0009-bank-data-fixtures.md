# 0009 – Bank data fixtures for regression tests

**Status** · Proposed\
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
  fixture is a sequence of one or more `FetchResult`s (`connectors/types.rs`)
  stored as JSON. The test feeds them in order through `store_fetch`
  (`connectors/persist.rs`) into an empty test vault. This is the boundary
  ADR 0001 draws: "The core owns storage and identity."
- **The expected outcome is a golden file.** Next to the fetches lies
  `expected.json`: the resulting vault content, restricted to fields with a
  business meaning (bookings with date, amount, counterparty, purpose,
  category, role, transfer and savings plan flags, merge partner; balances;
  holdings), sorted and without internal ids or timestamps. The test fails on
  any difference. An explicit update mode rewrites golden files when a change
  is intended.
- **Fixtures are files, one folder per bank and case**, under
  `girocrab-core/tests/bankdata/<bank>/<case>/` with `fetches.json`,
  `expected.json` and `meta.toml` (bank, access path, origin, issue). The test
  discovers folders by itself; a new case needs no code.
- **Real patterns, anonymised: keep the structure, remove the identity.**
  Fixtures come from real fetches. Names of private persons, IBANs, account
  numbers and mandate ids are replaced consistently within a fixture. Merchant
  and institution names, keywords in purposes, GVC and purpose codes, signs,
  equalities and date distances are kept, because the logic depends on them.
  Credentials, sessions and TANs are never included. Data that cannot be
  anonymised safely is not committed.
- **A changed golden file needs a reviewer of that bank.** Each bank folder is
  assigned in `CODEOWNERS` to the reviewers listed in #2860.
- **Protocol fixtures are the exception.** Raw bank responses (FinTS messages,
  camt/MT940, portal JSON) as files, served by the existing local test servers,
  are added only where parsing itself is error-prone. Their expected outcome is
  a `FetchResult`, which can serve as a bank data fixture.

## Not covered

- How users export and anonymise a fetch in the app. That is a separate
  feature with its own UI and is planned in #3042.
- Derived analyses (budgets, net worth history) in the golden file. They can
  be added later if the vault content proves too narrow.
- Payment orders and file importers.

## Alternatives considered

- **Keep bank data inline in unit tests** (status quo). Each fix brings the
  data that suits it, so cross-bank regressions stay invisible (driver 1).
- **Raw protocol responses as the main fixture type.** Closest to reality, but
  each fixture depends on session handling, TAN flows and message sequences of
  one protocol and breaks with protocol code changes (driver 4). Anonymising
  raw FinTS or portal responses is harder for contributors (drivers 2, 3).
  Kept as the exception for parsers.
- **Synthetic data written by developers as the regression base.** Easy to
  share, but it encodes the author's assumptions, which is exactly what #2762
  showed to fail (driver 1). Synthetic data stays fine for testing a
  connector's mapping, as ADR 0001 allows.
- **Individual assertions instead of golden files.** Precise, but they only
  check what the author thought of. A golden file shows every change in
  results, including unexpected ones (driver 5).
- **Recording real fetches against bank test systems.** Few banks offer them,
  and their data does not show real booking patterns (driver 1).

## Consequences

- `FetchResult` and its parts derive `serde` behind the existing `serde`
  feature, enabled for this test.
- Pull requests that change behaviour behind `store_fetch` will show diffs in
  golden files. Authors must explain them, and bank reviewers must accept
  them. This slows such changes down on purpose.
- Fixtures need care: anonymisation is checked before merging, and outdated
  cases are removed with a reason.
- The size of the repository grows with the fixtures. Cases should be small:
  one pattern per case, not complete account histories.
- Re-evaluate if golden diffs become so frequent that reviewers accept them
  without reading, or if contributors do not supply fixtures.

## Confirmation

- CI runs `cargo test -p girocrab-core --features serde --test bankdata` on
  every pull request.
- `CODEOWNERS` lists the reviewers per bank folder.
- The PR checklist asks for a bank data fixture for `fix:` changes behind
  `store_fetch` where possible; together with Fix-Proof it fails without the
  fix.
- A lint rejects fixtures with valid non-test IBANs or known credential fields.
