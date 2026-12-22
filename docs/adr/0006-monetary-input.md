# 0006 – Amount input and exact amounts

**Status** · Proposed\
**Date** · 2026-11-25\
**Discussion** · [#1965](https://github.com/GiroCrab/GiroCrab/issues/1965); examples [#1937](https://github.com/GiroCrab/GiroCrab/issues/1937), [#1761](https://github.com/GiroCrab/GiroCrab/pull/1761)

## Context

Every frontend turns the text of an amount field into integer cents with rules
of its own. The same text can therefore give different amounts on different
platforms, and nothing catches the difference, because every result is a valid
number: on Android, `12.50` became 1.250,00 € ([#1937](https://github.com/GiroCrab/GiroCrab/issues/1937)).
An amount the app already knows can also change on its way through a form: the
form writes it as text and reads the text back, which fails for some regional
formats ([#1761](https://github.com/GiroCrab/GiroCrab/pull/1761#discussion_r4697292648)).

Two facts make amount text hard to read:

- `.` and `,` can each be a decimal or a grouping separator. Guessing from the
  digits ("a separator followed by three digits is grouping") turns a
  three-decimal amount into one 1000 times larger, and pasted text can come
  from a source in any format.
- The regional format does not say which key the user presses. The iOS decimal
  pad shows the separator of the active keyboard, not of the region, and
  Android's on-screen keyboards ignore a field's key filter. A field that
  accepts only the region's separator can leave the user without a decimal
  key; a field that treats the other one as grouping turns `15.56` into
  1556,00 €. [iOS decimal pad](https://developer.apple.com/forums/thread/107269) · [Android key filter](https://developer.android.com/reference/android/text/method/DigitsKeyListener)

## Decision drivers

1. The amount the user sees and approves is the amount that is saved or sent,
   on every frontend.
2. An amount from storage, an import or a calculation keeps its exact value
   when a form shows it and the user does not edit it.
3. Text the field cannot read with certainty is an error the user sees, never
   guessed, dropped or silently reinterpreted. Rejecting an amount is better
   than reading it wrong. An empty field, `0` and invalid text mean three
   different things.
4. Users can type with whichever decimal key their keyboard offers and read
   amounts in their regional format.
5. Forms can switch to these rules one at a time. Bank responses and files keep
   the rules of their own formats.

## Decision

### In short

| Situation | Rule | Example |
| --- | --- | --- |
| Typing and pasting | `.` and `,` are both decimal separators. Allow up to two decimals. Grouping is an error. | `12.50` and `12,50` are 12,50 €; `1.500` and `1.234,56` are errors |
| Showing | grouped without focus, ungrouped while editing | `1.234,56`, while editing `1234,56` |
| Copying an amount | write the exact amount without digit grouping or a currency marker | copy `1.234,56 €` as `1234,56` |
| Prefilling | the exact amount counts until the user changes the text | |
| Reading | one function in the core for every frontend, the same in every regional format | |

### 1. Reading the field's text

One rule reads an amount field's text, whether the user typed or pasted it, in
every regional format:

- `.` and `,` are both the decimal separator: `12.50` and `12,50` are `1250`
  cents. The separator may stand at either end: `,5` is `50` cents and `5,` is
  `500`.
- Text has no grouping. A second separator (`1.234,56`) or more than two
  decimals (`1.500`, `12,500`) is an error and blocks saving.
- Where the field allows negative amounts, `-` or `−` (U+2212, which the
  display formatters write) may precede the number. Elsewhere a sign is an
  error.
- In a field that takes a percentage, a trailing `%` follows rule 3.

A field accepts only the characters this rule allows and refuses every other
keystroke; where the platform cannot refuse a keystroke, the field shows an
error. It never drops or moves a character it accepted. From pasted text it
removes whitespace at either end and the symbol or ISO code of the field's
currency, which cannot change the number, and then reads the text by the same
rule.

### 2. Showing, prefilling and copying

While the field has no focus, it shows its amount in the user's regional
format, with grouping (`1.234,56`). While the user edits it, it shows the
amount without grouping (`1234,56`) and keeps exactly the text the user typed.
Grouping returns when the focus leaves the field.

A prefilled amount (a saved value, a preset, an import, a calculation) and a
successfully parsed edit stay in the form as exact cents. Focus changes
reformat the value. Saving uses the exact cents from the prefill or the valid
edit. Rule 1 validates user edits.

A copy action for an amount writes plain text directly from the exact cents.
It uses ASCII digits, an ASCII minus for negative amounts and two decimals.
It uses the regional decimal separator if it is `.` or `,`, and `.` otherwise.
For example, `1.234,56 €` copies as `1234,56`. Copying a selection from ordinary
text copies the selected text.

### 3. Percentages

A field that also takes a share of a total (the split editor) accepts a
trailing `%`, with or without a space before it. With `%`, the number is a
percentage: its decimals are not limited, and it may be negative where the
field allows negative amounts. The split calculation turns the percentage
into cents and rounds.

### 4. One parser in the core

One pure Rust function implements rules 1 and 3 for every frontend, so an
editor can check text without opening the vault. The frontend passes the text
and whether the field allows negative amounts and percentages.
Reading does not depend on the regional format, so the core needs no locale
data.

The function returns cents, a percentage, "empty" or an error that names the
problem. For a second separator, the error message says to leave out
thousands separators. An error blocks saving. Only an empty field or a
dedicated clear action removes an optional value; invalid text never clears or
zeroes an amount.

The function is new. The existing text parser, used by connectors, file
importers and search, stays as it is.

### 5. Exact amounts behind the field

The existing `*_cents` values are integers that count hundredths of the currency
unit. This is a fixed storage scale. For example, a stored value of `125000`
with currency `JPY` represents ¥1,250, where one yen is the currency's smallest
unit. The currency comes from the surrounding record or operation. A bridge
that cannot carry the full integer range, such as JavaScript numbers, passes
the amount losslessly, for example as an ASCII string of digits. A payment's
review and its submission use the same cents, and any edit requires a new
review. The core still enforces its business rules when it accepts or saves.

### Scope

These rules apply to monetary fields with a two-decimal amount contract whose
value is stored or submitted as integer hundredths of a currency unit. Examples
are EUR transfers and manual bookings, opening balances, budgets and splits in
two-decimal currencies on macOS, iOS, Linux, Windows and Android. A split amount
field can also take a percentage under rule 3 because the split calculation
produces a cent amount.

Quantities, weights, interest rates and unit prices with their own precision
use their own input rules. This includes the crypto purchase price, which is
stored at higher precision even though the depot can show a rounded value in
cents.

Bank responses, file imports, GiroCodes and other structured inputs are read
by the rules of their own format and hand exact cents to the form or operation.

## Not covered

- Currency-specific entry and rounding for currencies such as JPY, which
  uses whole units. A follow-up can use the existing storage for whole-yen
  amounts.
- Full precision for currencies with more than two decimal places, such as
  KWD, requires a storage representation that preserves smaller units.
- Calculator expressions in amount fields.
- The order in which forms switch to these rules ([#1965](https://github.com/GiroCrab/GiroCrab/issues/1965)).

## Alternatives considered

- **Guess grouping from the digits.** The core's existing text parser reads a
  separator followed by three digits as grouping. A German `1.500` would stay
  1.500 €, but a `12.500` typed by habit from another format would become
  `1250000` cents without notice (drivers 1 and 3).
- **Accept grouped amounts only on paste.** Under `de-DE`, `1.234,56` has a
  clear reading. A paste-only rule for that pattern makes the outcome depend
  on how the same text reached the field. Copying an ungrouped amount lets
  GiroCrab's copy actions work with the shared input rule. A lone separator
  in `1.500` still has two possible readings across formats (drivers 1 and 3).
- **Infer the format from the pasted text.** Most texts decide themselves
  (`1,234.56`, `1.234.567`), but a single separator with three digits after it
  (`1.500`) does not, so this still needs a guess or the field's format for that
  case (driver 3), on top of a set of pattern rules.
- **Accept only the region's decimal separator.** The keyboard may not offer
  it, which leaves the user without a decimal key (driver 4).
- **Fixed-decimal entry.** Digits shift in from the right, and nobody types a
  separator. Pasting needs a rule of its own, percentages in the split editor
  do not fit, and editing inside the number and screen reader output get
  harder.
- **Group digits while typing.** Each toolkit would need exact cursor mapping
  as text is inserted and removed, and screen readers announce characters that
  the formatting then moves. Grouping when the focus leaves avoids both.
- **Resolve a locale in the core.** The core would need locale data, such as
  CLDR through a new crate, with its license notice and binary size on every
  platform. Its separators could also disagree with the frontend formatter
  that wrote a prefill (driver 2).
- **Repair each form separately.** A form can write text its current parser
  accepts. Done across the app, this keeps duplicated parsing rules and the
  risk of changing an exact amount during prefill (drivers 1 and 2).
- **Parse with each platform's locale API.** The same rules would be
  implemented and tested on each platform (driver 1). Locale parsers also
  reject or regroup the other separator, as Qt does for `12.50` under `de-DE`
  (driver 4).
- **Change the existing text parser in place.** Connectors, file importers and
  search read amounts with it. A new reading of a string it accepts today could
  change imported amounts or search results (driver 5). A separate parser lets
  each form's switch-over check the inputs it accepted before.

## Consequences

- One input contract for every amount field once all forms have switched. Forms
  switch one at a time, and each switch needs a review of the inputs the field
  accepted before, especially in fields that round on purpose.
- Each frontend filters keystrokes and switches between editing and display
  text on focus. It no longer parses amounts itself.
- Typed or pasted grouping produces an error. For grouped text such as
  `1.234,56` from another app or a text selection, the field asks the user to
  leave out the grouping separator. GiroCrab's amount copy actions supply
  text the field can read directly.

## Confirmation

A core test matrix pins the cents or the error for each case. Numeric text gives
the same result in every regional format and for typed and pasted text. The
currency-marker example covers paste preprocessing.

| Input | Result |
| --- | --- |
| `12,50`, `12.50` | `1250` |
| `,5` / `5,` | `50` / `500` |
| `1500` | `150000` |
| `1234,56`, `1234.56` | `123456` |
| ` 12,50 € ` (pasted, EUR field) | `1250` |
| `−12,50`, `-12.50` | `-1250` where negatives are allowed, else an error |
| `1.500`, `12,500`, `1,234` | error: more than two decimals |
| `1.234,56`, `1,234.56`, `1.234.567` | error: second separator |
| `33,3 %`, `33.3%` (split editor) | 33.3 percent |
| `−10 %` (split editor) | minus 10 percent |

For each form that switches, tests show that:

- a prefill and edits to other fields keep the exact amount, including an
  `en-IN` prefill of `10000000` cents (shown as `1,00,000.00`) through focus
  and blur;
- invalid text, typed or pasted, cannot clear or zero an amount;
- where the app provides an amount copy action, `1.234,56 €` under `de-DE`
  copies as `1234,56` and `1,00,000.00` under `en-IN` copies as `100000.00`.
  Pasting the copied text preserves the exact cents, including the sign;
- a reviewed payment submits the same cents;
- the signed range works where negatives are allowed, and no precision is lost
  where the frontend uses JavaScript numbers.
