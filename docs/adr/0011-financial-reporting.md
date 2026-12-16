# 0011 – Income, expenses, investments and cash flow

**Status** · Proposed\
**Date** · 2026-12-16\
**Discussion** · [#931](https://github.com/GiroCrab/GiroCrab/issues/931), [ADR 0003 revision](https://github.com/GiroCrab/GiroCrab/pull/3296), [review in #2860](https://github.com/GiroCrab/GiroCrab/discussions/2860#discussioncomment-20403178)

## Context

GiroCrab currently [counts investment purchases as expenses](../../girocrab-core/src/models.rs).
Increasing a monthly savings plan raises reported expenses, while selling investments
has no effect on either income or expenses. This makes it difficult to tell whether
living costs have gone up or more money has gone into savings.

The four roles proposed in the [revision of ADR 0003](https://github.com/GiroCrab/GiroCrab/pull/3296)
let us show both kinds of activity without introducing additional categories or settings.

## Decision drivers

- Users can compare living costs across months even when their savings plans change.
- Purchases and sales remain visible even when they cancel out.
- The same selection of bookings produces the same totals across platforms.

## Decision

We distinguish between income, expenses, investments and divestments. Subtracting
expenses from income gives the surplus available for saving or investing. Subtract
investment purchases from that surplus and add sale proceeds to get net cash flow.

| Monthly report | Savings plan only | With an additional sale |
| --- | ---: | ---: |
| Income | €3,000 | €3,000 |
| Expenses | €2,000 | €2,000 |
| **Surplus** | **€1,000** | **€1,000** |
| Investments | €500 | €500 |
| Divestments | €0 | €50,000 |
| **Net cash flow** | **€500** | **€50,500** |

In both months, the user spends €2,000 and retains a third of their income.
Selling securities makes more money available without changing either figure.

### How individual bookings contribute

ADR 0003 determines how to classify a booking. Each classified amount contributes
to at most one total, separately for each currency. For a split booking, count
the individual parts and leave out the parent amount.

| Role | Money in | Money out |
| --- | --- | --- |
| `Income` | Increases income | Reduces income |
| `Consumption` | Reduces expenses | Increases expenses |
| `Investment` | Increases divestments | Increases investments |
| `Neutral` | Excluded | Excluded |

An uncategorized credit counts as income and an uncategorized debit as an expense.
Returning €200 of €1,000 in rental income leaves €800 of income. If the repayment
falls in a month with no other income, that month shows −€200.

### Selling investments

Consider securities purchased for €1,000 and sold for €800. The user has made
€800 available while realizing a loss of €200.

GiroCrab records the full €800 as a divestment. The gain or loss belongs to
portfolio performance, where the acquisition cost can be taken into account.
This also allows cash flow reports to work with incomplete portfolio histories.
Dividends and interest payments normally count as income.

### Refunds across reporting periods

[ADR 0004](0004-refund-links.md#opt-in-refunds-netted-in-the-statistics) defines
when a linked refund can be applied to the original purchase. The report uses
the resulting amounts once, respecting the account selection and the user's
netting preference.

For a €100 purchase in January and a €30 refund in February, both in the same
spending category and within the selected accounts, the timing changes as follows.

| Expenses | January | February | Both months |
| --- | ---: | ---: | ---: |
| Netting off | €100 | −€30 | €70 |
| Netting on | €70 | €0 | €70 |

## Alternatives considered

- **Continue counting investments as expenses.** This reflects money leaving an
  account but makes it harder to compare the cost of living across months.
- **Exclude investments entirely.** Users would have little indication of why
  their available cash changed by more or less than their monthly surplus.
- **Show only net investments.** Buying and selling €50,000 worth of securities
  would look the same as making no trades.

## Consequences

Historical expenses decrease by the investment purchases previously counted as
spending. The investment activity remains visible in the new figures. Payments
excluded as neutral can make net cash flow differ from the change in bank balances.

The core supplies [the totals and contributions of selected bookings](../../girocrab-core/src/vault/bookings.rs)
for dashboards, selections, printouts, exports and the local API. Original bank
amounts stay unchanged. Before rollout, decide how API clients can distinguish
the new expense totals and which refund settings apply to API summaries.

## Confirmation

Check both monthly examples and both refund settings. A €600 debit split into €100
of consumption and €500 of investments reduces surplus by €100 and net cash flow
by €600. Compare totals for the same selection, currency and netting settings
across the dashboard, exports and API.
