//! `BookingListModel`: the booking list as a Qt list model (Linux only, no Mac counterpart).
//!
//! Every booking of the list filter is a row from the start (the scroll bar is right at once, a
//! drag lands anywhere), but only the pages the view shows are loaded: `want` names the rows in
//! view, their pages are fetched on worker threads at any offset (the core answers a page deep in
//! the list as fast as the first one), nearest first, at most two at a time; pages a newer view no
//! longer needs are not fetched at all. A few pages stay cached. A row not loaded yet answers
//! `loaded = false` and the view draws a skeleton. The page bookkeeping lives in [`Pages`] (no Qt,
//! unit tested); the QObject only adds the threads and the Qt signals.

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;
        include!("cxx-qt-lib/qlist.h");
        type QList_i32 = cxx_qt_lib::QList<i32>;
    }

    unsafe extern "C++Qt" {
        include!(<QtCore/QAbstractListModel>);
        #[qobject]
        type QAbstractListModel;
    }

    extern "RustQt" {
        #[qobject]
        #[base = QAbstractListModel]
        #[qml_element]
        #[qproperty(i32, count)]
        type BookingListModel = super::BookingListRust;
    }

    unsafe extern "RustQt" {
        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut BookingListModel>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QList_i32,
        );

        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut BookingListModel>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut BookingListModel>);

        #[inherit]
        fn index(
            self: &BookingListModel,
            row: i32,
            column: i32,
            parent: &QModelIndex,
        ) -> QModelIndex;
    }

    unsafe extern "RustQt" {
        /// The running and end-of-day balances a page brought (`running_balances`,
        /// `day_balances` as JSON) for `ListBalances.merge`.
        #[qsignal]
        fn balances(self: Pin<&mut BookingListModel>, page_json: QString);

        /// A page arrived (its rows changed): e.g. a selection waiting for its row.
        #[qsignal]
        #[cxx_name = "pageLoaded"]
        fn page_loaded(self: Pin<&mut BookingListModel>);
    }

    unsafe extern "RustQt" {
        #[qinvokable]
        #[cxx_override]
        fn data(self: &BookingListModel, index: &QModelIndex, role: i32) -> QVariant;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &BookingListModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &BookingListModel, parent: &QModelIndex) -> i32;

        /// The list filter (`ListBalances.listFilter()` as JSON). A new filter counts the rows
        /// and drops every page; the same filter again (an edit) keeps the rows on screen and
        /// fetches the pages again as they come into view.
        #[qinvokable]
        #[cxx_name = "setFilter"]
        fn set_filter(self: Pin<&mut BookingListModel>, filter_json: &QString);

        /// The rows in view (the list calls it while it moves, throttled).
        #[qinvokable]
        fn want(self: Pin<&mut BookingListModel>, first: i32, last: i32);

        /// Row of the booking `id` among the loaded pages, -1 when it is not loaded.
        #[qinvokable]
        #[cxx_name = "rowOf"]
        fn row_of(self: &BookingListModel, id: i64) -> i32;

        /// The booking of `row` as JSON, "" while its page is not loaded.
        #[qinvokable]
        #[cxx_name = "bookingAt"]
        fn booking_at(self: &BookingListModel, row: i32) -> QString;

        /// The booking date of `row`, "" while its page is not loaded.
        #[qinvokable]
        #[cxx_name = "dateAt"]
        fn date_at(self: &BookingListModel, row: i32) -> QString;

        /// Row of the first booking on `date` (YYYY-MM-DD) or before it.
        #[qinvokable]
        #[cxx_name = "rowForDate"]
        fn row_for_date(self: &BookingListModel, date: &QString) -> i32;
    }

    impl cxx_qt::Threading for BookingListModel {}
}

use core::pin::Pin;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{
    QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};

/// Rows per page: about two screens.
const PAGE: i32 = 100;
/// Pages kept, the least recently wanted ones go first.
const MAX_PAGES: usize = 40;
/// Pages fetched at the same time (the core serves one vault call at a time anyway).
const IN_FLIGHT: usize = 2;

const ROLE_LOADED: i32 = 0x100;
const ROLE_JSON: i32 = 0x101;
const ROLE_DAY_START: i32 = 0x102;
const ROLE_DAY_END: i32 = 0x103;
const ROLE_DAY_SUM: i32 = 0x104;

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: i64,
    pub json: String,
    pub date: String,
    pub cents: i64,
}

