# 0008 – The core names why a booking is a transfer

**Status** · Proposed\
**Date** · 2026-12-04\
**Discussion** · #2211, #2401

## Context

#2211 lists places where the same booking is explained differently on each platform. The
transfer banner is the clearest case:

- the core decides `FlowKind::Transfer` itself — `merchants::classify_by_kind` from the
  category role and the booking's words, `vault::bookings::BookingFinisher::finish_with`
  from an own-account IBAN (#94), a bank ↔ payment-service pair (#302) and an invisible loan;
- Android ignores that decision in its detail view and derives the banner from its own
  criteria (own-account name match, `"umbuchung"` / `"eigenübertrag"` in the purpose,
  `BookingDetailSheet.kt:226-240`);
- Windows derives the reason from text keywords (`transfer_reason()` in
  `GiroCrabWindows/src/daily.rs:134-147`), with a generic fallback;
- after Android Stufe 2 (#1430, PR #2311) the app receives the core's decision as
  `isTransfer`, but no front end reads it yet.

So the decision is already shared and the *explanation* is not. A user should not have to know
which platform they are on to understand why a booking does not count as income or spending.

## Decision drivers

1. One booking, one statement: the reason must read the same on every platform.
2. The decision stays in the core (#2211); front ends translate, lay out and operate.
3. A small, reviewable step — transfers first, not a general reasons framework.
4. No new front-end heuristics: existing core heuristics are *named*, not duplicated.

## Decision

- `Booking.transfer_reason: Option<TransferReason>` is part of the core snapshot. The enum
  names the mechanism:
  `NeutralCategory`, `OwnAccount`, `CardSettlement`, `PaymentServicePair`,
  `LoanOutsideView`, `TextHint`.
- `merchants::classify_with_reason` returns `(FlowKind, Option<TransferReason>)`;
  `classify_by_kind` keeps its signature and drops the reason, so existing call sites and
  tests stay valid.
- `BookingFinisher::finish_with` sets and clears the reason at every place where it sets or
  clears the flow, so `transfer_reason.is_some()` holds exactly when `flow` is `Transfer`.
  There is deliberately no `Unknown` variant: a new mechanism gets a variant.
- Front ends render the variant. They must not derive a transfer reason from category names
  or booking texts any more; the reason is translated like `payment_method` (i18n stays in
  `i18n.rs` and in the front end).

## Not covered

- Other flows (salary, category suggestions, the recipient check in #2401) keep their current
  shape; they can follow the same pattern later.
- The pairing and own-account heuristics (#302, #94) are unchanged — this ADR only names them.

## Alternatives considered

- **Reason as a rendered German sentence in the core.** Rejected: it moves translation into
  the data model, and the front ends translate other fields themselves (English UI included).
- **A mapping table per client over a shared enum.** Rejected: three copies drift, which is
  exactly the failure described in #2211.
- **Derive the reason in the UI from `flow` plus the texts.** Rejected: keeps the heuristics in
  three places; the texts differ per bank and per import.
- **A record `{ code, detail }` with the matched keyword or IBAN as data.** Deferred: no
  consumer needs it yet, and the booking already carries the IBAN.

## Consequences

- Every `Booking` literal sets the field; the compiler enforces it for new ones.
- The enum extends the public bindings (Kotlin, Swift, Qt, Windows). An exhaustive `when` in a
  client turns a new variant into a compile error instead of a silently missing banner.
- Tests: one per mechanism, including the case from #2211 — a neutral category renamed to a
  word without a built-in role keeps both its flow and its reason.
- Re-evaluate when a flow needs more than one reason at the same time, or when a front end
  needs the matched keyword as data.

## Confirmation

`cargo test -p girocrab-core transfer` covers the reason tests next to the existing flow tests.
Review rule: a new way of recognising a transfer adds a `TransferReason` variant — never a
front-end heuristic.
