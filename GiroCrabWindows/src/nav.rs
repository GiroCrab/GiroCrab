//! Sidebar navigation of the Windows app without Slint: what a click on a sidebar row means
//! (`Target`), how accounts are grouped (`GroupMode`) and the flat row list the sidebar shows.
//! Pure functions over core records, unit-tested on every platform; `main.rs` only draws it.

use std::collections::HashSet;
use std::sync::Mutex;

use girocrab_core::{Account, AccountKind, BookingFilter, Category, UserGroup};

/// Ids of the vault's offline accounts (#679), set by `show` from
/// `Vault::list_offline_account_ids`. Kept here so every place that builds a `SidebarInput`
/// gets the marker without carrying the set itself.
static OFFLINE_ACCOUNTS: Mutex<Vec<i64>> = Mutex::new(Vec::new());

/// Replaces the known offline account ids.
pub fn set_offline_accounts(ids: impl IntoIterator<Item = i64>) {
    if let Ok(mut known) = OFFLINE_ACCOUNTS.lock() {
        *known = ids.into_iter().collect();
    }
}

fn offline_accounts() -> HashSet<i64> {
    OFFLINE_ACCOUNTS
        .lock()
        .map(|known| known.iter().copied().collect())
        .unwrap_or_default()
}

/// Detail line of an offline account row (instead of the empty bank name).
pub const OFFLINE_DETAIL: &str = "Offline-Konto";

/// How the "Konten" section groups its accounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupMode {
    #[default]
    Groups,
    Banks,
    Kind,
}

impl GroupMode {
    /// Index of the `Gruppen | Banken | Kontoart` switcher.
    pub fn from_index(i: i32) -> Self {
        match i {
            1 => Self::Banks,
            2 => Self::Kind,
            _ => Self::Groups,
        }
    }
}

/// What the main pane shows for the selected sidebar row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    #[default]
    AllAccounts,
    Account(i64),
    NewBookings,
    Wealth,
    /// Securities overview over all depots.
    Depot,
    Planned,
    /// Contracts & subscriptions (recurring payments).
    Subscriptions,
    Mandates,
    Documents,
    Uncategorized,
    Category(i64),
}

impl Target {
    /// Stable string a sidebar row carries to Slint and back.
    pub fn key(self) -> String {
        match self {
            Self::AllAccounts => "all".into(),
            Self::Account(id) => format!("acct:{id}"),
            Self::NewBookings => "new".into(),
            Self::Wealth => "wealth".into(),
            Self::Depot => "depot".into(),
            Self::Subscriptions => "abos".into(),
            Self::Planned => "planned".into(),
            Self::Mandates => "mandates".into(),
            Self::Documents => "docs".into(),
            Self::Uncategorized => "uncat".into(),
            Self::Category(id) => format!("cat:{id}"),
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        Some(match key {
            "all" => Self::AllAccounts,
            "new" => Self::NewBookings,
            "wealth" => Self::Wealth,
            "depot" => Self::Depot,
            "abos" => Self::Subscriptions,
            "planned" => Self::Planned,
            "mandates" => Self::Mandates,
            "docs" => Self::Documents,
            "uncat" => Self::Uncategorized,
            _ => {
                if let Some(id) = key.strip_prefix("acct:") {
                    Self::Account(id.parse().ok()?)
                } else {
                    Self::Category(key.strip_prefix("cat:")?.parse().ok()?)
                }
            }
        })
    }
}

/// Core filter of a booking-listing target (limit and offset are the caller's).
pub fn booking_filter(target: Target) -> BookingFilter {
    let mut f = BookingFilter::default();
    match target {
        Target::Account(id) => f.account_ids = vec![id],
        Target::NewBookings => f.checked = Some(false),
        Target::Uncategorized => f.uncategorized_only = true,
        Target::Category(id) => {
            f.category_id = Some(id);
            f.include_subcategories = true;
        }
        _ => {}
    }
    f
}

/// What a right-clicked sidebar row exports (#2400): the row's label, the account ids
/// behind it and the archived ones among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportScope {
    pub label: String,
    pub ids: Vec<i64>,
    /// Archived account ids within `ids` (empty = none): the export's "Archivierte
    /// Konten einbeziehen" switch drops them when it is off.
    pub archived: Vec<i64>,
}

/// A right-clicked sidebar row's export scope (#2400): a single account, a group header
/// of the active mode (user group, bank, account type, "Ohne Gruppe") or "Alle Konten".
/// `None` = the row exports nothing (Neue Umsätze, Vermögen, Kategorien, sections) or no
/// longer exists. Rows resolve as in an unfiltered sidebar: folding and the search box do
/// not narrow the scope.
pub fn export_scope(
    key: &str,
    accounts: &[Account],
    groups: &[UserGroup],
    mode: GroupMode,
) -> Option<ExportScope> {
    let scope_of = |label: String, members: &[&Account]| ExportScope {
        label,
        ids: members.iter().map(|a| a.id).collect(),
        archived: members
            .iter()
            .filter(|a| a.archived_unix.is_some())
            .map(|a| a.id)
            .collect(),
    };
    match Target::parse(key) {
        Some(Target::AllAccounts) => Some(scope_of(
            "Alle Konten".into(),
            &accounts.iter().collect::<Vec<_>>(),
        )),
        Some(Target::Account(id)) => accounts
            .iter()
            .find(|a| a.id == id)
            .map(|a| scope_of(a.name.clone(), &[a])),
        _ => {
            // group header of the active mode: `toggle:g:<uuid>` or `toggle:g:<label>`
            let id = key.strip_prefix("toggle:g:")?;
            let visible: Vec<&Account> = accounts.iter().collect();
            let rows = grouped(&visible, groups, mode);
            for (gi, (label, group, members)) in rows.iter().enumerate() {
                let gid = match group {
                    Some(g) => g.uuid.as_str(),
                    None => label.trim(),
                };
                if gid != id {
                    continue;
                }
                // like the row's sum: the group's accounts plus those of its sub-groups
                let depth = 1 + (label.len() - label.trim_start().len()) as i32 / 2;
                let mut all: Vec<&Account> = members.clone();
                for (sub_label, _, sub_members) in rows[gi + 1..].iter() {
                    let sub_depth = 1 + (sub_label.len() - sub_label.trim_start().len()) as i32 / 2;
                    if sub_depth <= depth {
                        break;
                    }
                    all.extend(sub_members.iter().copied());
                }
                return Some(scope_of(label.trim().to_string(), &all));
            }
            None
        }
    }
}

/// Row kinds as Slint sees them (`SideRow.kind`).
pub mod kind {
    pub const ITEM: i32 = 0;
    pub const SECTION: i32 = 1;
    pub const GROUP: i32 = 2;
    pub const ACCOUNT: i32 = 3;
    pub const CATEGORY: i32 = 4;
    /// Mode switcher and search of the "Konten" section (drawn by Slint, not by the row data).
    pub const CONTROLS: i32 = 5;
}

/// One line of the sidebar. `key` is a `Target` key for selectable rows and `toggle:<id>` for
/// rows that only fold or unfold (sections, groups, categories with sub-categories).
#[derive(Debug, Clone, PartialEq)]
pub struct SideRow {
    pub kind: i32,
    pub key: String,
    pub label: String,
    pub detail: String,
    pub badge: String,
    pub amount: String,
    pub negative: bool,
    /// Repayment progress of a loan 0.0..=1.0; negative = none.
    pub progress: f32,
    pub color_hex: String,
    /// Vector icon name drawn by the sidebar (empty = none).
    pub icon: String,
    pub depth: i32,
    /// `0` = nothing to fold, `1` = open, `2` = folded.
    pub fold: i32,
}

impl SideRow {
    fn new(kind: i32, key: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            kind,
            key: key.into(),
            label: label.into(),
            detail: String::new(),
            badge: String::new(),
            amount: String::new(),
            negative: false,
            progress: -1.0,
            color_hex: String::new(),
            icon: String::new(),
            depth: 0,
            fold: 0,
        }
    }
}

/// Everything the sidebar is built from.
pub struct SidebarInput<'a> {
    pub accounts: &'a [Account],
    pub user_groups: &'a [UserGroup],
    pub categories: &'a [Category],
    /// Recurring bookings found in the history.
    pub planned_count: usize,
    pub mandate_count: u32,
    /// Documents in the vault (badge of the documents row).
    pub document_count: u32,
    pub mode: GroupMode,
    pub query: &'a str,
    /// Keys (`toggle:…` suffixes) of folded sections, groups and categories.
    pub folded: &'a HashSet<String>,
    pub privacy: bool,
}

