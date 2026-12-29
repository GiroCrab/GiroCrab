# 0003 – Category roles

**Status** · Accepted\
**Date** · 2026-11-24\
**Revised** · 2026-12-22\
**Discussion** · [#931](https://github.com/GiroCrab/GiroCrab/issues/931), [#1662](https://github.com/GiroCrab/GiroCrab/issues/1662), [#1833](https://github.com/GiroCrab/GiroCrab/pull/1833), [#3510](https://github.com/GiroCrab/GiroCrab/issues/3510), [#3667](https://github.com/GiroCrab/GiroCrab/issues/3667), [review in #2860](https://github.com/GiroCrab/GiroCrab/discussions/2860#discussioncomment-20403178)

## Summary

You can tell how GiroCrab counts a booking from its category and amount.
Each category has one of four financial roles, which subcategories inherit unless
they have their own. Rules can assign categories automatically, and GiroCrab shows you why.
If you correct the category, the new role determines how the booking counts.

## Context

The work started in [#1833](https://github.com/GiroCrab/GiroCrab/pull/1833) introduced
roles so users could give their own categories financial meaning. Today the core still
[checks the merchant, account kind and booking text](../../girocrab-core/src/merchants.rs)
and [applies further overrides](../../girocrab-core/src/vault/bookings.rs). For example,
the word `Sparplan` can make a payment count as an investment even after the user moves
it to a spending category.

This decision separates **categorization** (which category a booking belongs
to) from **classification** (how it counts in reports). The current implementation
still has six roles and moves to the four below step by step.

## Decision drivers

- Users should be able to predict the effect of changing a category.
- Automatic assignments should be easy to inspect and correct.
- All platforms should agree on how a booking counts, including after sync and import.

## Decision

### Classification — how a booking counts

The core classifies each booking or split part using only its signed amount and the
effective role of its category.

| Effective role | Money in | Money out |
| --- | --- | --- |
| `Consumption` | Refund | Expense |
| `Income` | Income | Reduction of income |
| `Investment` | Divestment | Investment |
| `Neutral` | Excluded from these figures | Excluded from these figures |
| *No category assigned* | Income | Expense |

The last row applies only when there is no category. For example, an uncategorized
€30 credit counts as income. Assign it to `Kleidung` with the role `Consumption`
and it reduces spending on clothes by €30.

A category uses its own stored role or inherits from the closest ancestor with a role.
If neither exists, it defaults to `Consumption`. Renaming a category changes nothing.
Moving it changes its effective role only if it inherits a different role at the
new location.

### Categorization — how a booking gets its category

1. **Manual choice.** A category the user assigned stays. Rules never change it.
2. **Rules.** Apply the first matching category rule in priority order.
   A rule that only adds tags leaves the category open.
3. **No match.** Leave the booking uncategorized.

GiroCrab supplies starter rules, for example to recognize transfers. They are ordinary
rules at the end of the list. Users can see, move, change and switch them off. A user
rule wins as long as it comes first.

The starter rule for transfers assigns a neutral category to uncategorized bookings.
It needs two independent pieces of evidence, such as transfer wording and a single
matching booking on another own account. If the match is ambiguous or the other side
has a non-neutral category, it assigns nothing.

For example, you manage the office coffee fund in a separate `Tagesgeld` account.
A rule for payments from your personal account to the fund's IBAN assigns
`Essen & Trinken → Kaffee` (`Consumption`). Your €10 contribution counts as €10 of
personal spending. Even though GiroCrab knows both IBANs, the transfer rule leaves both
bookings alone. The fund can record its receipt as income.

Booking text, merchant and account kind can help a rule choose a category. Once
the category is set, these signals cannot override its role.

### Explaining a booking in the inspector

The core supplies two answers for each booking or split part. Front ends display them
without repeating the detection logic, following the approach in
[ADR 0008](0008-core-flow-reasons.md).

- **Why this category?** Show a manual assignment, or the rule that matched and what
  triggered it.
  If no rule matched and the booking remains uncategorized, say so.
- **Why does it count this way?** Show the effective role and, when inherited, the
  category it came from. Identify the default `Consumption` role when no ancestor
  supplies one. For an uncategorized booking, explain that the amount's sign decides
  or, during the transition, name the signal that decided, such as a keyword.

For the €10 contribution above, the inspector could show “Your rule ‘Kaffeekasse’
matched the recipient IBAN” and “Spending · Consumption inherited from Essen & Trinken”.

The explanation is read-only. Users can override automatic assignments by choosing
a category or changing the rules.

### Relationships and booking properties

**Salary.** The salary flag identifies payments for the pay cycle. Automatic detection
and manual overrides remain available. The starter category `Gehalt` uses `Income`.

**Loans.** A link identifies the debt a payment affects. A user can count a car
instalment as consumption, investment or neutral without changing the outstanding
balance. A separate loan decision will cover principal and interest.

**Transfers.** A booking is a transfer when its category has the effective role `Neutral`.
Users can distinguish a transfer to a savings account from a rental deposit by choosing
different neutral categories. Neither needs a counterpart.

GiroCrab stores no transfer flag and no pairs. The booking details look up a matching
booking on another own account when opened. A stored pair could become outdated with
every change or differ between devices.

**Refunds.** The categories of a refund and its purchase must match before a new link is
created. For split bookings this applies to the linked parts. If they differ or at least
one is missing, GiroCrab asks the user to choose one category for both. If the user declines, it
creates no link. The link itself still changes no amounts, categories or balances, as
decided in [ADR 0004](0004-refund-links.md).

If a user later changes the category of one side, offer to change the other side too.
If they decline, keep the link and point out the difference in the inspector.

For a €100 purchase in `Kleidung`, a €30 refund in `Freizeit` would still produce €70
of total spending if both roles were `Consumption`. But `Kleidung` would show €100
and `Freizeit` would fall by €30. Matching the category gives the correct €70 for
`Kleidung` across the two bookings. Netting across periods remains optional.

## Not covered

- Aggregating and presenting financial totals, including investment proceeds.
- Calculating loan balances and allocating linked refunds.
- The exact evidence the transfer rule accepts, and linking transfers by hand.

## Alternatives considered

- **Keep several classification signals.** This recognizes transactions even without
  a category, but can leave users unable to correct their figures by recategorizing.
- **Give precedence only to manual choices.** Identical amounts in the same category
  could count differently depending on how they got there.
- **Keep `Salary` and `Loan` as roles.** The former ties income classification to
  pay-cycle detection. The latter forces a choice between classifying a car
  payment by its purpose and classifying it by how the car was financed.
- **Use direction alone.** A refund would inflate income and leave spending unchanged.

## Consequences

- Changing a parent's role affects past bookings in every category that inherits it.
- Keyword and merchant checks that previously overrode roles need to move into
  rules that assign a category. Historical reports may change.
- The core must retain enough information to explain automatic assignments.
  Front ends use the core's [`Category`](../../girocrab-core/src/models.rs) fields
  `role` and `effective_role` for the stored and resolved roles.

## How sync and imports preserve a choice

Choosing a role through `Vault::set_category_role` records the time in `role_ms`.
Choosing “inherit” clears the stored role and records the time too. Both choices protect
the starter tree from replacement on the next database import. When seeding roles, the core
only fills empty roles with a zero stamp and leaves the stamp at zero.

For chosen roles, the [iCloud merge](../../girocrab-core/src/sync_merge/categories.rs)
keeps the newer `role` and `role_ms` together. When it combines duplicates, it keeps each copy's role
on that copy. At read time, `role_winners` applies the latest user choice across the
copies. An automatic role stays with its original copy. Copying a role into the surviving
category during sync would make the result depend on which devices synced first.

## Migration

The existing [schema steps](../../girocrab-core/src/schema.rs) introduced six roles.
For example, `Gehalt` under `Einnahmen` received `Salary`, while `Gehalt` under
`Umbuchungen` inherited `Neutral`. A new migration must respect that distinction.

| Existing state | Treatment |
| --- | --- |
| `Consumption`, `Income`, `Investment`, `Neutral` | Preserve stored roles and inheritance |
| Stored `Salary` | Mark inflows recognized as salary only through their category, then convert to `Income` |
| Stored `Loan` | Convert to `Consumption`, preserve loan links and list past inflows once for review |
| Linked refunds in different categories | Keep links and categories, point out the difference in the inspector |
| No role chosen, default `Consumption`, has bookings and all of them count as investment today | Set `Investment` once as an automatic role (zero stamp), before roles take precedence |
| Imported securities recognized by name | Resolve roles during import or migration, preserving user choices |

These principles apply to every step:

- **User choices stay.** The migration never replaces a role with one the user did not
  choose, except where `Salary` and `Loan` no longer exist. It keeps manual salary marks.
- **Expenses stay expenses.** `Loan` becomes `Consumption` so instalments keep counting.
  A payout, which counts as neither income nor expense today, would then reduce spending.
  GiroCrab lists past inflows in these categories so users can move payouts to a neutral
  category.
- **Automatic results stay visible.** Users can see and correct every role the migration
  sets. Categories with only some investment bookings stay unchanged.
- **Signals leave in two stages.** Once roles take precedence, keyword, merchant and
  account-kind checks no longer override a category's role. For a transition period they
  still classify uncategorized bookings. The last row of the classification table applies
  in full once starter rules have replaced these checks.

Document the resulting changes to historical reports before rollout.

## Confirmation

Test the classification table for both directions, including split parts and, after the
transition, uncategorized bookings. With the amount and effective role fixed, changing the merchant,
text, account kind, IBAN, salary flag or loan link must leave classification unchanged.

Use the coffee fund example to check that a user rule placed first wins over the
transfer rule and that the inspector explains why. Verify that an ambiguous match
assigns no category and that cancelling a refund link between uncategorized bookings
leaves both unchanged.

Extend the existing [role tests](../../girocrab-core/src/vault/categories/role_tests.rs),
[sync tests](../../girocrab-core/src/sync_merge/categories.rs) and schema fixtures to
cover the migration, inherited roles and explicit choices to inherit. Verify that
declining to recategorize the other side of a refund keeps the link and shows the
difference.

## Glossary

- **Stored role** (`role`) is the category's own role. `NULL` means inherit.
- **Effective role** (`effective_role`) is the nearest stored role, starting at the category
  itself, with `Consumption` as the fallback.
- **Zero stamp** (`role_ms = 0`) means nobody chose the role. A user choice wins on sync,
  even when the user chose to inherit.
- **Starter tree** is the set of categories supplied with a new vault. A database import
  can replace it while it is unchanged.
- **Duplicates** are copies of the same category created independently on different devices
  and combined during iCloud sync.
