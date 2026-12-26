# 0015 – Price series and value history are different kinds of data

**Status** · Proposed\
**Date** · 2026-12-22 (last status change)\
**Discussion** · [#3720](https://github.com/GiroCrab/GiroCrab/pull/3720)

<!-- Status: Proposed | Accepted | Rejected | Superseded by [NNNN](NNNN-title.md) -->

## Context

GiroCrab can show two kinds of curves for securities, and they are easy to mix up:

- **Value history** of a depot or a position (`depot_observations` → `depot_values`): what a bank or an import
  reported. Nothing is known about the days between two reports; the quantity may have changed.
- **Price series** of one security (`security_prices`): the price a source states for a day. It does not depend on
  what the user held and can be loaded again.

A first version filled gaps of the position value history with *quantity × price*. That shows a value as fact on days
when only a price is known. It is also wrong across a split: price portals restate old prices in the new units, a
quantity reported earlier stays in the old ones.

## Decision drivers

1. Never show a figure as fact that the data does not support.
2. The user can tell from the screen which kind of curve they look at.
3. The app fetches no prices by itself and depends on no online service.

## Decision

1. **The two are never mixed.** No *quantity × price* for days without a report, no stored estimates. Prices enter no
   sum, no gain and no value history.
2. **A single position shows only its price series.** Its value history makes no sense without gapless data. The value
   history stays at depot level.
3. **Prices come from a manual import** per position and can be corrected: a new import replaces the day, a price typed
   in by the user outranks it (`manual` > `import` > `service` > `bank`), and the newest change wins between devices.
4. **Prices are stored as the source states them.** They are not converted between currencies or recalculated for a
   split; `units_date` records the day whose units a price is in, if the file tells. If a file shares at least two
   days of the same currency with the stored prices and all of them differ by one clear factor, it can only replace
   the whole imported series, and only when the user says so. Days the file has no price for are then removed; prices
   typed in by the user stay.
5. **Coins follow the same rules.** Their key is `crypto:<ticker>`. Four coins with a confirmed ISIN keep their prices
   stored under it, so older versions still find them; both keys are read as one series. A ticker that may stand for two
   things joins nothing. On a click, the price window loads the
   missing daily prices from the source the app already uses for coins (`service`). No new estimated depot values are made from
   them (macOS app; the Linux app still offers the older gap filling). Values estimated earlier stay, marked as „Berechnet“.

## Not covered

- Automatic price sources (none planned). Daily prices of coins are loaded only when the user asks for it (decision 5).
- **A calculated value history.** It would need a complete transaction history, a complete price series and split
  handling (forward and reverse), and a decision of its own.
- **Split data.** The source would be the split events of the chart answer (`events.splits`); a CSV mostly has none.
  They are not stored today. A table can be added later and filled by importing the answer again, as long as the
  portal offers it.

## Alternatives considered

| Option | Why not |
| --- | --- |
| Fill gaps of the value history with *quantity × price* | Presents an assumption as a value; wrong after trades and splits (driver 1). |
| Reconstruct the quantity from `security_transactions` now | The list may be incomplete and has no splits (driver 1). |
| Recalculate stored prices after a split | Files often do not name it; replacing the series is safe. |
| Only a price series, no estimates (**chosen**) | – |

## Consequences

- A position without imported prices shows only the bank's prices (value ÷ quantity of a fetch) on the days it was fetched.
- Wording matters: *Wert* is a value, *Kurs* a price.
- Old and new units can still end up in one series without notice if a file shares fewer than two days with the stored
  prices, or through a merge between devices; replacing the series repairs it.

## Confirmation

- Core tests in `girocrab-core/src/security_prices/tests.rs`.
- Review checklist: a change that computes a value from a price series or sums `security_prices` goes against this ADR.