/// Share of a loan paid back: `initial` is the original amount, `balance` the open debt.
/// `None` without a known original amount.
pub fn loan_progress(initial: Option<i64>, balance_cents: i64) -> Option<f32> {
    let initial = initial.filter(|i| *i > 0)?;
    let open = balance_cents.abs().min(initial);
    Some(((initial - open) as f32 / initial as f32).clamp(0.0, 1.0))
}

/// "37 % getilgt".
pub fn progress_label(progress: f32) -> String {
    format!("{} % getilgt", (progress * 100.0).round() as i32)
}

pub fn kind_label(k: AccountKind) -> &'static str {
    match k {
        AccountKind::Checking => "Girokonten",
        AccountKind::Savings => "Sparkonten",
        AccountKind::TimeDeposit => "Festgeld",
        AccountKind::BuildingSavings => "Bausparen",
        AccountKind::CreditCard => "Kreditkarten",
        AccountKind::PaymentService => "Zahlungsdienste",
        AccountKind::Brokerage => "Depots",
        AccountKind::Cash => "Bargeld",
        AccountKind::Loan => "Darlehen",
        AccountKind::Order => "Bestellkonten",
    }
}

/// Order of the account kinds in "Kontoart" mode.
const KIND_ORDER: [AccountKind; 10] = [
    AccountKind::Checking,
    AccountKind::Savings,
    AccountKind::TimeDeposit,
    AccountKind::BuildingSavings,
    AccountKind::CreditCard,
    AccountKind::PaymentService,
    AccountKind::Brokerage,
    AccountKind::Cash,
    AccountKind::Loan,
    AccountKind::Order,
];

/// Accounts that count as "new" in the badge: archived accounts are skipped by syncs.
pub fn unchecked_total(accounts: &[Account]) -> u32 {
    accounts
        .iter()
        .filter(|a| a.archived_unix.is_none())
        .map(|a| a.new_count)
        .sum()
}

fn account_matches(a: &Account, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty()
        || [&a.name, &a.bank_name, &a.iban, &a.account_number]
            .iter()
            .any(|f| f.to_lowercase().contains(&q))
}

/// One account group: label, the user group behind it (`Groups` mode only), accounts.
type Group<'a, 'g> = (String, Option<&'g UserGroup>, Vec<&'a Account>);

/// Account groups in the order of the chosen mode.
fn grouped<'a, 'g>(
    accounts: &[&'a Account],
    groups: &'g [UserGroup],
    mode: GroupMode,
) -> Vec<Group<'a, 'g>> {
    let mut out: Vec<Group<'a, 'g>> = Vec::new();
    match mode {
        GroupMode::Groups => {
            let direct: Vec<Vec<&'a Account>> = groups
                .iter()
                .map(|g| {
                    accounts
                        .iter()
                        .copied()
                        .filter(|a| match &a.user_group_uuid {
                            Some(u) => *u == g.uuid && !g.is_ungrouped,
                            None => g.is_ungrouped,
                        })
                        .collect()
                })
                .collect();
            for (i, g) in groups.iter().enumerate() {
                let has_descendant_members = groups[i + 1..]
                    .iter()
                    .enumerate()
                    .take_while(|(_, sub)| sub.depth > g.depth)
                    .any(|(off, _)| !direct[i + 1 + off].is_empty());
                if !direct[i].is_empty() || has_descendant_members {
                    let pad = "  ".repeat(g.depth as usize);
                    out.push((format!("{pad}{}", g.name), Some(g), direct[i].clone()));
                }
            }
            // Accounts of a group the list does not know still show up.
            let known: HashSet<&str> = out
                .iter()
                .flat_map(|(_, _, m)| m.iter().map(|a| a.name.as_str()))
                .collect();
            let rest: Vec<_> = accounts
                .iter()
                .copied()
                .filter(|a| !known.contains(a.name.as_str()))
                .collect();
            if !rest.is_empty() {
                out.push(("Ohne Gruppe".into(), None, rest));
            }
        }
        GroupMode::Banks => {
            fn bank_key(a: &Account) -> &str {
                let name = a.bank_name.trim();
                if name.is_empty() { "Sonstige" } else { name }
            }
            let mut banks: Vec<String> = accounts.iter().map(|a| bank_key(a).to_string()).collect();
            banks.sort_by_key(|b| b.to_lowercase());
            banks.dedup();
            for b in banks {
                let members = accounts
                    .iter()
                    .copied()
                    .filter(|a| bank_key(a) == b)
                    .collect();
                out.push((b, None, members));
            }
        }
        GroupMode::Kind => {
            for k in KIND_ORDER {
                let members: Vec<_> = accounts.iter().copied().filter(|a| a.kind == k).collect();
                if !members.is_empty() {
                    out.push((kind_label(k).to_string(), None, members));
                }
            }
        }
    }
    out
}

/// Icon of an account badge by account type.
fn account_icon(kind: AccountKind) -> &'static str {
    match kind {
        AccountKind::Checking => "bank",
        AccountKind::Savings
        | AccountKind::TimeDeposit
        | AccountKind::BuildingSavings
        | AccountKind::Cash => "banknote",
        AccountKind::CreditCard | AccountKind::PaymentService => "card",
        AccountKind::Brokerage => "chart",
        AccountKind::Loan => "house",
        AccountKind::Order => "package",
    }
}

/// Icon of a group header: by well-known group names, else by account-type group.
fn group_icon(label: &str) -> &'static str {
    let l = label.to_lowercase();
    if l.contains("alltag") {
        "person"
    } else if l.contains("sparen") || l.contains("vorsorge") {
        "clock"
    } else if l.contains("haus") || l.contains("darlehen") {
        "house"
    } else if l.contains("girokonten") {
        "bank"
    } else if l.contains("sparkonten") || l.contains("bargeld") {
        "banknote"
    } else if l.contains("kreditkarten") || l.contains("zahlungsdienste") {
        "card"
    } else if l.contains("depot") {
        "chart"
    } else {
        ""
    }
}

/// Builds the whole sidebar. `money` formats cents with a currency, as everywhere in the app.
pub fn build(input: &SidebarInput, money: &dyn Fn(i64, &str) -> String) -> Vec<SideRow> {
    build_with(input, &offline_accounts(), money)
}

/// Whether the group and its subgroups hold nothing but order accounts (and at least one).
fn only_orders(input: &SidebarInput, group: &UserGroup) -> bool {
    let mut uuids = vec![group.uuid.as_str()];
    // parents come before their subgroups
    for g in input.user_groups {
        if g.parent_uuid.as_deref().is_some_and(|p| uuids.contains(&p)) {
            uuids.push(&g.uuid);
        }
    }
    let mut members = input
        .accounts
        .iter()
        .filter(|a| uuids.contains(&a.user_group_uuid.as_deref().unwrap_or_default()))
        .peekable();
    members.peek().is_some() && members.all(|a| a.kind == AccountKind::Order)
}

