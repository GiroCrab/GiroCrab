//! The report HTML: header, booking tables, totals and the paginator script.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::format::{day, first_line, iban_groups, js_string, money, parse_day, same_text};
use super::{
    PrintReportAccount, PrintReportData, PrintReportDirection, PrintReportFormat, PrintReportLogo,
    PrintReportOptions, PrintReportPaper, PrintReportRow, print_report_assets,
};
use crate::export::esc;
use crate::i18n::{tr, trf, trn};

type Row<'a> = &'a PrintReportRow;
type EndOfDay = HashMap<String, i64>;

/// Rows after the direction filter, in print order (date, then id).
pub(crate) fn printed_rows<'a>(
    rows: &'a [PrintReportRow],
    options: &PrintReportOptions,
) -> Vec<Row<'a>> {
    let mut out: Vec<Row> = rows
        .iter()
        .filter(|r| options.direction.includes(r.display_amount_cents()))
        .collect();
    out.sort_by(|a, b| {
        let order = a.date.cmp(&b.date).then(a.id.cmp(&b.id));
        if options.newest_first {
            order.reverse()
        } else {
            order
        }
    });
    out
}

/// ISO code of a row's currency; an empty one means EUR.
fn code<'r>(r: Row<'r>) -> &'r str {
    if r.currency.is_empty() {
        "EUR"
    } else {
        &r.currency
    }
}

/// Currency of the totals (#569): EUR when a row is in EUR, else the first code
/// alphabetically. The other currencies follow under "Zusätzlich". Never the first
/// row's, which would change with the sort order (#3098).
fn totals_currency<'r>(rows: &[Row<'r>]) -> &'r str {
    rows.iter()
        .map(|r| code(r))
        .min_by_key(|c| (*c != "EUR", *c))
        .unwrap_or("EUR")
}

/// End-of-day balances of the accounts of some rows, one entry per account currency
/// (EUR first): its accounts and their balances summed, never across currencies (#569,
/// #3098); `None` when one of them has no balances.
struct DayBalances(Vec<(String, Vec<i64>, Option<EndOfDay>)>);

impl DayBalances {
    /// Entry of the currency of `account`.
    fn index(&self, account: i64) -> Option<usize> {
        self.0.iter().position(|(_, ids, _)| ids.contains(&account))
    }
}

/// Income, expenses and net amount of a set of rows.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Totals {
    pub income_cents: i64,
    pub expense_cents: i64,
    /// The movement of the account: the sum of the shown amounts, whatever their role.
    pub net_cents: i64,
}

/// Income and expenses in `currency` only (#569), from each row's KPI share.
pub(crate) fn totals(rows: &[Row], currency: &str) -> Totals {
    let mut t = Totals::default();
    for r in rows.iter().filter(|r| code(r) == currency) {
        t.income_cents += r.income_cents;
        t.expense_cents += r.expense_cents;
        t.net_cents += r.display_amount_cents();
    }
    t
}

/// Net amount per currency other than `primary`, by code; zero sums are left out.
pub(crate) fn extra_currencies(rows: &[Row], primary: &str) -> Vec<(String, i64)> {
    let mut nets: BTreeMap<&str, i64> = BTreeMap::new();
    for r in rows.iter().filter(|r| code(r) != primary) {
        *nets.entry(code(r)).or_default() += r.display_amount_cents();
    }
    nets.into_iter()
        .filter(|(_, net)| *net != 0)
        .map(|(c, net)| (c.to_string(), net))
        .collect()
}

/// Payment reference as printed; empty when it only repeats the payee.
pub(crate) fn display_purpose(r: Row, first_line_only: bool) -> String {
    let purpose = if first_line_only {
        first_line(&r.purpose)
    } else {
        &r.purpose
    }
    .trim();
    if same_text(purpose, r.counterparty.trim()) {
        String::new()
    } else {
        purpose.to_string()
    }
}

/// The printout as one HTML document (`<!doctype html>` … `</html>`).
pub fn render_print_report(
    report: &PrintReportData,
    options: &PrintReportOptions,
    paper: &PrintReportPaper,
    format: &PrintReportFormat,
) -> String {
    Builder {
        report,
        options,
        format,
        german: PrintReportFormat::german(),
    }
    .html(paper)
}

