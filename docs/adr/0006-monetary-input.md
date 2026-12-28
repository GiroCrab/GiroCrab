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
| Typing and pasting | `.` and `,` are both decimal separators. Allow up to two decimals in every currency (percentages: rule 3). Grouping is an error. | `12.50` and `12,50` are 12,50 €; `1.500` and `1.234,56` are errors |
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
- Digits are the ASCII digits `0` to `9`.
- In a field that takes a percentage, a trailing `%` follows rule 3.
- Empty text or only whitespace means "empty". A sign, separator or marker
  without a digit is an error, and so is everything these rules do not name.

A field refuses keystrokes other than digits, `.`, `,` and, where allowed, a
sign or `%`. Where the platform cannot refuse a keystroke, the character stays
in the text and the rules here decide. The field never drops or moves a
character it accepted.

The text may carry a currency marker and whitespace around the number, as
pasted text often does. The core function ignores only these:

- whitespace at either end, including no-break spaces (U+00A0, U+202F);
- one marker of the field's own currency, before or after the number, with the
  whitespace next to it: its ISO code in upper or lower case, or the symbol the
  app itself shows for it, which the frontend passes along. A sign may stand on
  either side of a leading marker: `-€12,50` and `€-12,50` are both `-12,50`.

Everything else stays in the text and is an error: another currency's marker,
any marker in a field without a currency, a leading `+`, a sign after the
number, and whitespace inside the number, which is grouping (`1 234,56`).

Text that more typing can still complete, such as `-`, is no error while the
field has the focus; it becomes one when the focus leaves or the user saves.
Any other invalid text, such as a pasted `1.234,56`, shows its error at once.

### 2. Showing, prefilling and copying

While the field has no focus, it shows its amount in the user's regional
format, with grouping (`1.234,56`). While the user edits it, it shows the
amount without grouping (`1234,56`), in ASCII digits with `.` or `,` as the
separator, and keeps exactly the text the user typed. Grouping returns when the
focus leaves the field.

In both states the field shows two decimals in every currency, also in one that
is usually written without them: `1250` cents in JPY show as `12,50`, not
rounded to `12` or `13`.

A prefilled amount (a saved value, a preset, an import, a calculation) and a
successfully parsed edit stay in the form as exact cents. Focus changes
reformat the value, and the form never reads the grouped text back. Saving uses
the exact cents from the prefill or the valid edit. Rule 1 validates user edits.
Text it rejects stays in the field as typed, with the error, when the focus
leaves.

A copy action for an amount writes plain text directly from the exact cents.
It uses ASCII digits, an ASCII minus for negative amounts and two decimals.
It uses the regional decimal separator if that is `.` or `,`, and `.` otherwise.
For example, `1.234,56 €` copies as `1234,56`. Copying a selection from ordinary
text copies the selected text.

### 3. Percentages

A field that also takes a share of a total (the split editor) accepts a
trailing `%`, with or without a space before it. With `%`, the number is a
percentage. The separator and sign rules of rule 1 apply, the limit of two
decimals does not. The percentage is an exact decimal number with at most 28
digits, counted before and after the separator together; more digits are an
error and are never rounded away. Exponents (`1e3%`) are not allowed. The split
calculation turns the percentage into cents and rounds toward zero; a result
outside the cent range is an error.

In a field that takes no percentages, `%` is an error.

### 4. One parser in the core

One pure Rust function implements rules 1 and 3 for every frontend, so an
editor can check text without opening the vault. The frontend passes the text,
the field's currency and its symbol if it has one, and whether the field allows
negative amounts and percentages. Reading does not depend on the regional
format, so the core needs no locale data.

The function returns cents, a percentage, "empty" or an error that names the
problem; an amount outside the cent range is an error too. For a second
separator and for exactly three digits after a single one (`1.500`), the error
message says to leave out thousands separators and shows how (`1500`). An error
blocks saving. Only an empty field or a dedicated clear action removes an
optional value; invalid text never clears or zeroes an amount.

The function is new. The existing text parser, used by connectors, file
importers and search, stays as it is.

### 5. Exact amounts behind the field

The existing `*_cents` values are integers that count hundredths of the
currency unit. This scale is the same for every currency: `125000` with
currency `JPY` is ¥1,250. Two decimals are therefore exact in every currency,
and the core needs no table of currency decimals to read an amount. The
currency comes from the surrounding record or operation. A bridge that cannot
carry the full integer range, such as JavaScript numbers, passes the amount
losslessly, for example as an ASCII string of digits. A payment's review and
its submission use the same cents, and any edit requires a new review. The core
still enforces its business rules when it accepts or saves.

### Scope

