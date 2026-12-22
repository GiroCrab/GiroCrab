# 0003 – Category roles

**Status** · Proposed\
**Date** · 2026-11-24\
**Revised** · 2026-12-22\
**Discussion** · [#931](https://github.com/GiroCrab/GiroCrab/issues/931), [#1662](https://github.com/GiroCrab/GiroCrab/issues/1662), [#1833](https://github.com/GiroCrab/GiroCrab/pull/1833), [review in #2860](https://github.com/GiroCrab/GiroCrab/discussions/2860#discussioncomment-20403178)

## Summary

You can tell how GiroCrab counts a booking from its category and amount.
Each category has one of four financial roles, which subcategories inherit unless
they have their own. GiroCrab can assign categories automatically and show you why.
If you correct the category, the new role determines how the booking counts.

## Context

The work started in [#1833](https://github.com/GiroCrab/GiroCrab/pull/1833) introduced
roles so users could give their own categories financial meaning. Today the core still
[checks the merchant, account kind and booking text](../../girocrab-core/src/merchants.rs)
and [applies further overrides](../../girocrab-core/src/vault/bookings.rs). For example,
the word `Sparplan` can make a payment count as an investment even after the user moves
it to a spending category.

This revision proposes separating **categorization** (which category a booking belongs
to) from **classification** (how it counts in reports). The current implementation
has six roles. The four-role model below is proposed.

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

1. **Explicit user choices.** Respect manual category assignments and manual links.
   Ask the user to resolve conflicts between them before changing either.
2. **User rules.** Apply the first matching category rule in priority order.
   A rule that only adds tags leaves the category open.
3. **Automatic transfer detection.** Check both sides after manual choices and user
   rules. If either side has a non-neutral category, skip automatic pairing. Otherwise,
   assign a neutral category to any uncategorized side of a detected pair. Both sides
   must have the effective role `Neutral`, but their categories may differ.
4. **Built-in rules.** Apply a matching built-in category rule to any remaining
   uncategorized booking.
5. **No match.** Leave the booking uncategorized.

For example, you manage the office coffee fund in a separate `Tagesgeld` account.
A rule for payments from your personal account to the fund's IBAN assigns
`Essen & Trinken → Kaffee` (`Consumption`). Your €10 contribution counts as €10 of
personal spending. Even though GiroCrab knows both IBANs, it cannot automatically
pair these bookings as an internal transfer. The fund can record its receipt as income.

Booking text, merchant and account kind can help a rule choose a category. Once
the category is set, these signals cannot override its role.

### Explaining a booking in the inspector

The core supplies two answers for each booking or split part. Front ends display them
without repeating the detection logic, following the approach in
[ADR 0008](0008-core-flow-reasons.md).

- **Why this category?** Show a manual assignment, the user or built-in rule that
  matched and what triggered it, or the reason for automatic transfer detection.
  If no rule matched and the booking remains uncategorized, say so.
- **Why does it count this way?** Show the effective role and, when inherited, the
  category it came from. Identify the default `Consumption` role when no ancestor
  supplies one. For an uncategorized booking, explain that the amount's sign decides.

For the €10 contribution above, the inspector could show “Your rule ‘Kaffeekasse’
matched the recipient IBAN” and “Spending · Consumption inherited from Essen & Trinken”.

The explanation is read-only. Users can override automatic assignments by choosing
a category or adding their own rule. Built-in rule editing is outside this proposal.

### Relationships and booking properties

**Salary.** The salary flag identifies payments for the pay cycle. Automatic detection
and manual overrides remain available. The built-in `Gehalt` category uses `Income`.

**Loans.** A link identifies the debt a payment affects. A user can count a car
instalment as consumption, investment or neutral without changing the outstanding
balance. A separate loan decision will cover principal and interest.

**Transfers.** Users can distinguish an unlinked transfer to a savings account
from a rental deposit by choosing different neutral categories. Neither needs a
counterpart. When both bookings are available, users can link them manually or
let GiroCrab detect the pair.

Both sides of a linked transfer must have the effective role `Neutral`. Their
categories may differ. Ask before changing an incompatible category during manual
linking. If a user later chooses a non-neutral category, offer to remove the link
and keep the other booking's category. Remember rejected matches so automatic
detection cannot recreate them.

The core derives `is_linked_transfer` from the presence of a transfer link. It
stores no separate transfer flag for classification. The inspector explains how
the pair was linked separately from why each booking received its category.

**Refunds.** A newly linked refund must share the original purchase's category. For split
bookings this applies to the linked parts. If both sides are uncategorized, ask the
user to choose one category for both before linking. Cancelling leaves both unchanged.

For a €100 purchase in `Kleidung`, a €30 refund in `Freizeit` would still produce €70
of total spending if both roles were `Consumption`. But `Kleidung` would show €100
and `Freizeit` would fall by €30. Matching the category gives the correct €70 for
`Kleidung` across the two bookings. This requires revisiting the linking workflow in
[ADR 0004](0004-refund-links.md). Netting across periods remains optional.

## Not covered

- Aggregating and presenting financial totals, including investment proceeds.
- Calculating loan balances, finding transfer pairs and allocating linked refunds.
- Editing built-in rules or configuring individual detection mechanisms.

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
  categorization or relationship detection. Historical reports may change.
- The core must retain enough information to explain automatic assignments.
  Front ends use the core's [`Category`](../../girocrab-core/src/models.rs) fields
  `role` and `effective_role` for the stored and resolved roles.

## How sync and imports preserve a choice

Choosing a role through `Vault::set_category_role` records the time in `role_ms`.
Choosing “inherit” clears the stored role and records the time too. Both choices protect
the starter tree from replacement on the next database import. When seeding roles, the core
only fills empty roles with a zero stamp and leaves the stamp at zero.

The [iCloud merge](../../girocrab-core/src/sync_merge/categories.rs) keeps the newer
`role` and `role_ms` together. When it combines duplicates, it keeps each copy's role
on that copy. At read time, `role_winners` applies the latest user choice across the
copies. An automatic role stays with its original copy. Copying a role into the surviving
category during sync would make the result depend on which devices synced first.

## Migration

The existing [schema steps](../../girocrab-core/src/schema.rs) introduced six roles.
For example, `Gehalt` under `Einnahmen` received `Salary`, while `Gehalt` under
`Umbuchungen` inherited `Neutral`. A new migration must respect that distinction.

| Existing state | Proposed treatment |
| --- | --- |
| `Consumption`, `Income`, `Investment`, `Neutral` | Preserve stored roles and inheritance |
| Stored `Salary` | Convert to `Income`. First mark inflows recognized as salary only through their category |
| Stored `Loan` | Convert to `Consumption`, preserve loan links and list past inflows once for review |
| Linked refunds in different categories | Keep links and categories, point out the difference in the inspector |
| No role chosen, default `Consumption`, has bookings and all of them count as investment today | Set `Investment` once, before roles take precedence |
| Imported securities recognized by name | Resolve roles during import or migration, preserving user choices |

The `Investment` step follows the existing
[income step](../../girocrab-core/src/vault/categories/income_seed.rs): it assigns the
role to the topmost matching category, leaves the stamp at zero and also covers categories
created by a later import. Categories without bookings or with only some investment
bookings stay unchanged.

Once roles take precedence, keyword, merchant and account-kind checks no longer override
a category's role. For a transition period they still classify uncategorized bookings.
The last row of the classification table applies in full once built-in rules and
transfer detection have replaced these checks.

Converting `Salary` and `Loan` keeps each role's stamp, so a user choice stays a user
choice.

If two devices reach different results for the same category before syncing, the merge
settles on one. When nobody chose a role and the category has the same parent on both,
`Investment` wins over no role, even if only the device with fewer bookings set it.
We accept this because the role is visible and can be corrected.

**Loans.** Instalments keep counting as expenses. A payout currently counts as neither
income nor expense. Under `Consumption`, a €10,000 payout would reduce spending by
€10,000. GiroCrab therefore lists the inflows in converted categories once, so users
can move payouts to a neutral category.

**Salary.** Some inflows are recognized as salary only because of their category, without
a salary code, keyword or mark. The migration marks them as salary so they still start a
pay cycle. It keeps existing “not salary” marks and skips split bookings, because a mark
covers the whole booking. Those need a manual mark.

A mark also applies to other inflows from the same IBAN, past and future. This can include
expense reimbursements, which users can mark as not salary. New payments without an IBAN
or another salary signal need a manual mark.

**Refunds.** The shared category is required only for new links. Existing links between
different categories keep working. The migration changes neither the links nor the
categories.

Document the resulting changes to historical reports before rollout.

## Confirmation

Test the classification table for both directions, including uncategorized bookings
and split parts. With the amount and effective role fixed, changing the merchant,
text, account kind, IBAN, salary flag or loan link must leave classification unchanged.

Use the coffee fund example to check that a user rule wins over transfer detection
and that the inspector explains why. Link and unlink two differently categorized
neutral bookings. Only the link indicator should change in their classification
details. Verify that rejected matches stay unlinked and that cancelling a refund
link between uncategorized bookings leaves both unchanged.

Extend the existing [role tests](../../girocrab-core/src/vault/categories/role_tests.rs),
[sync tests](../../girocrab-core/src/sync_merge/categories.rs) and schema fixtures to
cover the migration, inherited roles and explicit choices to inherit. Include a loan
payout, a salary recognized only through its category (also in a split booking), an
existing refund link between different categories, and two devices with different results.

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