struct Builder<'a> {
    report: &'a PrintReportData,
    options: &'a PrintReportOptions,
    format: &'a PrintReportFormat,
    german: PrintReportFormat,
}

impl<'a> Builder<'a> {
    fn html(&self, paper: &PrintReportPaper) -> String {
        let (report, options) = (self.report, self.options);
        let printed = printed_rows(&report.rows, options);
        let groups: Vec<(Option<i64>, Vec<Row>)> = if options.group_by_account {
            let mut order: Vec<i64> = Vec::new();
            let mut by_account: HashMap<i64, Vec<Row>> = HashMap::new();
            for r in &printed {
                by_account
                    .entry(r.account_id)
                    .or_insert_with(|| {
                        order.push(r.account_id);
                        Vec::new()
                    })
                    .push(r);
            }
            // Stable, readable order: by account name.
            order.sort_by(|a, b| {
                by_account[a][0]
                    .account_name
                    .cmp(&by_account[b][0].account_name)
            });
            order
                .into_iter()
                .map(|id| (Some(id), by_account.remove(&id).unwrap_or_default()))
                .collect()
        } else {
            vec![(None, printed.clone())]
        };
        let account_ids: HashSet<i64> = printed.iter().map(|r| r.account_id).collect();
        let show_account_column = !options.group_by_account && account_ids.len() > 1;
        let currency = totals_currency(&printed);

        let language = if self.format.language.is_empty() {
            "de"
        } else {
            &self.format.language
        };
        let body_class = if options.statement_style {
            "statement"
        } else {
            ""
        };
        let mut h = format!(
            "<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\">\n<title>{}</title><style>{}</style></head><body class=\"{body_class}\">\n<div id=\"flow\">",
            esc(language),
            esc(&report.title),
            print_report_assets().css,
        );
        let logo = report.logo_url.as_deref().map(esc);
        if let (PrintReportLogo::Watermark, Some(logo)) = (options.logo, &logo) {
            h += &format!("<img class=\"watermark\" src=\"{logo}\" alt=\"\">");
        }
        h += "<header>";
        if let (PrintReportLogo::Header, Some(logo)) = (options.logo, &logo) {
            h += &format!("<img class=\"logo\" src=\"{logo}\" alt=\"GiroCrab\">");
        }
        if options.statement_style {
            h += &self.statement_header(&printed);
        } else {
            h += &format!(
                "<h1>{}</h1>\n<p class=\"meta\">{}</p>\n<p class=\"meta\">{}</p>",
                esc(&report.title),
                esc(&self.meta_line(printed.len())),
                esc(&self.created_line(false)),
            );
            h += &self.account_summary();
        }
        h += "</header>";

        if printed.is_empty() {
            h += &format!(
                "<p class=\"empty\">{}</p>",
                esc(tr("Keine Buchungen ausgewählt."))
            );
        }
        for (account_id, rows) in groups.iter().filter(|(_, rows)| !rows.is_empty()) {
            let account = account_id.and_then(|id| report.accounts.iter().find(|a| a.id == id));
            h += "<section>";
            if options.group_by_account {
                let name = account.map_or(rows[0].account_name.as_str(), |a| a.name.as_str());
                // A single-account statement already titles the account in its h1.
                if !(options.statement_style && groups.len() == 1) {
                    h += &format!("<h2>{}", esc(name));
                    if let Some(iban) = account.map(|a| &a.iban).filter(|i| !i.is_empty()) {
                        let shown = if options.statement_style {
                            iban_groups(iban)
                        } else {
                            iban.clone()
                        };
                        h += &format!(" <span class=\"iban\">{}</span>", esc(&shown));
                    }
                    h += "</h2>";
                    if options.statement_style {
                        h += &self.period_balances(rows);
                    }
                }
            }
            // the accounts of this table only (#3098), not those the direction filter left out
            let balances = options
                .show_daily_balance
                .then(|| self.day_balances(rows))
                .filter(|b| b.0.iter().any(|(_, _, eod)| eod.is_some()));
            h += &self.table(rows, show_account_column, balances.as_ref());
            if options.show_totals
                && !options.statement_style
                && options.group_by_account
                && groups.len() > 1
            {
                let group_currency = totals_currency(rows);
                h += &self.totals_block(
                    &totals(rows, group_currency),
                    group_currency,
                    tr("Summe Konto"),
                    rows,
                );
            }
            h += "</section>";
        }
        if options.show_totals && !options.statement_style && !printed.is_empty() {
            h += &self.totals_block(&totals(&printed, currency), currency, tr("Summe"), &printed);
        }
        h += "</div>";
        h += &format!("<script>{}</script>", self.paginator(paper));
        h += "</body></html>";
        h
    }