These rules apply to monetary fields whose value is stored or submitted as
integer hundredths of a currency unit. Examples are transfers, manual bookings,
opening balances, budgets and splits on macOS, iOS, Linux, Windows and Android.
A split amount field can also take a percentage under rule 3 because the split
calculation produces a cent amount.

Quantities, weights, interest rates and unit prices with their own precision
use their own input rules. This includes the crypto purchase price, which is
stored at higher precision even though the depot can show a rounded value in
cents.

Bank responses, file imports, GiroCodes and other structured inputs are read
by the rules of their own format and hand exact cents to the form or operation.

## Not covered

- The third decimal of currencies such as KWD. It requires a storage
  representation that preserves smaller units; until then `1,500` is an error
  there too.
- Calculator expressions in amount fields.
- The order in which forms switch to these rules ([#1965](https://github.com/GiroCrab/GiroCrab/issues/1965)).

## Alternatives considered

- **Guess grouping from the digits.** The core's existing text parser reads a
  separator followed by three digits as grouping. A German `1.500` would stay
  1.500 €, but a `12.500` typed by habit from another format would become
  `1250000` cents without notice (drivers 1 and 3).
- **Accept grouping where it is unambiguous.** With two different separators,
  `1.234,56` and `1,234.56` each have one reading in every regional format, so
  accepting them would be safe. But `1.234` stays ambiguous and an error, so
  grouping would work in some amounts and fail in others. "No thousands
  separators" is one rule to explain and test. Accepting this form later is
  easy; withdrawing it would break habits.
- **Limit decimals by currency.** A JPY field would take whole amounts only. But
  banks and imports can deliver fractions, which are stored exactly, and the
  user could then not split such a booking into matching parts. The core would
  also need a table of currency decimals.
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
- Keyboards that offer only other digits or decimal keys, such as Arabic-Indic
  digits or `٫`, cannot enter amounts. This is a known limit.

## Confirmation

A core test matrix pins the cents or the error for each case. Numeric text gives
the same result in every regional format and for typed and pasted text. Cases
marked "pasted" cover markers and whitespace, which usually arrive that way. The
field is a EUR field unless the case says otherwise.

| Input | Result |
| --- | --- |
| `12,50`, `12.50` | `1250` |
| `,5` / `5,` | `50` / `500` |
| `1500` | `150000` |
| `0`, `0,00` | `0` |
| `-0` | `0` where negatives are allowed, else an error |
| empty or only whitespace | empty |
| `-`, `,`, `€` | error |
| `1234,56`, `1234.56` | `123456` |
| ` 12,50 € `, `12,50€`, `EUR 12,50`, `12,50 eur` (pasted, also with U+00A0 or U+202F) | `1250` |
| `-€12,50`, `€-12,50`, `−12,50 €` (pasted) | `-1250` where negatives are allowed, else an error |
| `$12,50`, `+12,50`, `12,50-`, `1 234,56` (pasted, also with U+202F) | error |
| `12,50 €` (pasted, field without a currency) | error |
| `−12,50`, `-12.50` | `-1250` where negatives are allowed, else an error |
| `1.500`, `12,500`, `1,234` | error: more than two decimals, with the hint on thousands separators |
| `12,3456` | error: more than two decimals |
| `1.234,56`, `1,234.56`, `1.234.567` | error: second separator, with the same hint |
| `33,3 %`, `33.3%` (split editor) | 33.3 percent |
| `−10 %` (split editor) | minus 10 percent where negatives are allowed, else an error |
| `33.3333333333333333333%` (split editor) | exactly this percentage |
| a percentage with 29 digits, `1e3%` (split editor) | error |
| `10 %` (field without percentages) | error |
| `1500` / `12,50` (JPY or KWD field) | `150000` / `1250` |
| `1,500` (JPY or KWD field) | error: more than two decimals |
| an amount outside the cent range | error |

For each form that switches, tests show that:

- a prefill and edits to other fields keep the exact amount, including an
  `en-IN` prefill of `10000000` cents (shown as `1,00,000.00`) through focus
  and blur;
- an amount edited to `1234,56` and shown as `1.234,56` after blur saves
  `123456`, also after the field gets and loses the focus again;
- a JPY prefill of `1250` cents shows its decimals with and without focus;
- a pasted `1.234,56` shows its error at once, a typed `-` only after blur or
  on saving;
- invalid text, typed or pasted, cannot clear or zero an amount;
- where the app provides an amount copy action, `1.234,56 €` under `de-DE`
  copies as `1234,56` and `1,00,000.00` under `en-IN` copies as `100000.00`.
  Pasting the copied text preserves the exact cents, including the sign;
- a reviewed payment submits the same cents;
- the signed range works where negatives are allowed, and no precision is lost
  where the frontend uses JavaScript numbers.