/// `build` with an explicit set of offline account ids: those rows are marked "Offline-Konto"
/// and, in private mode, show the mask instead of their name (the key stays `acct:<id>`).
fn build_with(
    input: &SidebarInput,
    offline: &HashSet<i64>,
    money: &dyn Fn(i64, &str) -> String,
) -> Vec<SideRow> {
    let hide = |text: String| {
        if input.privacy {
            crate::daily::MASK.to_string()
        } else {
            text
        }
    };
    let folded = |id: &str| input.folded.contains(id);
    let mut rows = Vec::new();

    let new_count = unchecked_total(input.accounts);
    let mut new_row = SideRow::new(kind::ITEM, Target::NewBookings.key(), "Neue Umsätze");
    new_row.icon = "inbox".into();
    if new_count > 0 {
        new_row.badge = new_count.to_string();
    }
    rows.push(new_row);

    let mut wealth = SideRow::new(kind::ITEM, Target::Wealth.key(), "Vermögen");
    let total: i64 = input
        .accounts
        .iter()
        .filter(|a| a.in_total && a.currency == "EUR" && a.archived_unix.is_none())
        .map(|a| a.balance_cents)
        .sum();
    let total_unknown = input.accounts.iter().any(|a| {
        a.in_total && a.currency == "EUR" && a.archived_unix.is_none() && a.balance_unknown
    });
    let total_text = if total_unknown {
        format!("{} (unvollständig)", money(total, "EUR"))
    } else {
        money(total, "EUR")
    };
    wealth.amount = hide(total_text.clone());
    wealth.icon = "pie".into();
    rows.push(wealth);

    let mut depot = SideRow::new(kind::ITEM, Target::Depot.key(), "Depot / Wertpapiere");
    depot.icon = "chart".into();
    let brokerage = input
        .accounts
        .iter()
        .filter(|a| a.kind == AccountKind::Brokerage && a.archived_unix.is_none())
        .count();
    if brokerage > 0 {
        depot.badge = brokerage.to_string();
    }
    rows.push(depot);

    // ---- Konten
    let section = |id: &str, label: &str| {
        let mut r = SideRow::new(kind::SECTION, format!("toggle:{id}"), label);
        r.fold = if folded(id) { 2 } else { 1 };
        r
    };
    rows.push(section("accounts", "Konten"));
    if !folded("accounts") {
        let mut controls = SideRow::new(kind::CONTROLS, "controls", "");
        controls.depth = 1;
        rows.push(controls);
        let mut all = SideRow::new(kind::ITEM, Target::AllAccounts.key(), "Alle Konten");
        all.depth = 1;
        all.amount = hide(total_text.clone());
        all.icon = "grid".into();
        rows.push(all);
        let visible: Vec<&Account> = input
            .accounts
            .iter()
            .filter(|a| account_matches(a, input.query))
            .collect();
        let grouped_rows = grouped(&visible, input.user_groups, input.mode);
        let searching = !input.query.trim().is_empty();
        let mut skip_group_below: Option<i32> = None;
        for (gi, (label, group, members)) in grouped_rows.iter().enumerate() {
            let gid = match group {
                Some(g) => format!("g:{}", g.uuid),
                None => format!("g:{}", label.trim()),
            };
            let depth = 1 + (label.len() - label.trim_start().len()) as i32 / 2;
            if let Some(d) = skip_group_below {
                if depth > d {
                    continue;
                }
                skip_group_below = None;
            }
            let mut head = SideRow::new(kind::GROUP, format!("toggle:{gid}"), label.trim());
            head.depth = depth;
            // A search shows every match, folded or not.
            head.fold = if !searching && folded(&gid) { 2 } else { 1 };
            let is_folded = head.fold == 2;
            if is_folded {
                skip_group_below = Some(depth);
            }
            // group figures are overall money sums (#337): only effectively
            // included accounts count; every account row stays visible.
            // One sum per currency, other currencies alphabetically, EUR last,
            // like the core's group balances (#1844)
            // an excluded user group keeps its own sum: its accounts count by
            // their own switch, like the core's `sum_own` (#1100, #1844)
            let own_rule = group.is_some_and(|g| !g.in_total);
            // user groups without a search take the core's balances, which
            // include the counted subgroups; a search sums matching accounts
            // across this group and its visible subgroups; bank and account-type
            // headers always sum their members.
            let core = group.filter(|_| !searching);
            // no currency counts as EUR, codes upper case, like the core (#2154)
            let mut subtree_members: Vec<&Account> = members.to_vec();
            let mut skip_below: Option<i32> = None;
            for (sub_label, sub_group, sub_members) in &grouped_rows[gi + 1..] {
                let sub_depth = 1 + (sub_label.len() - sub_label.trim_start().len()) as i32 / 2;
                if sub_depth <= depth {
                    break;
                }
                if let Some(skip_depth) = skip_below {
                    if sub_depth > skip_depth {
                        continue;
                    }
                    skip_below = None;
                }
                // An independently excluded child subtree must not mark the core's
                // displayed amount incomplete merely because one of its accounts is unknown.
                if sub_group.is_some_and(|g| !g.include_in_total) {
                    skip_below = Some(sub_depth);
                    continue;
                }
                subtree_members.extend(sub_members.iter().copied());
            }
            // A subtree of only order accounts shows evidence balances in the core,
            // even while those accounts are outside the general money totals. Decided by all
            // its accounts: a search may show just the orders of a mixed group.
            let evidence_orders = group.is_some_and(|g| only_orders(input, g));
            let counts = |a: &Account| {
                if evidence_orders && a.kind == AccountKind::Order {
                    return a.archived_unix.is_none();
                }
                if own_rule {
                    a.include_in_total && a.archived_unix.is_none()
                } else {
                    a.in_total
                }
            };
            let counted: Vec<&Account> =
                subtree_members.into_iter().filter(|a| counts(a)).collect();
            // A never-reported member makes this sum incomplete, like main.rs (#3873).
            let subtree_unknown = counted.iter().any(|a| a.balance_unknown);
            let mut totals: Vec<(String, i64)> = if let Some(g) = core {
                g.balances
                    .iter()
                    .map(|b| (b.currency.clone(), b.cents))
                    .collect()
            } else {
                let mut sums: std::collections::BTreeMap<String, i64> =
                    std::collections::BTreeMap::new();
                for a in &counted {
                    let code = if a.currency.is_empty() {
                        "EUR".to_string()
                    } else {
                        a.currency.to_ascii_uppercase()
                    };
                    *sums.entry(code).or_insert(0) += a.balance_cents;
                }
                let eur = sums.remove("EUR");
                sums.into_iter()
                    .chain(eur.map(|cents| ("EUR".to_string(), cents)))
                    .collect()
            };
            if totals.is_empty() {
                // no counted account: show an EUR sum like Linux and macOS (#1844)
                let cents = core.map_or(0, |g| g.balance_cents);
                totals.push(("EUR".to_string(), cents));
            }
            let text = totals
                .iter()
                .map(|(currency, cents)| money(*cents, currency))
                .collect::<Vec<_>>()
                .join(" · ");
            let text = if subtree_unknown {
                format!("{text} (unvollständig)")
            } else {
                text
            };
            // masked in privacy mode, the fallback too
            head.amount = hide(text);
            // red only when every sum is negative, never in privacy mode
            head.negative = totals.iter().all(|(_, cents)| *cents < 0) && !input.privacy;
            head.icon = group_icon(label.trim()).into();
            rows.push(head);
            if is_folded {
                continue;
            }
            for a in members {
                let is_offline = offline.contains(&a.id);
                // Offline accounts carry only what the user typed in: mask the name too.
                let label = if is_offline && input.privacy {
                    crate::daily::MASK
                } else {
                    a.name.as_str()
                };
                let mut r = SideRow::new(kind::ACCOUNT, Target::Account(a.id).key(), label);
                r.depth = 2;
                r.detail = if is_offline {
                    OFFLINE_DETAIL.to_string()
                } else {
                    a.bank_name.clone()
                };
                r.amount = hide(if a.balance_unknown {
                    "—".to_string()
                } else {
                    money(a.balance_cents, &a.currency)
                });
                r.negative = a.balance_cents < 0 && !input.privacy;
                r.color_hex = a.color_hex.clone();
                r.icon = account_icon(a.kind).into();
                if a.new_count > 0 {
                    r.badge = a.new_count.to_string();
                }
                if a.kind == AccountKind::Loan
                    && !a.balance_unknown
                    && let Some(p) = loan_progress(a.initial_balance_cents, a.balance_cents)
                {
                    r.progress = p;
                    r.detail = progress_label(p);
                }
                rows.push(r);
            }
        }
    }

    // ---- Zahlungen
    rows.push(section("payments", "Zahlungen"));
    if !folded("payments") {
        let mut planned = SideRow::new(kind::ITEM, Target::Planned.key(), "Geplant");
        planned.depth = 1;
        planned.badge = input.planned_count.to_string();
        planned.icon = "calendar".into();
        rows.push(planned);
        let mut subs = SideRow::new(kind::ITEM, Target::Subscriptions.key(), "Verträge & Abos");
        subs.depth = 1;
        subs.badge = input.planned_count.to_string();
        subs.icon = "calendar".into();
        rows.push(subs);
        let mut debits = SideRow::new(kind::ITEM, Target::Mandates.key(), "Lastschriften");
        debits.depth = 1;
        debits.badge = input.mandate_count.to_string();
        debits.icon = "arrow-in".into();
        rows.push(debits);
    }

    // ---- Dokumente
    rows.push(section("documents", "Dokumente"));
    if !folded("documents") {
        let mut docs = SideRow::new(kind::ITEM, Target::Documents.key(), "Belege & Postbox");
        docs.depth = 1;
        docs.icon = "document".into();
        if input.document_count > 0 {
            docs.badge = input.document_count.to_string();
        }
        rows.push(docs);
    }

    // ---- Kategorien
    rows.push(section("categories", "Kategorien"));
    if !folded("categories") {
        let mut none = SideRow::new(kind::ITEM, Target::Uncategorized.key(), "Ohne Kategorie");
        none.depth = 1;
        let open: u32 = input
            .accounts
            .iter()
            .filter(|a| a.archived_unix.is_none())
            .map(|a| a.uncategorized_count)
            .sum();
        if open > 0 {
            none.badge = open.to_string();
        }
        none.icon = "folder".into();
        rows.push(none);
        let mut skip_below: Option<u32> = None;
        for (i, c) in input.categories.iter().enumerate() {
            if let Some(d) = skip_below {
                if c.depth > d {
                    continue;
                }
                skip_below = None;
            }
            let has_children = input
                .categories
                .get(i + 1)
                .is_some_and(|n| n.depth > c.depth);
            let cid = format!("c:{}", c.id);
            let mut r = SideRow::new(kind::CATEGORY, Target::Category(c.id).key(), &c.name);
            r.depth = 1 + c.depth as i32;
            r.color_hex = c.color_hex.clone();
            r.amount = hide(money(c.total_cents, "EUR"));
            r.negative = c.total_cents < 0 && !input.privacy;
            if c.transaction_count > 0 {
                r.badge = c.transaction_count.to_string();
            }
            if has_children {
                r.fold = if folded(&cid) { 2 } else { 1 };
                if r.fold == 2 {
                    skip_below = Some(c.depth);
                }
            }
            rows.push(r);
        }
    }
    rows
}