    /// "Letzter Monat · Nur Ausgaben · 25 Buchungen": a filtered printout says what it leaves out.
    fn meta_line(&self, count: usize) -> String {
        let mut parts = self.period_and_filters();
        let count = trn(count as i64, "{0} Buchung", "{0} Buchungen");
        parts.push(&count);
        parts.join(" · ")
    }

    /// Only the direction can be in both the options and the notes, where it stands before any name. Every
    /// other note stays, also when it repeats another one: the category "Auto" in "Auto & Verkehr", a
    /// recipient named like the account, a category named like the direction.
    fn period_and_filters(&self) -> Vec<&str> {
        let direction = self.options.direction;
        let named = (direction != PrintReportDirection::All).then(|| direction.title());
        let mut notes: Vec<&str> = self
            .report
            .filter_notes
            .iter()
            .map(String::as_str)
            .collect();
        if let Some(at) = notes.iter().position(|note| Some(*note) == named) {
            notes.remove(at);
        }
        std::iter::once(self.report.period_label.as_str())
            .chain(named)
            .chain(notes)
            .collect()
    }

    /// "Erstellt am 11.11.2026 um 21:45 Uhr"; the statement omits the time.
    fn created_line(&self, statement_style: bool) -> String {
        let date = &self.report.generated_date;
        if statement_style {
            trf("Erstellt am {0}", &[&day(date, &self.german)])
        } else {
            trf(
                "Erstellt am {0} um {1} Uhr",
                &[&day(date, self.format), &self.report.generated_time],
            )
        }
    }

    fn day(&self, iso: &str) -> String {
        if self.options.statement_style {
            day(iso, &self.german)
        } else {
            day(iso, self.format)
        }
    }

    fn money(&self, cents: i64, currency: &str) -> String {
        if self.options.statement_style {
            money(cents, currency, &self.german)
        } else {
            money(cents, currency, self.format)
        }
    }