/// The page bookkeeping of the model, without Qt.
#[derive(Default)]
pub struct Pages {
    count: i32,
    pages: HashMap<i32, Vec<Row>>,
    /// least recently wanted first
    lru: VecDeque<i32>,
    /// on their way
    pending: HashSet<i32>,
    /// still needed by the current view, nearest first
    queue: VecDeque<i32>,
    /// from before a refresh: still shown, fetched again when in view
    stale: HashSet<i32>,
}

impl Pages {
    fn reset(&mut self, count: i32) {
        *self = Pages {
            count,
            ..Pages::default()
        };
    }

    /// The same list after an edit: the pages stay on screen until fetched again.
    fn refresh(&mut self) {
        self.pending.clear();
        self.queue.clear();
        self.stale = self.pages.keys().copied().collect();
    }

    fn touch(&mut self, page: i32) {
        self.lru.retain(|&p| p != page);
        self.lru.push_back(page);
    }

    /// The view shows rows `first..=last`: queues their pages (nearest the middle first), then
    /// one page beyond each end (a day reaching across, the next scroll step). Returns the pages
    /// to fetch now, at most `IN_FLIGHT` on their way.
    fn want(&mut self, first: i32, last: i32) -> Vec<i32> {
        self.queue.clear();
        if self.count == 0 {
            return Vec::new();
        }
        let clamp = |r: i32| r.clamp(0, self.count - 1);
        let (a, b) = (clamp(first.min(last)) / PAGE, clamp(first.max(last)) / PAGE);
        let mid = (a + b) / 2;
        let mut wanted: Vec<i32> = (a..=b).collect();
        wanted.sort_by_key(|p| (p - mid).abs());
        let last_page = (self.count - 1) / PAGE;
        wanted.extend(
            [a - 1, b + 1]
                .into_iter()
                .filter(|p| (0..=last_page).contains(p)),
        );
        for p in wanted {
            if self.pages.contains_key(&p) && !self.stale.contains(&p) {
                self.touch(p);
            } else if !self.pending.contains(&p) {
                self.queue.push_back(p);
            }
        }
        self.next()
    }

    /// Queued pages that may start now.
    fn next(&mut self) -> Vec<i32> {
        let mut out = Vec::new();
        while self.pending.len() < IN_FLIGHT {
            let Some(p) = self.queue.pop_front() else {
                break;
            };
            self.pending.insert(p);
            out.push(p);
        }
        out
    }

    /// A page came back (`None`: the fetch failed, the page is asked for again when in view).
    /// Returns the pages to fetch next.
    fn arrived(&mut self, page: i32, rows: Option<Vec<Row>>) -> Vec<i32> {
        self.pending.remove(&page);
        if let Some(rows) = rows {
            self.stale.remove(&page);
            self.pages.insert(page, rows);
            self.touch(page);
            while self.lru.len() > MAX_PAGES {
                if let Some(old) = self.lru.pop_front() {
                    self.pages.remove(&old);
                    self.stale.remove(&old);
                }
            }
        }
        self.next()
    }

    fn row(&self, row: i32) -> Option<&Row> {
        if row < 0 {
            return None;
        }
        self.pages.get(&(row / PAGE))?.get((row % PAGE) as usize)
    }

    /// First booking of its day: the row above (when loaded) has another date.
    fn day_start(&self, row: i32) -> bool {
        let Some(r) = self.row(row) else { return false };
        row == 0 || self.row(row - 1).is_some_and(|p| p.date != r.date)
    }

    /// Last booking of its day: the row below (when loaded) has another date.
    fn day_end(&self, row: i32) -> bool {
        let Some(r) = self.row(row) else { return false };
        row == self.count - 1 || self.row(row + 1).is_some_and(|n| n.date != r.date)
    }

    /// Sum of the loaded bookings on the day of `row`.
    fn day_sum(&self, row: i32) -> i64 {
        let Some(r) = self.row(row) else { return 0 };
        let same = |i: i32| self.row(i).filter(|x| x.date == r.date).map(|x| x.cents);
        let up = (0..row).rev().map_while(same).sum::<i64>();
        let down = (row..self.count).map_while(same).sum::<i64>();
        up + down
    }

