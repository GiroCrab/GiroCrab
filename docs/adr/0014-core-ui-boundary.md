# 0014 – The core owns business decisions

**Status** · Proposed\
**Date** · 2026-12-18\
**Discussion** · [#3404](https://github.com/GiroCrab/GiroCrab/issues/3404), [#2211](https://github.com/GiroCrab/GiroCrab/issues/2211), [#2648](https://github.com/GiroCrab/GiroCrab/issues/2648), [#3756](https://github.com/GiroCrab/GiroCrab/issues/3756)

## Context

GiroCrab started as a macOS app. The idea behind sharing a Rust core was to bring
GiroCrab to more platforms while giving each a native interface. With one interface,
a rule in a view could look like a harmless shortcut. Building the other apps made
it clear how much a second front end had to know to reach the same decision.

For example, the core already classified transfers, yet Android and Windows each
tried to work out why a booking was a transfer. They could give different explanations
for the same booking. [ADR 0008](0008-core-flow-reasons.md) settled that case.
Contributors face the same question whenever a feature crosses the boundary between
the core and the UI.

## Decision drivers

1. Users can rely on the same figures, decisions and explanations across platforms.
2. Contributors can tell where a rule belongs, even when only one app uses it today.
3. Each app can follow the conventions of its platform.

## Decision

**Given the same data, settings and user intent, the core makes the same business
decision for every platform.** The core also supplies the reason when users need
an explanation. Each front end chooses how to present the result and how users
interact with it.

| Responsibility | Owner |
| --- | --- |
| What a booking means and why it was classified that way | Core |
| How balances, totals and other financial figures are calculated | Core |
| Which operations are allowed and what makes an entry valid | Core |
| What an edit changes, skips or discards | Core |
| When confirmation is required and what the user stands to lose | Core |
| Whether an edit can be undone and what undo restores | Core |
| Which data an edit affects, including which views need fresh data for a given filter | Core |
| Which kinds of data have to be hidden, for example in privacy mode or a bug report picture | Core |
| Wording, translation and display formatting | Front end |
| Layout, navigation, selection and accessibility | Front end |
| How hidden data is covered on screen | Front end |
| How users enter values, confirm an action or invoke undo | Front end |
| When to load data and how to keep the interface responsive | Front end |
| Integration with native platform features | Front end |

A useful question in review is **could two apps implement this differently and
disagree about the user's money, what an action does, why it is allowed or what
has to stay private?**
If so, put the rule in the core.

For example, a phone may offer a numeric keypad and a desktop app may accept a
pasted amount. The core decides what amount the input represents and whether it is
valid for the operation. The front end decides where and when to show any error.

Privacy follows the same split. A tag can name a person, so the core classifies
tag names as personal. A view names the kind of data it shows, and the front end
chooses how to cover it.

A front end can offer a feature before the others do. Its business rules belong in
the core from the first implementation. When the core lacks an answer, extend it
where the decision is made so that every caller can use the answer.

## Not covered

This decision leaves the design of individual screens, the choice of UI framework
and the order in which features reach each platform to the respective apps.
Separate ADRs can describe how the boundary applies to a particular feature.

## Alternatives considered

- **Move a rule into the core when a second app needs it.** This makes the first
  implementation quicker, but the next contributor has to discover the rule in
  another app and work out which details are intentional.
- **Have the core prescribe the entire interaction.** This would make screens more
  uniform at the cost of tying shared rules to platform conventions. A confirmation
  can carry the same meaning in a desktop dialog and a mobile sheet.

## Consequences

A feature for one platform may require a core change. In return, the next platform
can reuse the decision and its tests. Existing overlaps can move into the core as
the relevant features change. Remove the local rule when the front end adopts the
shared decision.

## Confirmation

During review, use the table to check where each new rule lives. Test the decision
and its reasons in the core. In the front end, verify that users see the result and
can act on it. When two apps disagree, capture the case in a shared regression test.