    /// Accounts of the printed rows, by name.
    fn accounts_of<'r>(&self, rows: impl Iterator<Item = Row<'r>>) -> Vec<&PrintReportAccount> {
        let ids: HashSet<i64> = rows.map(|r| r.account_id).collect();
        let mut accounts: Vec<&PrintReportAccount> = self
            .report
            .accounts
            .iter()
            .filter(|a| ids.contains(&a.id))
            .collect();
        accounts.sort_by(|a, b| a.name.cmp(&b.name));
        accounts
    }

    /// Title, owner, IBAN, period and opening/closing balance of the statement.
    fn statement_header(&self, printed: &[Row]) -> String {
        let (report, options) = (self.report, self.options);
        let accounts = self.accounts_of(printed.iter().copied());
        let single = (accounts.len() == 1).then(|| accounts[0]);
        let mut h = format!("<h1>{}</h1>", esc(&report.title));
        if let Some(a) = single {
            if !a.owner.is_empty() {
                h += &format!("<p class=\"owner\">{}</p>", esc(&a.owner));
            }
            if !a.iban.is_empty() {
                h += &format!("<p class=\"iban-line\">{}</p>", esc(&iban_groups(&a.iban)));
            }
        }
        let mut meta = self.period_and_filters();
        let count = trf("{0} Umsätze", &[&printed.len()]);
        meta.push(&count);
        h += &format!("<p class=\"meta\">{}</p>", esc(&meta.join(" · ")));
        if single.is_some() || (accounts.len() > 1 && !options.group_by_account) {
            h += &self.period_balances(printed);
        }
        h
    }

    /// Currency of an account's balance: the account's own, else its row's.
    fn account_currency(&self, r: Row) -> String {
        self.report
            .accounts
            .iter()
            .find(|a| a.id == r.account_id)
            .map(|a| a.currency.clone())
            .filter(|c| !c.is_empty())
            .unwrap_or_else(|| code(r).to_string())
    }

    /// The balances of the accounts of `rows`, summed per currency.
    fn day_balances(&self, rows: &[Row]) -> DayBalances {
        let mut by_currency: BTreeMap<(bool, String), Vec<i64>> = BTreeMap::new();
        for r in rows {
            let currency = self.account_currency(r);
            let ids = by_currency
                .entry((currency != "EUR", currency))
                .or_default();
            if !ids.contains(&r.account_id) {
                ids.push(r.account_id);
            }
        }
        let sum = |ids: &[i64]| -> Option<EndOfDay> {
            let eods: Vec<&EndOfDay> = ids
                .iter()
                .map(|id| self.report.daily_balances.get(id))
                .collect::<Option<_>>()?;
            if let [eod] = eods.as_slice() {
                return Some((*eod).clone());
            }
            // Several accounts: one adds nothing on a day it has no balance for, nor before
            // its dated start balance (#212), as in `balance_history`. A start balance up to
            // the first booking day stays: the day before that is the opening balance.
            let first = rows
                .iter()
                .filter(|r| ids.contains(&r.account_id) && !r.date.is_empty())
                .map(|r| r.date.as_str())
                .min()
                .unwrap_or_default();
            let mut out = EndOfDay::new();
            for (id, eod) in ids.iter().zip(eods) {
                let from = self
                    .report
                    .accounts
                    .iter()
                    .find(|a| a.id == *id)
                    .map_or("", |a| a.known_from.as_str());
                let counts = |day: &str| day >= from || from <= first;
                for (day, cents) in eod.iter().filter(|(day, _)| counts(day)) {
                    *out.entry(day.clone()).or_default() += cents;
                }
            }
            Some(out)
        };
        DayBalances(
            by_currency
                .into_iter()
                .map(|((_, currency), ids)| {
                    let eod = sum(&ids);
                    (currency, ids, eod)
                })
                .collect(),
        )
    }

    /// Opening | closing balance of `rows`, one block per account currency.
    fn period_balances(&self, rows: &[Row]) -> String {
        if self.options.hide_period_balances {
            return String::new();
        }
        let balances = self.day_balances(rows);
        balances
            .0
            .iter()
            .map(|(currency, ids, eod)| {
                let own: Vec<Row> = rows
                    .iter()
                    .copied()
                    .filter(|r| ids.contains(&r.account_id))
                    .collect();
                self.period_balance_block(&own, eod.as_ref(), currency)
            })
            .collect()
    }

    /// Opening | closing balance side by side.
    fn period_balance_block(&self, rows: &[Row], eod: Option<&EndOfDay>, currency: &str) -> String {
        let empty = EndOfDay::new();
        let eod = eod.unwrap_or(&empty);
        let (Some(open), Some(close)) = (opening_balance(rows, eod), closing_balance(rows, eod))
        else {
            return String::new();
        };
        let g = &self.german;
        let bal = |label: &str, (date, cents): (&str, i64)| {
            format!(
                "  <div class=\"bal\">\n    <div class=\"bal-label\">{}</div>\n    <div class=\"bal-date\">{}</div>\n    <div class=\"bal-amount\">{}</div>\n  </div>",
                esc(label),
                esc(&day(date, g)),
                esc(&money(cents, currency, g)),
            )
        };
        format!(
            "<div class=\"period-balances\">\n{}\n{}\n</div>",
            bal(tr("Anfangssaldo"), (open.0, open.1)),
            bal(tr("Endsaldo"), (close.0, close.1)),
        )
    }

    /// The `<script>`: paper size and footer texts, then the paginator.
    fn paginator(&self, paper: &PrintReportPaper) -> String {
        let (report, statement) = (self.report, self.options.statement_style);
        let title_period = format!("{} · {}", report.title, report.period_label);
        let (footer_left, footer_mid) = if statement {
            (self.created_line(true), title_period)
        } else {
            (title_period, String::new())
        };
        let page_of = trf("Seite {0} von {1}", &[&"{p}", &"{n}"]);
        let body_class = if statement {
            "paged statement"
        } else {
            "paged"
        };
        format!(
            "(function(){{\nvar W={:?}, H={:?}, FOOTER={}, FOOTERMID={}, BODYCLASS={}, PAGEOF={};\n{}",
            paper.width_mm,
            paper.height_mm,
            js_string(&footer_left),
            js_string(&footer_mid),
            js_string(body_class),
            js_string(&page_of),
            print_report_assets().paginator,
        )
    }

    /// Current balance of every account in the selection.
    fn account_summary(&self) -> String {
        if !self.options.show_current_balance {
            return String::new();
        }
        let accounts = self.accounts_of(self.report.rows.iter());
        if accounts.is_empty() {
            return String::new();
        }
        let mut h = String::from("<ul class=\"balances\">");
        for a in accounts {
            h += &format!("<li><span class=\"name\">{}</span>", esc(&a.name));
            h += &format!(
                " <span class=\"value\">{}</span>",
                esc(&money(a.balance_cents, &a.currency, self.format))
            );
            h += &format!(
                " <span class=\"asof\">{}</span></li>",
                esc(&trf(
                    "Kontostand am {0}",
                    &[&day(&a.balance_date, self.format)]
                ))
            );
        }
        h += "</ul>";
        h
    }

    fn table(&self, rows: &[Row], show_account: bool, balances: Option<&DayBalances>) -> String {
        let options = self.options;
        // The combined balance of all accounts stands next to the account column.
        let combined_balance = show_account;
        let mut h = String::from("<table class=\"bookings\"><thead><tr>");
        h += &format!("<th class=\"date\">{}</th>", esc(tr("Datum")));
        if show_account {
            h += &format!("<th>{}</th>", esc(tr("Konto")));
        }
        h += &format!("<th>{}</th>", esc(tr("Empfänger / Verwendungszweck")));
        if options.show_category {
            h += &format!("<th>{}</th>", esc(tr("Kategorie")));
        }
        h += &format!("<th class=\"amount\">{}</th>", esc(tr("Betrag")));
        if balances.is_some() {
            let label = if combined_balance {
                tr("Tagessaldo (alle Konten)")
            } else {
                tr("Tagessaldo")
            };
            h += &format!("<th class=\"amount\">{}</th>", esc(label));
        }
        h += "</tr></thead><tbody>";
        for (i, r) in rows.iter().enumerate() {
            let show_parts = r.shown_cents.is_none()
                && !r.parts.is_empty()
                && (options.show_category || options.show_note);
            h += if show_parts {
                "<tr class=\"split-booking\">"
            } else {
                "<tr>"
            };
            h += &format!("<td class=\"date\">{}</td>", esc(&self.day(&r.date)));
            if show_account {
                h += &format!("<td>{}</td>", esc(&r.account_name));
            }
            let purpose = display_purpose(r, options.first_line_only);
            h += &format!("<td><div class=\"party\">{}</div>", esc(&r.counterparty));
            if !purpose.is_empty() {
                h += &format!(
                    "<div class=\"purpose\">{}</div>",
                    esc(&purpose).replace('\n', "<br>")
                );
            }
            if options.show_note && !r.note.is_empty() {
                h += &format!("<div class=\"note\">{}</div>", esc(&r.note));
            }
            h += "</td>";
            if options.show_category {
                h += &format!("<td class=\"category\">{}</td>", esc(&r.category));
            }
            h += &format!(
                "<td class=\"amount\">{}",
                esc(&self.money(r.display_amount_cents(), &r.currency))
            );
            if r.shown_cents.is_some() {
                let whole = self.money(r.amount_cents, &r.currency);
                h += &format!(
                    "<div class=\"split-of\">{}</div>",
                    esc(&trf("von {0}", &[&whole]))
                );
            }
            h += "</td>";
            if let Some(balances) = balances {
                // End-of-day balance on the day's row closest to the end of that day, one
                // per currency of the accounts.
                let entry = balances.index(r.account_id);
                let towards_end: Box<dyn Iterator<Item = &Row>> = if options.newest_first {
                    Box::new(rows[..i].iter().rev())
                } else {
                    Box::new(rows[i + 1..].iter())
                };
                let closer = towards_end
                    .take_while(|o| o.date == r.date)
                    .any(|o| balances.index(o.account_id) == entry);
                let value = match entry.map(|e| &balances.0[e]) {
                    Some((currency, _, Some(eod))) if !closer => eod
                        .get(&r.date)
                        .map(|&cents| self.money(cents, currency))
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                h += &format!("<td class=\"amount balance\">{}</td>", esc(&value));
            }
            h += "</tr>";
            if show_parts {
                for (pi, p) in r.parts.iter().enumerate() {
                    let class = if pi + 1 == r.parts.len() {
                        "split-part split-part-last"
                    } else {
                        "split-part"
                    };
                    h += &format!("<tr class=\"{class}\"><td class=\"date\"></td>");
                    if show_account {
                        h += "<td></td>";
                    }
                    let part_note = if options.show_note { p.note.trim() } else { "" };
                    h += "<td class=\"split-detail\">";
                    if !part_note.is_empty() {
                        h += &format!(
                            "<div class=\"note\">{}</div>",
                            esc(part_note).replace('\n', "<br>")
                        );
                    }
                    h += "</td>";
                    if options.show_category {
                        let category = if !p.category_path.is_empty() {
                            &p.category_path
                        } else if !p.category_name.is_empty() {
                            &p.category_name
                        } else {
                            tr("Ohne Kategorie")
                        };
                        h += &format!("<td class=\"category\">{}</td>", esc(category));
                    }
                    h += &format!(
                        "<td class=\"amount\">{}</td>",
                        esc(&self.money(p.amount_cents, &r.currency))
                    );
                    if balances.is_some() {
                        h += "<td class=\"amount balance\"></td>";
                    }
                    h += "</tr>";
                }
            }
        }
        h += "</tbody></table>";
        h
    }

    fn totals_block(&self, t: &Totals, currency: &str, label: &str, rows: &[Row]) -> String {
        let f = self.format;
        let mut extra = String::new();
        for (c, net) in extra_currencies(rows, currency) {
            extra += &format!(
                "<tr><td>{}</td><td class=\"amount\">{}</td></tr>\n",
                esc(&trf("Zusätzlich: {0}", &[&c])),
                esc(&money(net, &c, f)),
            );
        }
        format!(
            "<table class=\"totals\"><tbody>\n<tr><td>{}</td><td class=\"amount\">{}</td></tr>\n<tr><td>{}</td><td class=\"amount\">{}</td></tr>\n{extra}<tr class=\"net\"><td>{}</td><td class=\"amount\">{}</td></tr>\n</tbody></table>",
            esc(tr("Einnahmen")),
            esc(&money(t.income_cents, currency, f)),
            esc(tr("Ausgaben")),
            esc(&money(t.expense_cents, currency, f)),
            esc(label),
            esc(&money(t.net_cents, currency, f)),
        )
    }
}

/// Balance at the start of the first booking day: the end of the day before, whatever
/// the printout leaves out of the first day (#3098); zero before the history starts.
pub(crate) fn opening_balance<'r>(rows: &[Row<'r>], eod: &EndOfDay) -> Option<(&'r str, i64)> {
    let first = rows
        .iter()
        .map(|r| r.date.as_str())
        .filter(|d| !d.is_empty())
        .min()?;
    let before = parse_day(first)
        .and_then(|d| d.yesterday().ok())
        .map(|d| d.strftime("%Y-%m-%d").to_string());
    Some((
        first,
        before.and_then(|b| eod.get(&b)).copied().unwrap_or(0),
    ))
}

/// End of the last booking day, else opening balance plus all bookings.
pub(crate) fn closing_balance<'r>(rows: &[Row<'r>], eod: &EndOfDay) -> Option<(&'r str, i64)> {
    let last = rows
        .iter()
        .map(|r| r.date.as_str())
        .filter(|d| !d.is_empty())
        .max()?;
    if let Some(end) = eod.get(last) {
        return Some((last, *end));
    }
    let open = opening_balance(rows, eod)?;
    Some((
        last,
        open.1 + rows.iter().map(|r| r.amount_cents).sum::<i64>(),
    ))
}
