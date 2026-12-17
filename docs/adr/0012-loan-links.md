# 0012 – Loan links and repayment accounting

**Status** · Proposed\
**Date** · 2026-12-16\
**Discussion** · [#931](https://github.com/GiroCrab/GiroCrab/issues/931), [#2345](https://github.com/GiroCrab/GiroCrab/issues/2345), [ADR 0003 revision](https://github.com/GiroCrab/GiroCrab/pull/3296)

## Context

GiroCrab lets users track the outstanding balance of a loan by linking payments
from their accounts to it. Today, this link can also [override the classification
of a payment](../../girocrab-core/src/vault/bookings.rs).

This combines two questions that users may want to answer independently.

- What am I spending my money on?
- Which loan am I repaying?

Someone financing a car may want to see their monthly instalments alongside fuel,
insurance and maintenance. Someone who already recorded the full purchase price as
an expense may want to exclude the principal repayments from their spending figures.
Both should be able to track the same outstanding balance.

The [proposed revision of ADR 0003](https://github.com/GiroCrab/GiroCrab/pull/3296)
therefore removes `Loan` as a category role. This ADR describes how GiroCrab can
continue to manage loans independently of financial classification.

## Decision drivers

- Users who know only their monthly instalment can track a loan with minimal effort.
- Users who know the breakdown can reconcile the balance with their lender.
- Recategorizing a payment leaves the outstanding balance unchanged.

## Decision

### Loans as relationships

A loan remains an account of kind `Loan`. A booking or an individual split part
can be linked to that account.

The category determines how the payment contributes to financial reports.
The link identifies the loan whose balance it affects. Changing the category
leaves the loan calculation unchanged. Removing the link recalculates the balance
and preserves the booking's category and amount.

### Principal and interest

Most users know the amount of their monthly instalment. Some also know exactly
how much goes towards principal and interest.

[GiroCrab already estimates this breakdown](../../girocrab-core/src/loans.rs) from
the outstanding balance and the configured interest rate. That is useful when
only the total payment is available, but causes problems when users have already
entered the breakdown themselves.

Consider a €350 payment that includes €300 principal and €50 interest. If a user
links only the €300 principal, the core may deduct another €50 of estimated
interest and reduce the debt by just €250.

To accommodate both cases, the existing loan link gains a payment kind.

| Payment kind | Meaning |
| --- | --- |
| Instalment (*Rate*) | GiroCrab estimates interest and applies the remainder to principal. |
| Principal (*Tilgung*) | The full amount reduces the outstanding principal. |
| Interest (*Zinsen*) | The payment covers interest. The outstanding principal stays the same. |

An ordinary instalment remains the default. Users who are happy with the existing
calculation can continue to link the whole payment. Without a configured interest
rate, the full instalment reduces principal.

### Example

A user is repaying a car loan with an outstanding balance of €10,000. They can
link their entire monthly instalment of €350 and let GiroCrab estimate the interest.
Alternatively, they can split the payment according to their bank statement.

| Amount | Category | Loan | Payment kind |
| --- | --- | --- | --- |
| €300 | Auto → Anschaffung | Autokredit | Principal |
| €50 | Finanzierungskosten | Autokredit | Interest |

Assuming the estimated interest was also €50, both approaches leave an outstanding
balance of €9,700.

The user can then make an extra repayment of €2,000 by linking it as principal.
This reduces the outstanding principal to €7,700. Their regular instalments
continue to use the automatic interest calculation.

### Calculating the outstanding balance

GiroCrab continues to calculate the outstanding balance of a manually tracked
loan from a known balance at the end of a given date and payments made afterwards.

Explicit principal and interest amounts take precedence over estimates for the
corresponding repayment. Count interest once. An extra principal payment reduces
the balance used for future estimates and leaves earlier accrued interest unpaid
unless it was settled separately.

## Alternatives considered

- **Keep the loan category role.** Users would have to choose between describing
  the purpose of a payment and describing how it was financed.
- **Require a split for every instalment.** This makes loan tracking tedious for
  users who are happy with an estimate.
- **Choose a calculation mode for the entire loan.** This makes occasional extra
  repayments and corrections difficult to accommodate.

## Consequences

Existing loan links retain their current calculation until the user supplies a
more precise breakdown. A split alone gives no indication of which part is principal.

A user's choice of payment kind must survive editing, imports, synchronization
and rerunning automatic matching rules. The migration of existing categories
with the `Loan` role remains an open question in the revision of ADR 0003.

## Open questions

- How should separately booked principal and interest payments be associated
  with the same repayment period?
- How should GiroCrab handle differences between previously estimated and
  subsequently entered interest?
- How should partial payments and reversals affect the calculation?

## Confirmation

Check the whole payment and split in the example against the same starting
balance. Linking only the €300 principal must also leave €9,700 outstanding.
Verify that changing the category leaves the balance unchanged and that rerunning
a rule or syncing the loan preserves the user's breakdown.