/// Id a `toggle:` key folds (`accounts`, `g:Bank`, `c:5`).
pub fn toggle_id(key: &str) -> Option<&str> {
    key.strip_prefix("toggle:")
}

/// Fold id of a category row, so a click on its chevron folds the sub-tree.
pub fn category_fold_id(key: &str) -> Option<String> {
    match Target::parse(key)? {
        Target::Category(id) => Some(format!("c:{id}")),
        _ => None,
    }
}

/// Fold ids toggled by clicking `id`; with `recursive` (Alt-click), includes
/// every collapsible descendant under that section, group or category.
pub fn fold_targets(
    id: &str,
    accounts: &[Account],
    user_groups: &[UserGroup],
    categories: &[Category],
    mode: GroupMode,
    recursive: bool,
) -> Vec<String> {
    if !recursive {
        return vec![id.to_string()];
    }
    let mut out = vec![id.to_string()];
    if id == "accounts" {
        let refs: Vec<&Account> = accounts.iter().collect();
        for (label, group, _) in grouped(&refs, user_groups, mode) {
            match group {
                Some(g) => out.push(format!("g:{}", g.uuid)),
                None => out.push(format!("g:{}", label.trim())),
            }
        }
    } else if id == "categories" {
        for (i, c) in categories.iter().enumerate() {
            if categories.get(i + 1).is_some_and(|n| n.depth > c.depth) {
                out.push(format!("c:{}", c.id));
            }
        }
    } else if let Some(cid_str) = id.strip_prefix("c:")
        && let Ok(cid) = cid_str.parse::<i64>()
        && let Some(start) = categories.iter().position(|c| c.id == cid)
    {
        let base_depth = categories[start].depth;
        for (offset, c) in categories[start + 1..].iter().enumerate() {
            if c.depth <= base_depth {
                break;
            }
            let idx = start + 1 + offset;
            if categories.get(idx + 1).is_some_and(|n| n.depth > c.depth) {
                out.push(format!("c:{}", c.id));
            }
        }
    } else if let Some(guuid) = id.strip_prefix("g:")
        && mode == GroupMode::Groups
        && let Some(start) = user_groups.iter().position(|g| g.uuid == guuid)
    {
        let base_depth = user_groups[start].depth;
        for g in &user_groups[start + 1..] {
            if g.depth <= base_depth {
                break;
            }
            out.push(format!("g:{}", g.uuid));
        }
    }
    out
}

/// Applies a fold toggle driven by `id`'s current state to every id in `targets`.
pub fn apply_fold(folded: &mut HashSet<String>, id: &str, targets: &[String]) {
    let should_fold = !folded.contains(id);
    for t in targets {
        if should_fold {
            folded.insert(t.clone());
        } else {
            folded.remove(t);
        }
    }
}

/// Moves category `id` by `delta` places (`-1` up, `+1` down) among its siblings, i.e. the
/// categories with the same parent. `order` is the tree order as `(id, parent_id)`. Returns the
/// parent and the complete new sibling order for `reorder_categories`; `None` for an unknown id,
/// `delta == 0` or a move past the first/last sibling.
pub fn move_category(
    order: &[(i64, Option<i64>)],
    id: i64,
    delta: i32,
) -> Option<(Option<i64>, Vec<i64>)> {
    let parent = order.iter().find(|(c, _)| *c == id)?.1;
    let mut siblings: Vec<i64> = order
        .iter()
        .filter(|(_, p)| *p == parent)
        .map(|(c, _)| *c)
        .collect();
    let from = siblings.iter().position(|c| *c == id)?;
    let to = from.checked_add_signed(isize::try_from(delta).ok()?)?;
    if to == from || to >= siblings.len() {
        return None;
    }
    let moved = siblings.remove(from);
    siblings.insert(to, moved);
    Some((parent, siblings))
}

/// Sorts `items` by the user-defined order `ordered_ids`. Items whose id is not
/// listed keep their relative order and follow the listed ones (stable sort).
#[allow(dead_code)] // not wired into the UI yet; covered by tests
pub fn apply_custom_category_order<T, F: Fn(&T) -> i64>(
    items: &mut [T],
    ordered_ids: &[i64],
    id_fn: F,
) {
    items.sort_by_key(|item| {
        let id = id_fn(item);
        ordered_ids
            .iter()
            .position(|&o| o == id)
            .unwrap_or(usize::MAX)
    });
}

/// Left indent in pixels for a sidebar row at hierarchy `depth`, so
/// subcategory icons align under the parent category label text start.
#[allow(dead_code)] // not wired into the UI yet; covered by tests
pub fn sidebar_hierarchy_indent_px(depth: u32, compact_mode: bool) -> i32 {
    depth as i32 * if compact_mode { 16 } else { 22 }
}

/// Fixed sidebar width in pixels (#600): the structure no longer resizes with its content.
#[allow(dead_code)] // not wired into the UI yet; covered by tests
pub const SIDEBAR_FIXED_WIDTH_PX: i32 = 256;