    fn row_of(&self, id: i64) -> Option<i32> {
        self.pages.iter().find_map(|(p, rows)| {
            rows.iter()
                .position(|r| r.id == id)
                .map(|i| p * PAGE + i as i32)
        })
    }
}

#[derive(Default)]
pub struct BookingListRust {
    count: i32,
    filter: String,
    generation: u64,
    pages: RefCell<Pages>,
}

impl qobject::BookingListModel {
    fn row_count(&self, _parent: &QModelIndex) -> i32 {
        self.rust().count
    }

    fn role_names(&self) -> QHash<QHashPair_i32_QByteArray> {
        let mut h = QHash::<QHashPair_i32_QByteArray>::default();
        h.insert(ROLE_LOADED, QByteArray::from("loaded"));
        h.insert(ROLE_JSON, QByteArray::from("bookingJson"));
        h.insert(ROLE_DAY_START, QByteArray::from("dayStart"));
        h.insert(ROLE_DAY_END, QByteArray::from("dayEnd"));
        h.insert(ROLE_DAY_SUM, QByteArray::from("daySum"));
        h
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let pages = self.rust().pages.borrow();
        let row = index.row();
        // explicit values for a row not loaded: a reused delegate must not keep the previous row's
        let Some(r) = pages.row(row) else {
            return match role {
                ROLE_LOADED | ROLE_DAY_START | ROLE_DAY_END => QVariant::from(&false),
                ROLE_DAY_SUM => QVariant::from(&0f64),
                _ => QVariant::from(&QString::default()),
            };
        };
        match role {
            ROLE_LOADED => QVariant::from(&true),
            ROLE_JSON => QVariant::from(&QString::from(&r.json)),
            ROLE_DAY_START => QVariant::from(&pages.day_start(row)),
            ROLE_DAY_END => QVariant::from(&pages.day_end(row)),
            ROLE_DAY_SUM => QVariant::from(&(pages.day_sum(row) as f64)),
            _ => QVariant::from(&QString::default()),
        }
    }

    fn want(self: Pin<&mut Self>, first: i32, last: i32) {
        let start = self.rust().pages.borrow_mut().want(first, last);
        self.fetch(start);
    }

    /// Fetches `pages` on worker threads; each answer comes back through `page_arrived`.
    fn fetch(&self, pages: Vec<i32>) {
        for page in pages {
            let (filter, generation) = (self.rust().filter.clone(), self.rust().generation);
            let thread = self.qt_thread();
            std::thread::spawn(move || {
                let fetched = fetch(&filter, page);
                let _ = thread.queue(move |model| model.page_arrived(generation, page, fetched));
            });
        }
    }

    fn page_arrived(
        mut self: Pin<&mut Self>,
        generation: u64,
        page: i32,
        fetched: Result<Fetched, String>,
    ) {
        if generation != self.rust().generation {
            return;
        }
        let (rows, balances) = match fetched {
            Ok(f) => (Some(f.rows), f.balances),
            Err(_) => (None, String::new()),
        };
        let n = rows.as_ref().map_or(0, |r| r.len() as i32);
        let next = self.rust().pages.borrow_mut().arrived(page, rows);
        self.fetch(next);
        if !balances.is_empty() {
            self.as_mut().balances(QString::from(&balances));
        }
        if n == 0 {
            return;
        }
        // the neighbours' edge rows too: their day start / end and day sums depend on this page
        let count = self.rust().count;
        let (first, last) = ((page * PAGE - 1).max(0), (page * PAGE + n).min(count - 1));
        let root = QModelIndex::default();
        let (tl, br) = (self.index(first, 0, &root), self.index(last, 0, &root));
        self.as_mut()
            .data_changed(&tl, &br, &QList::<i32>::default());
        self.as_mut().page_loaded();
    }

    fn row_of(&self, id: i64) -> i32 {
        self.rust().pages.borrow().row_of(id).unwrap_or(-1)
    }

    fn booking_at(&self, row: i32) -> QString {
        let pages = self.rust().pages.borrow();
        pages
            .row(row)
            .map(|r| QString::from(&r.json))
            .unwrap_or_default()
    }

    fn date_at(&self, row: i32) -> QString {
        let pages = self.rust().pages.borrow();
        pages
            .row(row)
            .map(|r| QString::from(&r.date))
            .unwrap_or_default()
    }

