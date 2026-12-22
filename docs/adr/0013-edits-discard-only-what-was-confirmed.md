# 0013 – Edits discard only what was confirmed

**Status** · Proposed\
**Date** · 2026-12-22\
**Discussion** · [#2648](https://github.com/GiroCrab/GiroCrab/issues/2648)

## Context

Some edits discard more than the user asked to change. Assigning a category to
a split booking removes its parts, and with them any loan links on those parts.

Today each app decides whether to ask first, based on the rows it has loaded.
The core does not check the answer. This has three effects:

- Apps disagree. For a mixed selection, macOS and Linux offer to replace the
  splits, while Windows leaves them out.
- The user may confirm something other than what is deleted, because a sync
  changed the booking while the question was open.
- A selection can end up half changed. macOS and Linux write one booking at a
  time and stop at the first error.

[ADR 0014](0014-core-ui-boundary.md) (proposed) gives the core the decision about
what an edit discards and when to ask. This ADR settles what the core and its
callers can rely on when the edit is written.

## Decision drivers

1. Nobody loses data they were not shown.
2. The same edit has the same result on every platform.
3. Edits that discard nothing stay a single step.

## Decision

**An edit discards only what its caller was shown and has confirmed.** Without a
confirmation, bookings that would lose something stay unchanged. With an
outdated one, the core refuses the whole edit.

A loss is anything the edit removes or deactivates beyond the value the user
chose to change. Replacing a note is not a loss. Removing the parts of a split
by assigning a category is one. When the user edits the split itself, the parts
are the chosen value, including their categories, notes and tags. The loss is a
loan or refund link on a dropped part. A link that moves to a replacement part
([ADR 0004](0004-refund-links.md)) is not lost.

1. **Ask before a loss.** The core tells the caller what an edit would discard.
   The caller confirms exactly that. A confirmation covers one requested change.
   It becomes invalid only when what that change would discard is different. The
   caller then has to ask again. An edit without a loss needs no preview.
2. **One operation per selection.** Without a confirmation, the core leaves out
   the bookings that would lose something, changes the others together and
   reports what it left out. If that leaves no booking to change, it refuses the
   edit. If writing fails, nothing changes.
3. **Undo is an edit too.** It restores what the edit changed. If any of those
   values has changed since, the core refuses the whole undo instead of
   overwriting the newer value. If a loss cannot be restored, the caller learns
   this before confirming.

The rules apply to every caller, including the local API. A caller that cannot
ask cannot cause a loss.

The core already has examples of the mechanism. `restore_refund`
(`refunds/api.rs`) only undoes the exact unlink its token names. `unlink_refund`
refuses when the link has changed, but only if the caller passes the state it
showed. `add_tag_to_bookings` (`tags.rs`) changes a selection in one transaction,
leaves out split bookings and reports them.

## Not covered

- How a preview is represented and compared, and the order of migration
  ([#2648](https://github.com/GiroCrab/GiroCrab/issues/2648)).
- How apps word the question and refresh their views after an edit.
- Fetches, imports and iCloud merges.
- Restoring a backup and deleting tags. They can follow the same rule but
  affect more than individual bookings.

## Alternatives considered

- **Each app keeps its own check.** It can only judge the rows it has loaded,
  and every new app has to repeat the rules.
- **A `confirmed` flag.** It shows that someone was asked, but not whether they
  saw the current loss.
- **One revision for the whole vault.** Every background fetch would invalidate
  an open question.
- **Refuse a whole selection without a confirmation.** One split booking would
  block an edit that is harmless for all the others.
- **Rely on undo alone.** The user may not notice the loss in time, and some
  losses cannot be restored.

## Consequences

- Apps drop their own checks and show what the core reports.
- Apps need one call for a whole selection instead of one call per booking.
- An edit that may discard something needs an extra read.
- One booking changed in the meantime blocks the undo of a whole selection.
  We accept this because a partial undo is harder to understand.
- The local API changes. `set_splits` currently removes the loan links of
  dropped parts without asking. It will refuse such edits until the caller can
  confirm them.
- Until an operation has moved to this rule, its current risks remain.

## Confirmation

Each operation that moves gets core tests:

- Without a confirmation, bookings that would lose something stay unchanged and
  are reported.
- An outdated confirmation or a failed write leaves the whole selection unchanged.
- An unrelated change does not block the edit.
- Undo refuses to overwrite newer values.