/// Whether `section` (the id behind a `toggle:<id>` section key) is one of the sidebar's
/// fixed top-level sections, which keep their order and cannot be moved or removed (#600).
#[allow(dead_code)] // not wired into the UI yet; covered by tests
pub fn is_sidebar_section_pinned(section: &str) -> bool {
    matches!(
        section,
        "accounts" | "payments" | "documents" | "categories"
    )
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub fn account(id: i64, name: &str, bank: &str, kind: AccountKind, balance: i64) -> Account {
        Account {
            id,
            connection_id: None,
            connector: None,
            group_id: 0,
            name: name.into(),
            bank_name: bank.into(),
            owner: String::new(),
            iban: format!("DE00{id}"),
            iban_editable: false,
            account_number: String::new(),
            currency: "EUR".into(),
            kind,
            balance_cents: balance,
            balance_date: String::new(),
            sf_symbol: String::new(),
            custom_symbol: false,
            sort_order: 0,
            transaction_count: 0,
            uncategorized_count: 0,
            new_count: 0,
            initial_balance_cents: None,
            credit_limit_cents: None,
            available_credit_cents: None,
            user_group_uuid: None,
            include_in_total: true,
            in_total: true,
            in_history: true,
            color_hex: String::new(),
            archived_unix: None,
            access_revoked: false,
            opening_balance_cents: None,
            opening_balance_date: String::new(),
            balance_derived: false,
            note: String::new(),
            bank_label: None,
            last_fetch_unix: None,
            balance_unknown: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn money(c: i64, cur: &str) -> String {
        format!("{c} {cur}")
    }

    use super::testing::account;

    #[test]
    fn sidebar_hierarchy_indent_scales_with_depth() {
        assert_eq!(sidebar_hierarchy_indent_px(0, false), 0);
        assert_eq!(sidebar_hierarchy_indent_px(0, true), 0);
        assert_eq!(sidebar_hierarchy_indent_px(1, false), 22);
        assert_eq!(sidebar_hierarchy_indent_px(1, true), 16);
        assert_eq!(sidebar_hierarchy_indent_px(3, false), 66);
        assert_eq!(sidebar_hierarchy_indent_px(3, true), 48);
    }

    #[test]
    fn custom_category_order_sorts_listed_first_and_keeps_unlisted_stable() {
        let mut items = vec![(1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, "e")];
        apply_custom_category_order(&mut items, &[4, 2, 99], |i| i.0);
        let ids: Vec<i64> = items.iter().map(|i| i.0).collect();
        assert_eq!(ids, vec![4, 2, 1, 3, 5]);
    }

    fn category(id: i64, parent: Option<i64>, name: &str, depth: u32, total: i64) -> Category {
        Category {
            id,
            parent_id: parent,
            name: name.into(),
            edit_name: name.into(),
            sf_symbol: String::new(),
            color_hex: String::new(),
            sort_order: 0,
            depth,
            path: name.into(),
            own_total_cents: total,
            total_cents: total,
            transaction_count: 1,
            budget_cents: None,
            role: None,
            effective_role: girocrab_core::CategoryRole::Consumption,
            inherited_role: girocrab_core::CategoryRole::Consumption,
        }
    }

    fn input<'a>(
        accounts: &'a [Account],
        categories: &'a [Category],
        folded: &'a HashSet<String>,
        mode: GroupMode,
        query: &'a str,
    ) -> SidebarInput<'a> {
        SidebarInput {
            accounts,
            user_groups: &[],
            categories,
            planned_count: 4,
            mandate_count: 2,
            document_count: 3,
            mode,
            query,
            folded,
            privacy: false,
        }
    }

    fn keys(rows: &[SideRow]) -> Vec<&str> {
        rows.iter().map(|r| r.key.as_str()).collect()
    }

    #[test]
    fn target_keys_round_trip() {
        for t in [
            Target::AllAccounts,
            Target::Account(7),
            Target::NewBookings,
            Target::Wealth,
            Target::Depot,
            Target::Subscriptions,
            Target::Planned,
            Target::Mandates,
            Target::Documents,
            Target::Uncategorized,
            Target::Category(12),
        ] {
            assert_eq!(Target::parse(&t.key()), Some(t));
        }
        assert_eq!(Target::parse("acct:x"), None);
        assert_eq!(Target::parse("toggle:accounts"), None);
    }

    #[test]
    fn booking_filters_follow_the_target() {
        assert!(booking_filter(Target::AllAccounts).account_ids.is_empty());
        assert_eq!(booking_filter(Target::Account(4)).account_ids, vec![4]);
        assert_eq!(booking_filter(Target::NewBookings).checked, Some(false));
        assert!(booking_filter(Target::Uncategorized).uncategorized_only);
        let c = booking_filter(Target::Category(9));
        assert_eq!(c.category_id, Some(9));
        assert!(c.include_subcategories);
        assert_eq!(booking_filter(Target::Category(9)).checked, None);
    }

    #[test]
    fn group_mode_follows_switcher_index() {
        assert_eq!(GroupMode::from_index(0), GroupMode::Groups);
        assert_eq!(GroupMode::from_index(1), GroupMode::Banks);
        assert_eq!(GroupMode::from_index(2), GroupMode::Kind);
        assert_eq!(GroupMode::from_index(9), GroupMode::Groups);
    }

    #[test]
    fn export_scope_resolves_the_right_clicked_row() {
        let mut giro = account(1, "Giro", "Zeta Bank", AccountKind::Checking, 1);
        giro.user_group_uuid = Some("u1".into());
        let mut alt = account(2, "Altes Giro", "Zeta Bank", AccountKind::Checking, 2);
        alt.archived_unix = Some(1);
        let tagesgeld = account(3, "Tagesgeld", "alpha Bank", AccountKind::Savings, 3);
        let mut spar = account(4, "Sparplan", "alpha Bank", AccountKind::Savings, 4);
        spar.user_group_uuid = Some("u2".into());
        let cash = account(5, "Bargeld", "", AccountKind::Cash, 5);
        let accounts = [giro, alt, tagesgeld, spar, cash];
        let mut ohne = user_group("", "Ohne Gruppe", None, 0, true, &[]);
        ohne.is_ungrouped = true;
        let groups = [
            user_group("u1", "Alltag", None, 0, true, &[]),
            user_group("u2", "Sparen", Some("u1"), 1, true, &[]),
            ohne,
        ];

        // single account: a right-clicked archived one exports itself
        let a = export_scope("acct:2", &accounts, &groups, GroupMode::Groups).unwrap();
        assert_eq!(a.label, "Altes Giro");
        assert_eq!(a.ids, vec![2]);
        assert_eq!(a.archived, vec![2]);

        // user group folder: its accounts plus the sub-group's
        let g = export_scope("toggle:g:u1", &accounts, &groups, GroupMode::Groups).unwrap();
        assert_eq!(g.label, "Alltag");
        assert_eq!(g.ids, vec![1, 4]);
        assert!(g.archived.is_empty());

        // "Ohne Gruppe" (empty uuid of the trailing entry)
        let o = export_scope("toggle:g:", &accounts, &groups, GroupMode::Groups).unwrap();
        assert_eq!(o.label, "Ohne Gruppe");
        assert_eq!(o.ids, vec![2, 3, 5]);

        // bank group
        let b = export_scope("toggle:g:Zeta Bank", &accounts, &groups, GroupMode::Banks).unwrap();
        assert_eq!(b.label, "Zeta Bank");
        assert_eq!(b.ids, vec![1, 2]);
        assert_eq!(b.archived, vec![2]);

        // account-type group
        let k = export_scope("toggle:g:Sparkonten", &accounts, &groups, GroupMode::Kind).unwrap();
        assert_eq!(k.label, "Sparkonten");
        assert_eq!(k.ids, vec![3, 4]);

        // "Alle Konten": every account, the archived one flagged
        let all = export_scope("all", &accounts, &groups, GroupMode::Groups).unwrap();
        assert_eq!(all.label, "Alle Konten");
        assert_eq!(all.ids, vec![1, 2, 3, 4, 5]);
        assert_eq!(all.archived, vec![2]);

        // rows without accounts export nothing
        for key in [
            "new",
            "wealth",
            "cat:3",
            "toggle:accounts",
            "toggle:g:missing",
            "acct:99",
        ] {
            assert!(
                export_scope(key, &accounts, &groups, GroupMode::Groups).is_none(),
                "{key}"
            );
        }
    }

    #[test]
    fn loan_progress_is_share_repaid() {
        assert_eq!(loan_progress(Some(100_000), -75_000), Some(0.25));
        assert_eq!(loan_progress(Some(100_000), 0), Some(1.0));
        // More debt than the original amount never gives a negative progress.
        assert_eq!(loan_progress(Some(100_000), -120_000), Some(0.0));
        assert_eq!(loan_progress(None, -5), None);
        assert_eq!(loan_progress(Some(0), -5), None);
        assert_eq!(progress_label(0.374), "37 % getilgt");
    }

    #[test]
    fn top_items_carry_the_unchecked_badge() {
        let mut a = account(1, "Giro", "Bank A", AccountKind::Checking, 100);
        a.new_count = 3;
        let mut b = account(2, "Alt", "Bank A", AccountKind::Checking, 0);
        b.new_count = 9;
        b.archived_unix = Some(1);
        let accounts = [a, b];
        let folded = HashSet::new();
        let rows = build(
            &input(&accounts, &[], &folded, GroupMode::Banks, ""),
            &money,
        );
        assert_eq!(rows[0].key, "new");
        assert_eq!(rows[0].badge, "3");
        assert_eq!(rows[1].key, "wealth");
        // No unchecked bookings: no badge at all (never "0").
        let none = [account(1, "Giro", "Bank A", AccountKind::Checking, 100)];
        let rows = build(&input(&none, &[], &folded, GroupMode::Banks, ""), &money);
        assert_eq!(rows[0].badge, "");
    }

    #[test]
    fn accounts_group_by_bank_and_kind() {
        let accounts = [
            account(1, "Giro", "Zeta Bank", AccountKind::Checking, 1),
            account(2, "Tagesgeld", "alpha Bank", AccountKind::Savings, 2),
            account(3, "Depot", "Zeta Bank", AccountKind::Brokerage, 3),
        ];
        let folded = HashSet::new();
        let banks = build(
            &input(&accounts, &[], &folded, GroupMode::Banks, ""),
            &money,
        );
        let heads: Vec<&str> = banks
            .iter()
            .filter(|r| r.kind == kind::GROUP)
            .map(|r| r.label.as_str())
            .collect();
        assert_eq!(heads, ["alpha Bank", "Zeta Bank"]);
        let kinds = build(&input(&accounts, &[], &folded, GroupMode::Kind, ""), &money);
        let heads: Vec<&str> = kinds
            .iter()
            .filter(|r| r.kind == kind::GROUP)
            .map(|r| r.label.as_str())
            .collect();
        assert_eq!(heads, ["Girokonten", "Sparkonten", "Depots"]);
    }

    #[test]
    fn user_groups_hold_their_accounts() {
        let mut a = account(1, "Giro", "A", AccountKind::Checking, 1);
        a.user_group_uuid = Some("g1".into());
        let b = account(2, "Bar", "A", AccountKind::Cash, 1);
        let group = |uuid: &str, name: &str, ungrouped: bool| UserGroup {
            uuid: uuid.into(),
            name: name.into(),
            sf_symbol: String::new(),
            color_hex: String::new(),
            sort_order: 0,
            include_in_total: true,
            in_total: true,
            is_ungrouped: ungrouped,
            parent_uuid: None,
            depth: 0,
            balance_cents: 0,
            balances: vec![],
            accounts: vec![],
        };
        let groups = [group("g1", "Privat", false), group("", "Ohne Gruppe", true)];
        let accounts = [a, b];
        let folded = HashSet::new();
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "");
        inp.user_groups = &groups;
        let rows = build(&inp, &money);
        let labels: Vec<&str> = rows
            .iter()
            .filter(|r| matches!(r.kind, kind::GROUP | kind::ACCOUNT))
            .map(|r| r.label.as_str())
            .collect();
        assert_eq!(labels, ["Privat", "Giro", "Ohne Gruppe", "Bar"]);
    }

    #[test]
    fn search_filters_accounts_and_ignores_folding() {
        let accounts = [
            account(1, "Giro", "Bank A", AccountKind::Checking, 1),
            account(2, "Tagesgeld", "Bank B", AccountKind::Savings, 2),
        ];
        let mut folded = HashSet::new();
        folded.insert("g:Bank B".to_string());
        let rows = build(
            &input(&accounts, &[], &folded, GroupMode::Banks, "tages"),
            &money,
        );
        let accts: Vec<&str> = rows
            .iter()
            .filter(|r| r.kind == kind::ACCOUNT)
            .map(|r| r.label.as_str())
            .collect();
        assert_eq!(accts, ["Tagesgeld"]);
    }

    #[test]
    fn loan_rows_show_repayment_progress() {
        let mut loan = account(1, "Baukredit", "Bank", AccountKind::Loan, -60_000);
        loan.initial_balance_cents = Some(100_000);
        let accounts = [loan];
        let folded = HashSet::new();
        let rows = build(&input(&accounts, &[], &folded, GroupMode::Kind, ""), &money);
        let r = rows.iter().find(|r| r.kind == kind::ACCOUNT).unwrap();
        assert!((r.progress - 0.4).abs() < 1e-6);
        assert_eq!(r.detail, "40 % getilgt");
    }

    #[test]
    fn payment_and_document_sections_fold() {
        let accounts = [account(1, "Giro", "A", AccountKind::Checking, 1)];
        let mut folded = HashSet::new();
        let open = build(
            &input(&accounts, &[], &folded, GroupMode::Banks, ""),
            &money,
        );
        let planned = open.iter().find(|r| r.key == "planned").unwrap();
        assert_eq!(planned.badge, "4");
        assert_eq!(
            open.iter().find(|r| r.key == "mandates").unwrap().badge,
            "2"
        );
        assert!(keys(&open).contains(&"docs"));
        folded.insert("payments".into());
        folded.insert("documents".into());
        let closed = build(
            &input(&accounts, &[], &folded, GroupMode::Banks, ""),
            &money,
        );
        assert!(!keys(&closed).contains(&"planned"));
        assert!(!keys(&closed).contains(&"docs"));
        assert!(keys(&closed).contains(&"toggle:payments"));
    }

    #[test]
    fn category_tree_shows_totals_and_folds_subtrees() {
        let cats = [
            category(1, None, "Haushalt", 0, -5000),
            category(2, Some(1), "Strom", 1, -3000),
            category(3, Some(1), "Miete", 1, -2000),
            category(4, None, "Gehalt", 0, 9000),
        ];
        let accounts = [account(1, "Giro", "A", AccountKind::Checking, 1)];
        let mut folded = HashSet::new();
        let rows = build(
            &input(&accounts, &cats, &folded, GroupMode::Banks, ""),
            &money,
        );
        let tree: Vec<&SideRow> = rows.iter().filter(|r| r.kind == kind::CATEGORY).collect();
        assert_eq!(tree.len(), 4);
        assert_eq!(tree[0].amount, "-5000 EUR");
        assert!(tree[0].negative);
        assert_eq!(tree[0].fold, 1);
        assert_eq!(tree[1].fold, 0);
        assert_eq!(tree[1].depth, tree[0].depth + 1);
        assert_eq!(tree[3].amount, "9000 EUR");
        folded.insert(category_fold_id("cat:1").unwrap());
        let rows = build(
            &input(&accounts, &cats, &folded, GroupMode::Banks, ""),
            &money,
        );
        let tree: Vec<&str> = rows
            .iter()
            .filter(|r| r.kind == kind::CATEGORY)
            .map(|r| r.label.as_str())
            .collect();
        assert_eq!(tree, ["Haushalt", "Gehalt"]);
    }

    #[test]
    fn privacy_hides_amounts_but_not_labels() {
        let accounts = [account(1, "Giro", "A", AccountKind::Checking, 1234)];
        let cats = [category(1, None, "Haushalt", 0, -5000)];
        let folded = HashSet::new();
        let mut inp = input(&accounts, &cats, &folded, GroupMode::Banks, "");
        inp.privacy = true;
        let rows = build(&inp, &money);
        for r in rows.iter().filter(|r| !r.amount.is_empty()) {
            assert_eq!(r.amount, crate::daily::MASK);
            assert!(!r.negative);
        }
        assert!(rows.iter().any(|r| r.label == "Haushalt"));
    }

    #[test]
    fn offline_accounts_are_marked_and_masked_in_private_mode() {
        let accounts = [
            account(1, "Giro", "Bank A", AccountKind::Checking, 1),
            account(2, "Haushaltskasse", "", AccountKind::Cash, 2),
        ];
        let folded = HashSet::new();
        let offline: HashSet<i64> = [2].into_iter().collect();
        let row = |rows: &[SideRow], key: &str| {
            rows.iter()
                .find(|r| r.kind == kind::ACCOUNT && r.key == key)
                .cloned()
                .unwrap()
        };
        let open = build_with(
            &input(&accounts, &[], &folded, GroupMode::Kind, ""),
            &offline,
            &money,
        );
        assert_eq!(row(&open, "acct:2").label, "Haushaltskasse");
        assert_eq!(row(&open, "acct:2").detail, OFFLINE_DETAIL);
        assert_eq!(row(&open, "acct:1").detail, "Bank A");
        let mut inp = input(&accounts, &[], &folded, GroupMode::Kind, "");
        inp.privacy = true;
        let private = build_with(&inp, &offline, &money);
        // Offline name masked, key unchanged so the row stays selectable.
        assert_eq!(row(&private, "acct:2").label, crate::daily::MASK);
        // Other accounts keep their label (privacy hides amounts only).
        assert_eq!(row(&private, "acct:1").label, "Giro");
        // Without known offline accounts nothing is marked.
        let none = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(row(&none, "acct:2").label, "Haushaltskasse");
        assert_eq!(row(&none, "acct:2").detail, "");
    }

    fn user_group(
        uuid: &str,
        name: &str,
        parent: Option<&str>,
        depth: u32,
        in_total: bool,
        balances: &[(&str, i64)],
    ) -> UserGroup {
        UserGroup {
            uuid: uuid.into(),
            name: name.into(),
            sf_symbol: String::new(),
            color_hex: String::new(),
            sort_order: 0,
            include_in_total: in_total,
            in_total,
            is_ungrouped: false,
            parent_uuid: parent.map(Into::into),
            depth,
            balance_cents: 0,
            balances: balances
                .iter()
                .map(|(currency, cents)| girocrab_core::CurrencyAmount {
                    currency: (*currency).into(),
                    cents: *cents,
                })
                .collect(),
            accounts: vec![],
        }
    }

    fn group_amount(rows: &[SideRow], label: &str) -> Option<String> {
        rows.iter()
            .find(|r| r.kind == kind::GROUP && r.label == label)
            .map(|r| r.amount.clone())
    }

    #[test]
    fn user_group_headers_include_subgroups() {
        let mut giro = account(1, "Giro", "A", AccountKind::Checking, 100);
        giro.currency = "USD".into();
        giro.user_group_uuid = Some("p".into());
        let mut trip = account(2, "Reisekasse", "A", AccountKind::Cash, 200);
        trip.currency = "USD".into();
        trip.user_group_uuid = Some("c".into());
        // core balances: the parent rolls up its included subgroup
        let groups = [
            user_group("p", "Privat", None, 0, true, &[("USD", 300)]),
            user_group("c", "Reise", Some("p"), 1, true, &[("USD", 200)]),
        ];
        let accounts = [giro, trip];
        let folded = HashSet::new();
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(group_amount(&rows, "Privat").as_deref(), Some("300 USD"));
        assert_eq!(group_amount(&rows, "Reise").as_deref(), Some("200 USD"));
        // a search sums only the matching accounts
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "giro");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(group_amount(&rows, "Privat").as_deref(), Some("100 USD"));
        assert_eq!(group_amount(&rows, "Reise"), None);
        // privacy masks the core figures too
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "");
        inp.user_groups = &groups;
        inp.privacy = true;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(
            group_amount(&rows, "Privat").as_deref(),
            Some(crate::daily::MASK)
        );
    }

    #[test]
    fn excluded_child_subtree_does_not_mark_parent_total_incomplete() {
        let mut known = account(1, "Bekannt", "A", AccountKind::Checking, 500);
        known.user_group_uuid = Some("p".into());
        let mut unknown = account(2, "Unbekannt", "A", AccountKind::Checking, 0);
        unknown.user_group_uuid = Some("c".into());
        unknown.balance_unknown = true;
        let groups = [
            user_group("p", "Parent", None, 0, false, &[("EUR", 500)]),
            user_group("c", "Child", Some("p"), 1, false, &[("EUR", 0)]),
        ];
        let accounts = [known, unknown];
        let folded = HashSet::new();
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(group_amount(&rows, "Parent").as_deref(), Some("500 EUR"));
    }

    #[test]
    fn included_child_of_excluded_parent_stays_in_parent_sum() {
        let mut alpha = account(1, "Alpha", "A", AccountKind::Checking, 500);
        alpha.user_group_uuid = Some("p".into());
        let mut beta = account(2, "Beta", "A", AccountKind::Checking, 200);
        beta.user_group_uuid = Some("c".into());
        beta.balance_unknown = true;
        let mut child = user_group("c", "Child", Some("p"), 1, false, &[("EUR", 200)]);
        child.include_in_total = true; // own switch on, but effective via excluded parent off
        let groups = [
            user_group("p", "Parent", None, 0, false, &[("EUR", 700)]),
            child,
        ];
        let accounts = [alpha, beta];
        let folded = HashSet::new();
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(
            group_amount(&rows, "Parent").as_deref(),
            Some("700 EUR (unvollständig)")
        );
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "a");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(
            group_amount(&rows, "Parent").as_deref(),
            Some("700 EUR (unvollständig)")
        );
    }

    #[test]
    fn currency_less_account_reads_the_same_with_and_without_search() {
        let mut cash = account(1, "Kasse", "A", AccountKind::Cash, 100);
        cash.currency = String::new();
        cash.user_group_uuid = Some("x".into());
        // core balances after #2154: no currency counts as EUR
        let groups = [user_group("x", "X", None, 0, true, &[("EUR", 100)])];
        let accounts = [cash];
        let folded = HashSet::new();
        for query in ["", "kasse"] {
            let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, query);
            inp.user_groups = &groups;
            let rows = build_with(&inp, &HashSet::new(), &money);
            assert_eq!(group_amount(&rows, "X").as_deref(), Some("100 EUR"));
        }
    }

    #[test]
    fn excluded_group_header_keeps_its_own_sum() {
        let mut cash = account(1, "Kasse", "A", AccountKind::Cash, 500);
        cash.user_group_uuid = Some("x".into());
        // effective flag: the group is taken out of the total
        cash.in_total = false;
        let mut old = account(2, "Alt", "A", AccountKind::Cash, 70);
        old.user_group_uuid = Some("x".into());
        old.in_total = false;
        old.archived_unix = Some(1);
        let groups = [user_group("x", "Extern", None, 0, false, &[("EUR", 500)])];
        let accounts = [cash, old];
        let folded = HashSet::new();
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(group_amount(&rows, "Extern").as_deref(), Some("500 EUR"));
        // member sum during a search: own switch, archived accounts skipped
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "a");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(group_amount(&rows, "Extern").as_deref(), Some("500 EUR"));
    }

    #[test]
    fn toggle_keys_are_recognised() {
        assert_eq!(toggle_id("toggle:payments"), Some("payments"));
        assert_eq!(toggle_id("acct:1"), None);
        assert_eq!(category_fold_id("acct:1"), None);
    }

    /// Tree order: 1 (2, 3), 4 (5), 6.
    const TREE: [(i64, Option<i64>); 6] = [
        (1, None),
        (2, Some(1)),
        (3, Some(1)),
        (4, None),
        (5, Some(4)),
        (6, None),
    ];

    #[test]
    fn move_category_stays_among_siblings() {
        // Top level: children of 1 and 4 in between do not count as neighbours.
        assert_eq!(move_category(&TREE, 4, -1), Some((None, vec![4, 1, 6])));
        assert_eq!(move_category(&TREE, 4, 1), Some((None, vec![1, 6, 4])));
        // Sub-level: only the children of the same parent are returned.
        assert_eq!(move_category(&TREE, 3, -1), Some((Some(1), vec![3, 2])));
        assert_eq!(move_category(&TREE, 2, 1), Some((Some(1), vec![3, 2])));
    }

    #[test]
    fn move_category_stops_at_the_edges() {
        assert_eq!(move_category(&TREE, 1, -1), None);
        assert_eq!(move_category(&TREE, 6, 1), None);
        assert_eq!(move_category(&TREE, 2, -1), None);
        assert_eq!(move_category(&TREE, 3, 1), None);
        // An only child cannot move at all.
        assert_eq!(move_category(&TREE, 5, -1), None);
        assert_eq!(move_category(&TREE, 5, 1), None);
    }

    #[test]
    fn move_category_rejects_unknown_ids_and_no_op_steps() {
        assert_eq!(move_category(&TREE, 9, 1), None);
        assert_eq!(move_category(&TREE, 1, 0), None);
        assert_eq!(move_category(&TREE, 1, 3), None);
        assert_eq!(move_category(&[], 1, 1), None);
    }

    #[test]
    fn move_category_handles_wider_steps() {
        let flat = [(1, None), (2, None), (3, None)];
        assert_eq!(move_category(&flat, 1, 2), Some((None, vec![2, 3, 1])));
        assert_eq!(move_category(&flat, 3, -2), Some((None, vec![3, 1, 2])));
    }

    #[test]
    fn test_sidebar_fixed_width_and_pinned_structure() {
        assert_eq!(SIDEBAR_FIXED_WIDTH_PX, 256);
        for id in ["accounts", "payments", "documents", "categories"] {
            assert!(is_sidebar_section_pinned(id), "{id}");
        }
        assert!(!is_sidebar_section_pinned("g:Bank"));
        assert!(!is_sidebar_section_pinned("c:5"));
        assert!(!is_sidebar_section_pinned(""));
        // Every section the builder emits is pinned.
        let accounts = [testing::account(1, "Giro", "A", AccountKind::Checking, 0)];
        let folded = HashSet::new();
        let rows = build(
            &input(&accounts, &[], &folded, GroupMode::Banks, ""),
            &money,
        );
        for r in rows.iter().filter(|r| r.kind == kind::SECTION) {
            let id = toggle_id(&r.key).unwrap();
            assert!(is_sidebar_section_pinned(id), "{}", r.key);
        }
    }

    #[test]
    fn recursive_fold_targets_cover_nested_groups_and_categories() {
        let mut parent = UserGroup {
            uuid: "u-parent".into(),
            name: "Girokonto".into(),
            sf_symbol: "folder".into(),
            color_hex: String::new(),
            sort_order: 0,
            include_in_total: true,
            in_total: true,
            is_ungrouped: false,
            balance_cents: 0,
            balances: Vec::new(),
            accounts: Vec::new(),
            parent_uuid: None,
            depth: 0,
        };
        let child = UserGroup {
            uuid: "u-child".into(),
            name: "Sparkasse".into(),
            parent_uuid: Some("u-parent".into()),
            depth: 1,
            ..parent.clone()
        };
        let sibling = UserGroup {
            uuid: "u-sib".into(),
            name: "Depot".into(),
            parent_uuid: None,
            depth: 0,
            ..parent.clone()
        };
        parent.name = "Girokonto".into();
        let groups = [parent, child, sibling];

        // Container-only parent (no direct accounts) + subgroup with account:
        let mut a2 = testing::account(2, "Konto B", "Bank", AccountKind::Checking, 200);
        a2.user_group_uuid = Some("u-child".into());
        let mut a3 = testing::account(3, "Depot C", "Bank", AccountKind::Brokerage, 300);
        a3.user_group_uuid = Some("u-sib".into());
        let accounts = [a2, a3];

        // Alt-click on Girokonto (keyed by UUID) folds Girokonto AND Sparkasse, leaving Depot untouched.
        let targets = fold_targets(
            "g:u-parent",
            &accounts,
            &groups,
            &[],
            GroupMode::Groups,
            true,
        );
        assert_eq!(targets, vec!["g:u-parent", "g:u-child"]);
        let mut folded = HashSet::new();
        apply_fold(&mut folded, "g:u-parent", &targets);
        assert!(folded.contains("g:u-parent"));
        assert!(folded.contains("g:u-child"));
        assert!(!folded.contains("g:u-sib"));

        // build() shows container-only parent and hides its subgroup when folded.
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "");
        inp.user_groups = &groups;
        let built = build(&inp, &money);
        assert!(built.iter().any(|r| r.key == "toggle:g:u-parent"));
        assert!(!built.iter().any(|r| r.key == "toggle:g:u-child"));

        // Normal reopen of Girokonto shows Sparkasse header, still collapsed!
        let single = fold_targets(
            "g:u-parent",
            &accounts,
            &groups,
            &[],
            GroupMode::Groups,
            false,
        );
        apply_fold(&mut folded, "g:u-parent", &single);
        assert!(!folded.contains("g:u-parent"));
        assert!(folded.contains("g:u-child"));
        let mut inp2 = input(&accounts, &[], &folded, GroupMode::Groups, "");
        inp2.user_groups = &groups;
        let built2 = build(&inp2, &money);
        assert!(
            built2
                .iter()
                .any(|r| r.key == "toggle:g:u-child" && r.fold == 2)
        );
        assert!(!built2.iter().any(|r| r.key == "acct:2"));

        // Search retains container-only parent with summed matching descendant balance (200 ct).
        let mut inp_search = input(&accounts, &[], &folded, GroupMode::Groups, "Konto B");
        inp_search.user_groups = &groups;
        let built_search = build(&inp_search, &money);
        let parent_row = built_search
            .iter()
            .find(|r| r.key == "toggle:g:u-parent")
            .expect("container parent shown during search");
        assert_eq!(parent_row.amount, money(200, "EUR"));
        assert_eq!(
            built_search.iter().filter(|r| r.key == "acct:2").count(),
            1,
            "descendant account rendered only once under its direct group"
        );

        // Nested categories: Alt-click on root branch covers branch descendants only (not leaves).
        let cats = [
            category(1, None, "Ausgaben", 0, 0),
            category(2, Some(1), "Wohnen", 1, 0),
            category(3, Some(2), "Miete", 2, 0),
            category(4, None, "Einnahmen", 0, 0),
        ];
        let cat_targets = fold_targets("c:1", &[], &[], &cats, GroupMode::Groups, true);
        assert_eq!(cat_targets, vec!["c:1", "c:2"]);
        let all_cat_targets = fold_targets("categories", &[], &[], &cats, GroupMode::Groups, true);
        assert_eq!(all_cat_targets, vec!["categories", "c:1", "c:2"]);
    }

    #[test]
    fn padded_bank_names_normalize_into_one_distinct_scope() {
        let mut padded = account(1, "Giro A", " Bank", AccountKind::Checking, 0);
        padded.bank_name = " Bank".into();
        let plain = account(2, "Giro B", "Bank", AccountKind::Checking, 0);
        let accounts = [padded, plain];

        // Sidebar rows collapse `" Bank"` and `"Bank"` into a single `"Bank"` header.
        let folded = HashSet::new();
        let built = build(
            &input(&accounts, &[], &folded, GroupMode::Banks, ""),
            &money,
        );
        let bank_headers: Vec<_> = built.iter().filter(|r| r.key == "toggle:g:Bank").collect();
        assert_eq!(bank_headers.len(), 1);

        // Export scope for `toggle:g:Bank` includes both accounts.
        let scope = export_scope("toggle:g:Bank", &accounts, &[], GroupMode::Banks)
            .expect("normalized bank scope");
        assert_eq!(scope.label, "Bank");
        assert_eq!(scope.ids, vec![1, 2]);
    }

    #[test]
    fn group_and_overall_sums_mark_unknown_balances_incomplete() {
        let known = account(1, "Giro", "Bank A", AccountKind::Checking, 10_000);
        let mut card = account(2, "Karte", "Bank A", AccountKind::CreditCard, 0);
        card.balance_unknown = true;
        let folded = HashSet::new();
        let rows = build(
            &input(
                &[known.clone(), card.clone()],
                &[],
                &folded,
                GroupMode::Banks,
                "",
            ),
            &money,
        );
        let head = rows
            .iter()
            .find(|r| r.kind == kind::GROUP && r.label == "Bank A")
            .unwrap();
        assert_eq!(head.amount, "10000 EUR (unvollständig)");
        let wealth = rows.iter().find(|r| r.key == "wealth").unwrap();
        assert_eq!(wealth.amount, "10000 EUR (unvollständig)");
        let all = rows.iter().find(|r| r.key == "all").unwrap();
        assert_eq!(all.amount, "10000 EUR (unvollständig)");
        let card_row = rows.iter().find(|r| r.key == "acct:2").unwrap();
        assert_eq!(card_row.amount, "—");

        // A reported zero is a known balance: no incomplete marker.
        card.balance_unknown = false;
        let rows = build(
            &input(&[known, card], &[], &folded, GroupMode::Banks, ""),
            &money,
        );
        let head = rows
            .iter()
            .find(|r| r.kind == kind::GROUP && r.label == "Bank A")
            .unwrap();
        assert_eq!(head.amount, "10000 EUR");
        assert_eq!(
            rows.iter().find(|r| r.key == "wealth").unwrap().amount,
            "10000 EUR"
        );
    }

    #[test]
    fn order_only_group_marks_unknown_evidence_balance_incomplete() {
        let mut known = account(1, "Bestellung", "A", AccountKind::Order, 500);
        known.user_group_uuid = Some("p".into());
        known.in_total = false;
        let mut unknown = account(2, "Bestellung offen", "A", AccountKind::Order, 0);
        unknown.user_group_uuid = Some("c".into());
        unknown.in_total = false;
        unknown.balance_unknown = true;
        let groups = [
            user_group("p", "Bestellgruppen", None, 0, true, &[("EUR", 500)]),
            user_group("c", "Untergruppe", Some("p"), 1, true, &[("EUR", 0)]),
        ];
        let accounts = [known, unknown];
        let folded = HashSet::new();
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(
            group_amount(&rows, "Bestellgruppen").as_deref(),
            Some("500 EUR (unvollständig)")
        );

        // a search that finds all of them shows the same sum
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "Bestellung");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(
            group_amount(&rows, "Bestellgruppen").as_deref(),
            Some("500 EUR (unvollständig)")
        );

        // the orders of a mixed group stay outside its sum, also as the only hits
        let mut giro = account(3, "Giro", "A", AccountKind::Checking, 100);
        giro.user_group_uuid = Some("p".into());
        let accounts = [accounts[0].clone(), accounts[1].clone(), giro];
        let mut inp = input(&accounts, &[], &folded, GroupMode::Groups, "Bestellung");
        inp.user_groups = &groups;
        let rows = build_with(&inp, &HashSet::new(), &money);
        assert_eq!(
            group_amount(&rows, "Bestellgruppen").as_deref(),
            Some("0 EUR")
        );
    }
}