    fn row_for_date(&self, date: &QString) -> i32 {
        let (filter, count) = (&self.rust().filter, self.rust().count);
        let day = date.to_string();
        // bookings on that day or later, minus those on that day: the rows above it
        let on_or_after = count_rows(&narrowed(filter, Some(&day), None)).unwrap_or(0);
        let on = count_rows(&narrowed(filter, Some(&day), Some(&day))).unwrap_or(0);
        (on_or_after - on).clamp(0, (count - 1).max(0))
    }

    fn set_filter(mut self: Pin<&mut Self>, filter_json: &QString) {
        let filter = filter_json.to_string();
        let count = count_rows(&filter).unwrap_or(0);
        if filter == self.rust().filter && count == self.rust().count {
            let mut rust = self.as_mut().rust_mut();
            rust.generation += 1;
            rust.pages.borrow_mut().refresh();
            return;
        }
        self.as_mut().begin_reset_model();
        {
            let mut rust = self.as_mut().rust_mut();
            rust.filter = filter;
            rust.generation += 1;
            rust.pages.borrow_mut().reset(count);
        }
        self.as_mut().set_count(count);
        self.as_mut().end_reset_model();
    }
}

struct Fetched {
    rows: Vec<Row>,
    /// `{"running_balances": …, "day_balances": …}` of the page, "" without balances
    balances: String,
}

/// `filter` with its period narrowed to `from..=to` (never widened).
fn narrowed(filter: &str, from: Option<&str>, to: Option<&str>) -> String {
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(filter) else {
        return filter.to_string();
    };
    if let Some(f) = from {
        let own = v["date_from"].as_str().unwrap_or("").to_string();
        v["date_from"] = serde_json::json!(own.as_str().max(f));
    }
    if let Some(t) = to {
        let own = v["date_to"].as_str().unwrap_or("").to_string();
        v["date_to"] = serde_json::json!(if own.is_empty() {
            t
        } else {
            own.as_str().min(t)
        });
    }
    v.to_string()
}

fn parse_filter(filter: &str, offset: i32, limit: i32) -> Option<girocrab_core::BookingFilter> {
    let mut v: serde_json::Value = serde_json::from_str(filter).ok()?;
    v["offset"] = serde_json::json!(offset);
    v["limit"] = serde_json::json!(limit);
    serde_json::from_value(v).ok()
}

fn count_rows(filter: &str) -> Option<i32> {
    let vault = crate::dispatch::shown_vault()?;
    let f = parse_filter(filter, 0, 0)?;
    vault.count_transactions(f).ok().map(|n| n as i32)
}

fn fetch(filter: &str, page: i32) -> Result<Fetched, String> {
    let vault = crate::dispatch::shown_vault().ok_or("locked")?;
    let f = parse_filter(filter, page * PAGE, PAGE).ok_or("filter")?;
    let p = vault.list_transactions(f).map_err(|e| e.to_string())?;
    let rows = p
        .transactions
        .iter()
        .map(|t| Row {
            id: t.id,
            json: serde_json::to_string(t).unwrap_or_default(),
            date: t.booking_date.clone(),
            cents: t.amount_cents,
        })
        .collect();
    let v = serde_json::to_value(&p).unwrap_or_default();
    let has = |k: &str| v[k].as_array().is_some_and(|a| !a.is_empty());
    let balances = if has("running_balances") || has("day_balances") {
        serde_json::json!({ "running_balances": v["running_balances"], "day_balances": v["day_balances"] })
            .to_string()
    } else {
        String::new()
    };
    Ok(Fetched { rows, balances })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(first_id: i64, dates: &[(&str, i64)]) -> Vec<Row> {
        dates
            .iter()
            .enumerate()
            .map(|(i, (d, c))| Row {
                id: first_id + i as i64,
                json: String::new(),
                date: d.to_string(),
                cents: *c,
            })
            .collect()
    }

    fn page_of(n: usize, date: &str) -> Vec<Row> {
        rows(0, &vec![(date, 1); n])
    }

    #[test]
    fn want_queues_the_pages_in_view_nearest_first_then_one_beyond_each_end() {
        let mut p = Pages::default();
        p.reset(10_000);
        // rows 450..=749: pages 4..=7, middle 5; then 3 and 8
        let started = p.want(450, 749);
        assert_eq!(started, vec![5, 4]);
        assert_eq!(p.queue, VecDeque::from(vec![6, 7, 3, 8]));
    }

    #[test]
    fn a_newer_view_drops_the_pages_still_waiting_for_an_older_one() {
        let mut p = Pages::default();
        p.reset(10_000);
        p.want(0, 20);
        // the first view's pages are on their way; the user moved far on
        let started = p.want(9_000, 9_020);
        assert!(started.is_empty(), "two fetches already running");
        assert_eq!(p.queue.front(), Some(&90));
        assert!(
            !p.queue.contains(&1),
            "nothing of the old view left: {:?}",
            p.queue
        );
        // the old answers start the new view's pages
        assert_eq!(p.arrived(0, Some(page_of(100, "2026-01-01"))), vec![90]);
    }

    #[test]
    fn loaded_pages_are_not_fetched_again_and_the_cache_keeps_its_bound() {
        let mut p = Pages::default();
        p.reset(100_000);
        for page in 0..(MAX_PAGES as i32 + 5) {
            p.pending.insert(page);
            p.arrived(page, Some(page_of(100, "2026-01-01")));
        }
        assert_eq!(p.pages.len(), MAX_PAGES);
        assert!(
            !p.pages.contains_key(&0),
            "the least recently wanted page went first"
        );
        let last = MAX_PAGES as i32 + 4;
        assert!(
            p.want(last * PAGE, last * PAGE + 10)
                .iter()
                .all(|&x| x != last)
        );
    }

    #[test]
    fn a_failed_page_is_asked_for_again() {
        let mut p = Pages::default();
        p.reset(1_000);
        p.want(0, 10);
        p.arrived(0, None);
        assert!(!p.pages.contains_key(&0));
        assert!(p.want(0, 10).contains(&0));
    }

    #[test]
    fn day_bounds_and_sums_reach_across_pages() {
        let mut p = Pages::default();
        p.reset(200);
        let mut a = page_of(98, "2026-03-03");
        a.extend(rows(98, &[("2026-03-02", -500), ("2026-03-02", -250)]));
        let mut b = rows(100, &[("2026-03-02", -100), ("2026-03-01", 1000)]);
        b.extend(rows(102, &vec![("2026-02-28", 1); 98]));
        p.pages.insert(0, a);
        // page 1 not loaded yet: the day of rows 98/99 seems to end at the page
        assert!(p.day_start(98) && !p.day_end(98));
        assert!(!p.day_end(99), "unknown until the next page is there");
        assert_eq!(p.day_sum(99), -750);
        p.pages.insert(1, b);
        assert!(!p.day_end(99) && p.day_end(100));
        assert!(!p.day_start(100) && p.day_start(101));
        assert_eq!(p.day_sum(98), -850);
        assert_eq!(p.day_sum(100), -850);
        assert!(p.day_start(0) && p.day_end(199));
    }

    #[test]
    fn a_refresh_keeps_the_rows_and_fetches_them_again_in_view() {
        let mut p = Pages::default();
        p.reset(300);
        p.pages.insert(0, page_of(100, "2026-01-01"));
        p.refresh();
        assert!(p.row(5).is_some(), "still shown");
        assert!(p.want(0, 10).contains(&0), "fetched again");
    }

    #[test]
    fn rows_are_found_by_id_only_where_loaded() {
        let mut p = Pages::default();
        p.reset(1_000);
        p.pages.insert(3, rows(7_000, &[("2026-01-01", 1); 100]));
        assert_eq!(p.row_of(7_042), Some(342));
        assert_eq!(p.row_of(1), None);
        assert!(p.row(-1).is_none() && p.row(42).is_none());
    }

    #[test]
    fn narrowing_never_widens_the_filters_own_period() {
        let f = r#"{"date_from":"2024-01-01","date_to":"2024-12-31","search":null}"#;
        let v: serde_json::Value =
            serde_json::from_str(&narrowed(f, Some("2023-05-01"), Some("2025-01-01"))).unwrap();
        assert_eq!(
            (v["date_from"].as_str(), v["date_to"].as_str()),
            (Some("2024-01-01"), Some("2024-12-31"))
        );
        let v: serde_json::Value = serde_json::from_str(&narrowed(
            r#"{"date_from":null,"date_to":null}"#,
            Some("2024-06-15"),
            Some("2024-06-15"),
        ))
        .unwrap();
        assert_eq!(
            (v["date_from"].as_str(), v["date_to"].as_str()),
            (Some("2024-06-15"), Some("2024-06-15"))
        );
    }
}
