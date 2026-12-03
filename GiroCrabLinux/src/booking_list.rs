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
        /// Rows of the list (read-only for QML: only the model changes it, with the row signals).
        #[qproperty(i32, count, READ, NOTIFY)]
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
        #[cxx_name = "beginInsertRows"]
        fn begin_insert_rows(
            self: Pin<&mut BookingListModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );

        #[inherit]
        #[cxx_name = "endInsertRows"]
        fn end_insert_rows(self: Pin<&mut BookingListModel>);

        #[inherit]
        #[cxx_name = "beginRemoveRows"]
        fn begin_remove_rows(
            self: Pin<&mut BookingListModel>,
            parent: &QModelIndex,
            first: i32,
            last: i32,
        );

        #[inherit]
        #[cxx_name = "endRemoveRows"]
        fn end_remove_rows(self: Pin<&mut BookingListModel>);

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

        /// The ids from booking `anchor` to booking `focus` (JSON array, list order) that
        /// `requestRange` asked for; empty when one of them is no longer in the list.
        #[qsignal]
        #[cxx_name = "rangeReady"]
        fn range_ready(
            self: Pin<&mut BookingListModel>,
            anchor: i64,
            focus: i64,
            ids_json: QString,
        );

        /// The answer to `checkMembers`: `{"checked": [ids], "present": [ids]}` – of the checked
        /// bookings, those still in the list.
        #[qsignal]
        #[cxx_name = "membersChecked"]
        fn members_checked(self: Pin<&mut BookingListModel>, result_json: QString);

        /// The answer to `requestBookings`: `{"failed": bool, "bookings": [booking objects]}`;
        /// `failed`: a day could not be read (its bookings are missing, not gone).
        #[qsignal]
        #[cxx_name = "bookingsReady"]
        fn bookings_ready(self: Pin<&mut BookingListModel>, bookings_json: QString);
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

        /// `row` is loaded and current: not from before a refresh (an edit or a sync may have
        /// moved the rows since). A selection is made only from current rows.
        #[qinvokable]
        #[cxx_name = "freshAt"]
        fn fresh_at(self: &BookingListModel, row: i32) -> bool;

        /// The booking date of `row`, "" while its page is not loaded.
        #[qinvokable]
        #[cxx_name = "dateAt"]
        fn date_at(self: &BookingListModel, row: i32) -> QString;

        /// Row of the first booking on `date` (YYYY-MM-DD) or before it; -2 before every booking
        /// (the oldest day: `rowForDate(dateAt(count - 1))` once that row is loaded), -1 when the
        /// vault could not count.
        #[qinvokable]
        #[cxx_name = "rowForDate"]
        fn row_for_date(self: &BookingListModel, date: &QString) -> i32;

        /// The booking `id` was loaded under the current filter (its row may be evicted since).
        #[qinvokable]
        fn knows(self: &BookingListModel, id: i64) -> bool;

        /// Loads the ids between two bookings off the GUI thread, also where no page is loaded
        /// (Umschalt-Klick); their places are looked up in the current list by id (a page from
        /// before a refresh may show them a row off). The answer comes as `rangeReady`.
        #[qinvokable]
        #[cxx_name = "requestRange"]
        fn request_range(self: &BookingListModel, anchor: i64, focus: i64);

        /// Checks off the GUI thread which of the bookings `ids_json` (JSON array) the list still
        /// holds, e.g. after an edit; bookings never loaded under this filter are left out. The
        /// answer comes as `membersChecked`.
        #[qinvokable]
        #[cxx_name = "checkMembers"]
        fn check_members(self: &BookingListModel, ids_json: &QString);

        /// Reads the bookings `ids_json` (JSON array) off the GUI thread, also where no page is
        /// loaded: a multiple selection beyond the loaded rows (sums, category, tags). One read per
        /// booking date; bookings of unknown date or no longer in the list are left out, a day
        /// that cannot be read is reported. The answer comes as `bookingsReady`.
        #[qinvokable]
        #[cxx_name = "requestBookings"]
        fn request_bookings(self: &BookingListModel, ids_json: &QString);

        /// The booking `booking_json` (just edited, it leaves the filter) stays at `row` until
        /// `clearLinger`: the rows around it are fetched past it (the „Neu“ status filter keeps a
        /// checked booking in place until the selection moves, like the first page does).
        #[qinvokable]
        #[cxx_name = "setLinger"]
        fn set_linger(self: Pin<&mut BookingListModel>, row: i32, booking_json: &QString);

        /// The lingering row leaves the list.
        #[qinvokable]
        #[cxx_name = "clearLinger"]
        fn clear_linger(self: Pin<&mut BookingListModel>);
    }

    impl cxx_qt::Threading for BookingListModel {}
}

use core::pin::Pin;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{
    QByteArray, QHash, QHashPair_i32_QByteArray, QList, QModelIndex, QString, QVariant,
};
use girocrab_core::Vault;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

/// Rows per page: about two screens.
const PAGE: i32 = 100;
/// Pages kept, the least recently wanted ones go first.
const MAX_PAGES: usize = 40;
/// Pages fetched at the same time (the core serves one vault call at a time anyway).
const IN_FLIGHT: usize = 2;
/// Attempts of a page in view that failed to load (a short pause before each further one).
const MAX_ATTEMPTS: u32 = 3;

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
    /// loads on their way, also those of an older filter or before a refresh: the bound of
    /// `IN_FLIGHT` holds across both
    running: usize,
    /// the pages of the last view (with the page beyond each end): a failed one is tried again
    wanted: HashSet<i32>,
    /// failed attempts per page
    failures: HashMap<i32, u32>,
    /// booking date of every booking loaded under this filter (membership checks, `knows`)
    dates: HashMap<i64, String>,
    /// the rows of the last view: fetched again after a refresh
    view: Option<(i32, i32)>,
    /// a booking that left the filter but stays at its row (`set_linger`)
    linger: Option<(i32, Row)>,
}

/// What `Pages::arrived` asks of the model.
#[derive(Debug, Default, PartialEq)]
struct Arrived {
    /// pages to fetch now
    next: Vec<i32>,
    /// pages dropped from the cache: their rows are placeholders again
    evicted: Vec<i32>,
    /// rows the page held before (a shorter replacement leaves its tail to be told)
    replaced: i32,
    /// rows the page holds now (with a lingering booking, also when the core sent none)
    installed: i32,
}

impl Pages {
    /// A new list (another filter or vault); the loads still running keep their slots.
    fn reset(&mut self, count: i32) {
        *self = Pages {
            count,
            running: self.running,
            ..Pages::default()
        };
    }

    /// The same list after an edit: the pages stay on screen until fetched again.
    fn refresh(&mut self) {
        self.pending.clear();
        self.queue.clear();
        self.failures.clear();
        self.stale = self.pages.keys().copied().collect();
    }

    /// The same list with another number of rows (an edit or a sync added or removed some):
    /// refreshed, pages past the new end dropped.
    fn resize(&mut self, count: i32) {
        self.count = count;
        let last_page = (count - 1).max(-1) / PAGE;
        self.pages.retain(|&p, _| p <= last_page && count > 0);
        self.lru.retain(|&p| p <= last_page && count > 0);
        // the last page keeps only the rows still in the list (its valid start)
        if let Some(rows) = self.pages.get_mut(&last_page) {
            rows.truncate((count - last_page * PAGE).max(0) as usize);
        }
        if self.linger.as_ref().is_some_and(|(r, _)| *r >= count) {
            self.linger = None;
        }
        self.refresh();
    }

    /// The pages of the last view to fetch again (after `refresh`).
    fn rewant(&mut self) -> Vec<i32> {
        match self.view {
            Some((a, b)) => self.want(a, b),
            None => Vec::new(),
        }
    }

    /// The core rows behind `page`: `(offset, limit, row of the lingering booking in it)`.
    /// Past the lingering row every page starts one core row earlier.
    fn core_range(&self, page: i32) -> (i32, i32, Option<usize>) {
        let start = page * PAGE;
        match &self.linger {
            Some((r, _)) if *r < start => (start - 1, PAGE, None),
            Some((r, _)) if *r < start + PAGE => (start, PAGE - 1, Some((r - start) as usize)),
            _ => (start, PAGE, None),
        }
    }

    fn set_linger(&mut self, row: i32, booking: Row) {
        if (0..self.count).contains(&row) {
            self.linger = Some((row, booking));
        }
    }

    /// Drops the lingering row (the list is one row shorter); returns its row and the pages
    /// dropped from the cache. The page it sat in loses it (its last row is missing until fetched
    /// again); the pages after it held their rows one core row earlier, so they would show every
    /// row one place off: they go and are placeholders until fetched again.
    fn clear_linger(&mut self) -> Option<(i32, Vec<i32>)> {
        let (row, booking) = self.linger.take()?;
        let page = row / PAGE;
        if let Some(rows) = self.pages.get_mut(&page)
            && rows
                .get((row - page * PAGE) as usize)
                .is_some_and(|r| r.id == booking.id)
        {
            rows.remove((row - page * PAGE) as usize);
        }
        let dropped: Vec<i32> = self.pages.keys().copied().filter(|&p| p > page).collect();
        for p in &dropped {
            self.pages.remove(p);
        }
        self.lru.retain(|p| !dropped.contains(p));
        self.count -= 1;
        self.refresh();
        Some((row, dropped))
    }

    /// Loaded and not from before a refresh.
    fn fresh(&self, row: i32) -> bool {
        self.row(row).is_some() && !self.stale.contains(&(row / PAGE))
    }

    /// The list row of the first booking on or before a day, from the core rows after it
    /// (`above`): that core row moves one down when the lingering booking stands before it (its
    /// slot, not its date: a refresh can put newer core rows behind it). The lingering booking
    /// itself counts when it is on or before the day and stands earlier.
    fn row_for_rank(&self, above: i32, day: &str) -> i32 {
        match &self.linger {
            Some((row, b)) => {
                let core = if *row <= above { above + 1 } else { above };
                if b.date.as_str() <= day {
                    core.min(*row)
                } else {
                    core
                }
            }
            None => above,
        }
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
        self.view = Some((first, last));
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
        self.wanted = wanted.iter().copied().collect();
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
        while self.running < IN_FLIGHT {
            let Some(p) = self.queue.pop_front() else {
                break;
            };
            self.pending.insert(p);
            self.running += 1;
            out.push(p);
        }
        out
    }

    /// A load ended, whatever its filter: its slot is free.
    fn done(&mut self) {
        self.running = self.running.saturating_sub(1);
    }

    /// A page of the current filter came back (`None`: the fetch failed; a page still in view
    /// is tried again up to `MAX_ATTEMPTS` times, otherwise once it is wanted again).
    fn arrived(&mut self, page: i32, rows: Option<Vec<Row>>) -> Arrived {
        self.pending.remove(&page);
        let mut evicted = Vec::new();
        let (mut replaced, mut installed) = (0, 0);
        match rows {
            Some(mut rows) => {
                self.failures.remove(&page);
                self.stale.remove(&page);
                for r in &rows {
                    self.dates.insert(r.id, r.date.clone());
                }
                if let (_, _, Some(at)) = self.core_range(page)
                    && let Some((_, booking)) = &self.linger
                {
                    rows.insert(at.min(rows.len()), booking.clone());
                }
                replaced = self.pages.get(&page).map_or(0, |r| r.len() as i32);
                installed = rows.len() as i32;
                self.pages.insert(page, rows);
                self.touch(page);
                while self.lru.len() > MAX_PAGES {
                    if let Some(old) = self.lru.pop_front() {
                        self.pages.remove(&old);
                        self.stale.remove(&old);
                        evicted.push(old);
                    }
                }
            }
            None => {
                let n = self.failures.entry(page).or_insert(0);
                *n += 1;
                if *n < MAX_ATTEMPTS && self.wanted.contains(&page) && !self.queue.contains(&page) {
                    self.queue.push_front(page);
                }
            }
        }
        Arrived {
            next: self.next(),
            evicted,
            replaced,
            installed,
        }
    }

    /// Failed attempts of `page` so far (the pause before the next one grows with them, up to
    /// `MAX_ATTEMPTS`: a page asked for again and again never holds a slot for long).
    fn attempts(&self, page: i32) -> u32 {
        self.failures
            .get(&page)
            .copied()
            .unwrap_or(0)
            .min(MAX_ATTEMPTS)
    }

    /// Rows whose roles change when `page` (`n` rows) arrives or leaves: its own rows and the
    /// rest of the day reaching in from either neighbour (day start / end, day sum, header).
    fn changed_rows(&self, page: i32, n: i32) -> (i32, i32) {
        let (start, end) = (page * PAGE, (page * PAGE + n - 1).min(self.count - 1));
        let mut first = (start - 1).max(0);
        while first > 0 && self.same_day(first - 1, first) {
            first -= 1;
        }
        let mut last = (end + 1).min(self.count - 1);
        while last < self.count - 1 && self.same_day(last, last + 1) {
            last += 1;
        }
        (first, last)
    }

    /// First row of the day `row` belongs to, as far as the loaded rows tell.
    fn day_run_start(&self, row: i32) -> i32 {
        let mut first = row;
        while first > 0 && self.same_day(first - 1, first) {
            first -= 1;
        }
        first
    }

    fn same_day(&self, a: i32, b: i32) -> bool {
        matches!((self.row(a), self.row(b)), (Some(x), Some(y)) if x.date == y.date)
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

    fn knows(&self, id: i64) -> bool {
        self.dates.contains_key(&id)
    }

    /// The bookings of known date, by day (one read per day instead of the whole list).
    fn by_day(&self, ids: &[i64]) -> HashMap<String, Vec<i64>> {
        let mut out: HashMap<String, Vec<i64>> = HashMap::new();
        for id in ids {
            if let Some(d) = self.dates.get(id) {
                out.entry(d.clone()).or_default().push(*id);
            }
        }
        out
    }

    /// The row of booking `id` among the cached pages: a current page first; a page from
    /// before a refresh (the booking may stand in two of them for a moment) only after that.
    fn row_of(&self, id: i64) -> Option<i32> {
        let find = |current: bool| {
            self.pages.iter().find_map(|(p, rows)| {
                if self.stale.contains(p) == current {
                    return None;
                }
                rows.iter()
                    .position(|r| r.id == id)
                    .map(|i| p * PAGE + i as i32)
            })
        };
        find(true).or_else(|| find(false))
    }
}

#[derive(Default)]
pub struct BookingListRust {
    count: i32,
    filter: String,
    /// the list revision: every new filter and every refresh (an edit) counts up; answers of
    /// an older one are dropped
    generation: u64,
    /// the vault the rows come from (`vault_id`): another one starts a new list
    vault: usize,
    /// the latest `setFilter`: its count runs off the GUI thread, an older answer is dropped
    filter_request: u64,
    pages: RefCell<Pages>,
}

/// Identity of a vault (its `Arc`), 0 when locked.
fn vault_id(v: &Option<Arc<Vault>>) -> usize {
    v.as_ref().map_or(0, |v| Arc::as_ptr(v) as usize)
}

impl qobject::BookingListModel {
    /// Bookings are leaves: a valid parent has no rows (QAbstractListModel::hasChildren).
    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            0
        } else {
            self.rust().count
        }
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

    /// Fetches `pages` on worker threads, from the vault on screen now; each answer comes back
    /// through `page_arrived`.
    fn fetch(&self, pages: Vec<i32>) {
        let vault = crate::dispatch::shown_vault();
        for page in pages {
            let (filter, generation) = (self.rust().filter.clone(), self.rust().generation);
            let pages = self.rust().pages.borrow();
            let pause = 400 * u64::from(pages.attempts(page));
            let (offset, limit, _) = pages.core_range(page);
            drop(pages);
            let (vault, from) = (vault.clone(), vault_id(&vault));
            let thread = self.qt_thread();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(pause));
                let fetched = match &vault {
                    Some(v) => fetch(v, &filter, offset, limit),
                    None => Err("locked".into()),
                };
                let _ =
                    thread.queue(move |model| model.page_arrived(generation, from, page, fetched));
            });
        }
    }

    fn page_arrived(
        mut self: Pin<&mut Self>,
        generation: u64,
        vault: usize,
        page: i32,
        fetched: Result<Fetched, String>,
    ) {
        self.rust().pages.borrow_mut().done();
        let shown = vault_id(&crate::dispatch::shown_vault());
        if generation != self.rust().generation || vault != shown || vault != self.rust().vault {
            // an answer for an older list or another vault: only its slot counts
            let next = self.rust().pages.borrow_mut().next();
            self.fetch(next);
            return;
        }
        let (rows, balances) = match fetched {
            Ok(f) => (Some(f.rows), f.balances),
            Err(_) => (None, String::new()),
        };
        let arrived = self.rust().pages.borrow_mut().arrived(page, rows);
        let n = arrived.installed;
        self.fetch(arrived.next);
        if !balances.is_empty() {
            self.as_mut().balances(QString::from(&balances));
        }
        let mut changed: Vec<(i32, i32)> = arrived
            .evicted
            .iter()
            .map(|&p| self.rust().pages.borrow().changed_rows(p, PAGE))
            .collect();
        // a shorter replacement: its old tail is told too
        let told = n.max(arrived.replaced);
        if told > 0 {
            changed.push(self.rust().pages.borrow().changed_rows(page, told));
        }
        let root = QModelIndex::default();
        for (first, last) in changed {
            let (tl, br) = (self.index(first, 0, &root), self.index(last, 0, &root));
            self.as_mut()
                .data_changed(&tl, &br, &QList::<i32>::default());
        }
        if n > 0 {
            self.as_mut().page_loaded();
        }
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

    fn fresh_at(&self, row: i32) -> bool {
        self.rust().pages.borrow().fresh(row)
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
        // the rows above it: the bookings from the next day on, in one count (one vault state,
        // a sync in between cannot make two counts disagree); no booking is loaded
        let Some(above) =
            next_day(&day).and_then(|next| count_rows(&narrowed(filter, Some(&next), None)))
        else {
            return -1;
        };
        // the list row: one further when the lingering booking stands before it
        let row = self.rust().pages.borrow().row_for_rank(above, &day);
        if count > 0 && row >= count {
            return -2;
        }
        row.clamp(0, (count - 1).max(0))
    }

    fn knows(&self, id: i64) -> bool {
        self.rust().pages.borrow().knows(id)
    }

    fn request_range(&self, anchor: i64, focus: i64) {
        let (filter, generation) = (self.rust().filter.clone(), self.rust().generation);
        let (dates, linger) = {
            let pages = self.rust().pages.borrow();
            let date = |id: i64| pages.dates.get(&id).cloned();
            (
                (date(anchor), date(focus)),
                pages
                    .linger
                    .as_ref()
                    .map(|(r, b)| (*r, b.id, b.date.clone())),
            )
        };
        let vault = crate::dispatch::shown_vault();
        let from = vault_id(&vault);
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let found = match (&vault, dates) {
                (Some(v), (Some(da), Some(df))) => {
                    range_between(v, &filter, (anchor, &da), (focus, &df), linger.as_ref())
                }
                _ => Vec::new(),
            };
            let _ = thread.queue(move |mut model| {
                let shown = vault_id(&crate::dispatch::shown_vault());
                if model.rust().generation != generation
                    || from != shown
                    || from != model.rust().vault
                {
                    return;
                }
                let ids: Vec<i64> = {
                    let mut pages = model.rust().pages.borrow_mut();
                    for (id, date) in &found {
                        pages.dates.insert(*id, date.clone());
                    }
                    found.iter().map(|(id, _)| *id).collect()
                };
                let json = serde_json::to_string(&ids).unwrap_or_default();
                model
                    .as_mut()
                    .range_ready(anchor, focus, QString::from(&json));
            });
        });
    }

    fn request_bookings(&self, ids_json: &QString) {
        let ids: Vec<i64> = serde_json::from_str(&ids_json.to_string()).unwrap_or_default();
        let by_day = self.rust().pages.borrow().by_day(&ids);
        let (filter, generation) = (self.rust().filter.clone(), self.rust().generation);
        let vault = crate::dispatch::shown_vault();
        let from = vault_id(&vault);
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let mut found: Vec<String> = Vec::new();
            let mut failed = false;
            for (day, ids) in by_day {
                let Some(Ok(on_day)) = vault
                    .as_ref()
                    .map(|v| fetch(v, &narrowed(&filter, Some(&day), Some(&day)), 0, 0))
                else {
                    // not "no longer in the list": the selection must not count as read
                    failed = true;
                    continue;
                };
                let wanted: HashSet<i64> = ids.into_iter().collect();
                found.extend(
                    on_day
                        .rows
                        .into_iter()
                        .filter(|r| wanted.contains(&r.id))
                        .map(|r| r.json),
                );
            }
            let json = format!(r#"{{"failed":{failed},"bookings":[{}]}}"#, found.join(","));
            let _ = thread.queue(move |mut model| {
                let shown = vault_id(&crate::dispatch::shown_vault());
                if model.rust().generation == generation
                    && from == shown
                    && from == model.rust().vault
                {
                    model.as_mut().bookings_ready(QString::from(&json));
                }
            });
        });
    }

    fn check_members(&self, ids_json: &QString) {
        let ids: Vec<i64> = serde_json::from_str(&ids_json.to_string()).unwrap_or_default();
        // by day: one small query per booking date instead of the whole list
        let by_day = self.rust().pages.borrow().by_day(&ids);
        let (filter, generation) = (self.rust().filter.clone(), self.rust().generation);
        let vault = crate::dispatch::shown_vault();
        let from = vault_id(&vault);
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let Some(v) = vault.as_ref() else { return };
            let m = members_in(v, &filter, by_day);
            let json =
                serde_json::json!({ "checked": m.checked, "present": m.present }).to_string();
            let _ = thread.queue(move |mut model| {
                // only for the list revision and vault it read (a newer check follows every edit)
                let shown = vault_id(&crate::dispatch::shown_vault());
                if model.rust().generation == generation
                    && from == shown
                    && from == model.rust().vault
                {
                    // an edit moved them to another day: later reads by day look there
                    {
                        let mut pages = model.rust().pages.borrow_mut();
                        for (id, date) in m.moved {
                            pages.dates.insert(id, date);
                        }
                    }
                    model.as_mut().members_checked(QString::from(&json));
                }
            });
        });
    }

    /// Counts the rows off the GUI thread (a search over a long history takes a while), then
    /// applies the filter; answers asked for before are dropped at once (a new list revision).
    fn set_filter(mut self: Pin<&mut Self>, filter_json: &QString) {
        let filter = filter_json.to_string();
        let shown = crate::dispatch::shown_vault();
        let vault = vault_id(&shown);
        let request = {
            let mut rust = self.as_mut().rust_mut();
            rust.generation += 1;
            rust.filter_request += 1;
            rust.filter_request
        };
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let counted = shown.as_ref().and_then(|v| count_rows_in(v, &filter));
            let _ = thread.queue(move |model| {
                // a newer filter, or another vault in front: that call applies its own count
                if model.rust().filter_request != request
                    || vault != vault_id(&crate::dispatch::shown_vault())
                {
                    return;
                }
                model.apply_filter(filter, vault, counted);
            });
        });
    }

    fn apply_filter(mut self: Pin<&mut Self>, filter: String, vault: usize, counted: Option<i32>) {
        let same = filter == self.rust().filter && vault == self.rust().vault && vault != 0;
        if same {
            // an edit or a sync: the rows stay on screen and are fetched again; a changed
            // number of rows is added or taken at the end, the view does not jump. A failed
            // count keeps the list as it is.
            // a lingering booking keeps its extra row only while that row is still in the list
            let count = match counted {
                None => self.rust().count,
                Some(c) => {
                    let mut pages = self.rust().pages.borrow_mut();
                    if pages.linger.as_ref().is_some_and(|(r, _)| *r > c) {
                        pages.linger = None;
                    }
                    c + i32::from(pages.linger.is_some())
                }
            };
            // the list revision went up in `set_filter` already: a check asked for right after
            // it (the selection an edit moved out) belongs to this revision
            self.as_mut().resize(count);
            let start = self.rust().pages.borrow_mut().rewant();
            self.fetch(start);
            return;
        }
        // a failed count keeps the list that is shown (the next reload counts again); only rows
        // of another vault never stay
        let count = match counted {
            Some(c) => c,
            None if vault == self.rust().vault => return,
            None => 0,
        };
        // a new filter, or the same one of another vault: a new list
        self.as_mut().begin_reset_model();
        {
            let mut rust = self.as_mut().rust_mut();
            rust.filter = filter;
            rust.vault = vault;
            rust.generation += 1;
            rust.pages.borrow_mut().reset(count);
        }
        self.as_mut().put_count(count);
        self.as_mut().end_reset_model();
    }

    /// Writes `count` and tells bindings (silent for an unchanged value).
    fn put_count(mut self: Pin<&mut Self>, count: i32) {
        if self.rust().count != count {
            self.as_mut().rust_mut().count = count;
            self.as_mut().count_changed();
        }
    }

    /// The same list with `count` rows: added or taken at the end, the rest refreshed.
    fn resize(mut self: Pin<&mut Self>, count: i32) {
        let old = self.rust().count;
        let root = QModelIndex::default();
        if count > old {
            self.as_mut().begin_insert_rows(&root, old, count - 1);
        } else if count < old {
            self.as_mut().begin_remove_rows(&root, count, old - 1);
        }
        self.rust().pages.borrow_mut().resize(count);
        self.as_mut().put_count(count);
        if count > old {
            self.as_mut().end_insert_rows();
        } else if count < old {
            self.as_mut().end_remove_rows();
        }
    }

    fn set_linger(self: Pin<&mut Self>, row: i32, booking_json: &QString) {
        let json = booking_json.to_string();
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&json) else {
            return;
        };
        let (Some(id), Some(date)) = (v["id"].as_i64(), v["booking_date"].as_str()) else {
            return;
        };
        // a split booking under a category or a scope: the parts that belong there (#1662)
        let cents = v["shown_cents"]
            .as_i64()
            .or(v["amount_cents"].as_i64())
            .unwrap_or(0);
        let booking = Row {
            id,
            date: date.to_string(),
            cents,
            json,
        };
        self.rust().pages.borrow_mut().set_linger(row, booking);
    }

    fn clear_linger(mut self: Pin<&mut Self>) {
        let Some(row) = self.rust().pages.borrow().linger.as_ref().map(|(r, _)| *r) else {
            return;
        };
        let root = QModelIndex::default();
        self.as_mut().begin_remove_rows(&root, row, row);
        let dropped = self
            .rust()
            .pages
            .borrow_mut()
            .clear_linger()
            .map_or(Vec::new(), |(_, d)| d);
        let count = self.rust().pages.borrow().count;
        self.as_mut().rust_mut().generation += 1;
        self.as_mut().put_count(count);
        self.as_mut().end_remove_rows();
        // the rows from the lingering one on are placeholders until fetched again, and the day
        // before it lost a booking (day end, day sum, header) – also when it was the last row
        if count > 0 {
            let first = self.rust().pages.borrow().day_run_start((row - 1).max(0));
            let last = dropped
                .iter()
                .map(|p| (p + 1) * PAGE - 1)
                .max()
                .unwrap_or(row)
                .max((row / PAGE + 1) * PAGE - 1);
            let (tl, br) = (
                self.index(first.min(count - 1), 0, &root),
                self.index(last.min(count - 1), 0, &root),
            );
            self.as_mut()
                .data_changed(&tl, &br, &QList::<i32>::default());
        }
        let start = self.rust().pages.borrow_mut().rewant();
        self.fetch(start);
    }
}

struct Fetched {
    rows: Vec<Row>,
    /// `{"running_balances": …, "day_balances": …}` of the page, "" without balances
    balances: String,
}

/// `filter` with its period narrowed to `from..=to` (never widened).
/// The day after an ISO day (`2024-02-28` → `2024-02-29`); None for anything else.
fn next_day(day: &str) -> Option<String> {
    let mut parts = day.splitn(3, '-').map(|p| p.parse::<u32>().ok());
    let (y, m, d) = (parts.next()??, parts.next()??, parts.next()??);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if d == 0 || d > days {
        return None;
    }
    let (y, m, d) = if d < days {
        (y, m, d + 1)
    } else if m < 12 {
        (y, m + 1, 1)
    } else {
        (y + 1, 1, 1)
    };
    Some(format!("{y:04}-{m:02}-{d:02}"))
}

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

/// The list filter for exactly the rows `offset..offset + limit` (`whole_days` of the list
/// would add the rest of the last day: rows of the next page, or ids beyond a range).
fn parse_filter(filter: &str, offset: i32, limit: i32) -> Option<girocrab_core::BookingFilter> {
    let mut v: serde_json::Value = serde_json::from_str(filter).ok()?;
    v["offset"] = serde_json::json!(offset);
    v["limit"] = serde_json::json!(limit);
    v["whole_days"] = serde_json::json!(false);
    serde_json::from_value(v).ok()
}

/// Place of booking `id` (dated `date`) in the core list: the bookings after its day plus its
/// place within the day (newest first, as the list sorts). None when it is not in the list.
fn core_rank(vault: &Vault, filter: &str, id: i64, date: &str) -> Option<i32> {
    let after = count_rows_in(vault, &narrowed(filter, Some(&next_day(date)?), None))?;
    let day = fetch_ids(vault, &narrowed(filter, Some(date), Some(date)), 0, 0).ok()?;
    day.iter()
        .position(|(x, _)| *x == id)
        .map(|i| after + i as i32)
}

/// The ids and dates from `a` to `b` in list order, looked up by id; a lingering booking
/// (`(row, id, date)`, not in the core list) goes in at its row. Empty when an end is missing.
fn range_between(
    vault: &Vault,
    filter: &str,
    a: (i64, &str),
    b: (i64, &str),
    linger: Option<&(i32, i64, String)>,
) -> Vec<(i64, String)> {
    let rank = |(id, date): (i64, &str)| match linger {
        // the lingering booking stands between core rows row - 1 and row
        Some((row, lid, _)) if *lid == id => Some(*row),
        _ => core_rank(vault, filter, id, date),
    };
    let (Some(ra), Some(rb)) = (rank(a), rank(b)) else {
        return Vec::new();
    };
    let ends_linger = |id: i64| linger.is_some_and(|(_, l, _)| *l == id);
    let (lo, hi) = (ra.min(rb), ra.max(rb));
    // the lingering booking stands before the core row of the same rank: it is the later end
    // only when its rank is higher, so either order of the same two ends gives the same range
    let place = |id: i64, r: i32| 2 * r - i32::from(ends_linger(id));
    let later = if place(a.0, ra) > place(b.0, rb) {
        a.0
    } else {
        b.0
    };
    // a lingering end counts as the slot before core row `row`: the core rows end one earlier
    let hi_core = if ends_linger(later) { hi - 1 } else { hi };
    // a failed read is no range (never a part of it, e.g. the lingering booking alone)
    let mut out = if hi_core >= lo {
        match fetch_ids(vault, filter, lo, hi_core - lo + 1) {
            Ok(rows) => rows,
            Err(_) => return Vec::new(),
        }
    } else {
        Vec::new()
    };
    // inside: after core row `row - 1` and up to core row `hi`, or one of the ends itself
    if let Some((row, id, date)) = linger
        && (ends_linger(a.0) || ends_linger(b.0) || (lo < *row && *row <= hi))
    {
        out.insert(((row - lo) as usize).min(out.len()), (*id, date.clone()));
    }
    out
}

/// The answer of `checkMembers`: of the checked bookings, those still in the list, and the
/// bookings an edit moved to another day (their new date).
#[derive(Debug, Default, PartialEq)]
struct Members {
    checked: Vec<i64>,
    present: Vec<i64>,
    moved: Vec<(i64, String)>,
}

/// Which of the bookings (by their last known day) the list still holds: one read per day; a
/// booking missing on its day is looked up by id (an edit may have changed its date) and checked
/// on its new day. A day that cannot be read leaves its bookings out (unknown, so kept).
fn members_in(vault: &Vault, filter: &str, by_day: HashMap<String, Vec<i64>>) -> Members {
    let mut out = Members::default();
    let mut days: HashMap<String, Option<HashSet<i64>>> = HashMap::new();
    let mut day_ids = |day: &str| -> Option<HashSet<i64>> {
        days.entry(day.to_string())
            .or_insert_with(|| {
                fetch_ids(vault, &narrowed(filter, Some(day), Some(day)), 0, 0)
                    .ok()
                    .map(|r| r.into_iter().map(|(id, _)| id).collect())
            })
            .clone()
    };
    for (day, ids) in by_day {
        let Some(on_day) = day_ids(&day) else {
            continue;
        };
        for id in ids {
            if on_day.contains(&id) {
                out.checked.push(id);
                out.present.push(id);
                continue;
            }
            match vault.booking_date(id) {
                // deleted
                Ok(None) => out.checked.push(id),
                Ok(Some(d)) if d == day => out.checked.push(id),
                Ok(Some(d)) => {
                    let Some(there) = day_ids(&d) else { continue };
                    out.checked.push(id);
                    if there.contains(&id) {
                        out.present.push(id);
                    }
                    out.moved.push((id, d));
                }
                Err(_) => {}
            }
        }
    }
    out
}

fn count_rows_in(vault: &Vault, filter: &str) -> Option<i32> {
    let f = parse_filter(filter, 0, 0)?;
    vault.count_transactions(f).ok().map(|n| n as i32)
}

/// Ids and dates of rows `offset..offset + limit` (limit 0: all).
fn fetch_ids(
    vault: &Vault,
    filter: &str,
    offset: i32,
    limit: i32,
) -> Result<Vec<(i64, String)>, String> {
    let f = parse_filter(filter, offset, limit).ok_or("filter")?;
    let p = vault.list_transactions(f).map_err(|e| e.to_string())?;
    Ok(p.transactions
        .into_iter()
        .map(|t| (t.id, t.booking_date))
        .collect())
}

fn count_rows(filter: &str) -> Option<i32> {
    let vault = crate::dispatch::shown_vault()?;
    let f = parse_filter(filter, 0, 0)?;
    vault.count_transactions(f).ok().map(|n| n as i32)
}

fn fetch(vault: &Vault, filter: &str, offset: i32, limit: i32) -> Result<Fetched, String> {
    let f = parse_filter(filter, offset, limit).ok_or("filter")?;
    let p = vault.list_transactions(f).map_err(|e| e.to_string())?;
    let rows = p
        .transactions
        .iter()
        .map(|t| Row {
            id: t.id,
            json: serde_json::to_string(t).unwrap_or_default(),
            date: t.booking_date.clone(),
            // a split booking under a category or a scope: the parts that belong there (#1662)
            cents: t.shown_cents.unwrap_or(t.amount_cents),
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
        p.done();
        assert_eq!(
            p.arrived(0, Some(page_of(100, "2026-01-01"))).next,
            vec![90]
        );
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
    fn a_failed_page_in_view_is_tried_again_a_few_times_then_when_wanted_again() {
        let mut p = Pages::default();
        p.reset(1_000);
        assert_eq!(p.want(0, 10), vec![0, 1]);
        for attempt in 1..MAX_ATTEMPTS {
            p.done();
            assert_eq!(p.arrived(0, None).next, vec![0], "attempt {attempt}");
            assert_eq!(p.attempts(0), attempt);
        }
        p.done();
        assert!(p.arrived(0, None).next.is_empty(), "no endless retries");
        assert!(!p.pages.contains_key(&0));
        p.done();
        assert!(
            p.want(0, 10).contains(&0),
            "asked for again when the view moves"
        );
    }

    #[test]
    fn a_failed_page_out_of_view_waits_until_it_is_wanted() {
        let mut p = Pages::default();
        p.reset(10_000);
        p.want(0, 10);
        p.want(5_000, 5_010);
        p.done();
        let a = p.arrived(0, None);
        assert!(!a.next.contains(&0) && !p.queue.contains(&0));
    }

    #[test]
    fn at_most_two_loads_run_also_across_a_refresh_or_a_new_filter() {
        let mut p = Pages::default();
        p.reset(1_000);
        assert_eq!(p.want(0, 10).len(), IN_FLIGHT);
        p.refresh();
        assert!(p.want(0, 10).is_empty(), "the earlier loads still run");
        p.reset(2_000);
        assert!(p.want(0, 10).is_empty());
        p.done();
        assert_eq!(p.next().len(), 1, "a slot freed by an old load");
    }

    #[test]
    fn an_evicted_page_is_reported() {
        let mut p = Pages::default();
        p.reset(100_000);
        let mut evicted = Vec::new();
        for page in 0..(MAX_PAGES as i32 + 2) {
            evicted.extend(p.arrived(page, Some(page_of(100, "2026-01-01"))).evicted);
        }
        assert_eq!(evicted, vec![0, 1]);
    }

    #[test]
    fn the_changed_rows_reach_the_neighbours_day() {
        let mut p = Pages::default();
        p.reset(300);
        // rows 97..=99 and 100..=101 are one day; 199/200 too
        let mut a = page_of(97, "2026-03-04");
        a.extend(rows(97, &[("2026-03-03", 1); 3]));
        let mut b = rows(100, &[("2026-03-03", 1); 2]);
        b.extend(rows(102, &vec![("2026-03-02", 1); 98]));
        let c = rows(200, &[("2026-03-02", 1); 100]);
        p.pages.insert(0, a);
        p.pages.insert(1, b);
        p.pages.insert(2, c);
        // the header of row 97 shows the day sum that page 1 changes
        assert_eq!(p.changed_rows(1, 100), (97, 299));
        assert_eq!(p.changed_rows(0, 100), (0, 101));
        p.pages.remove(&2);
        assert_eq!(
            p.changed_rows(1, 100),
            (97, 200),
            "unknown beyond: the next row only"
        );
    }

    #[test]
    fn loaded_bookings_stay_known_until_the_filter_changes() {
        let mut p = Pages::default();
        p.reset(1_000);
        p.arrived(0, Some(rows(500, &[("2026-01-01", 1); 100])));
        for page in 1..=(MAX_PAGES as i32) {
            p.arrived(page, Some(page_of(100, "2026-01-01")));
        }
        assert!(p.row_of(510).is_none(), "evicted");
        assert!(p.knows(510));
        p.refresh();
        assert!(p.knows(510));
        p.reset(1_000);
        assert!(!p.knows(510));
    }

    #[test]
    fn a_lingering_booking_stays_at_its_row_and_the_pages_after_it_start_a_row_earlier() {
        let mut p = Pages::default();
        p.reset(300);
        let gone = rows(9_999, &[("2026-03-01", -500)]).remove(0);
        p.set_linger(150, gone.clone());
        assert_eq!(p.core_range(0), (0, PAGE, None));
        assert_eq!(p.core_range(1), (100, PAGE - 1, Some(50)));
        assert_eq!(p.core_range(2), (199, PAGE, None));
        // page 1 from the core has 99 rows: the lingering booking goes back to row 150
        p.arrived(1, Some(rows(1_000, &vec![("2026-03-01", 1); 99])));
        assert_eq!(p.row_of(9_999), Some(150));
        assert_eq!(p.row(151).map(|r| r.id), Some(1_050));
        // the selection moved on: the row leaves, the list is one shorter and fetched again
        p.arrived(2, Some(rows(2_000, &vec![("2026-03-01", 1); 100])));
        assert_eq!(
            p.clear_linger(),
            Some((150, vec![2])),
            "page 2 held its rows a core row early"
        );
        assert_eq!(p.count, 299);
        assert_eq!(p.row(150).map(|r| r.id), Some(1_050));
        assert!(p.stale.contains(&1));
        assert!(p.row(200).is_none(), "a placeholder until fetched again");
        assert_eq!(p.core_range(2), (200, PAGE, None));
        assert_eq!(p.clear_linger(), None);
    }

    #[test]
    fn a_shorter_list_keeps_no_row_past_its_new_end() {
        let mut p = Pages::default();
        p.reset(250);
        p.pages.insert(2, rows(200, &vec![("2026-01-01", 1); 50]));
        p.dates.insert(249, "2026-01-01".into());
        p.resize(230);
        assert_eq!(
            p.pages[&2].len(),
            30,
            "rows 200..230 stay, the rest is gone"
        );
        assert!(p.row(229).is_some());
        assert!(p.row(230).is_none() && p.row_of(249).is_none());
        assert!(p.knows(249), "the dates stay for membership checks");
    }

    #[test]
    fn a_current_page_wins_over_a_stale_one_for_the_same_booking() {
        let mut p = Pages::default();
        p.reset(300);
        // booking 150 was at row 150 (page 1, stale), an edit moved it to row 99 (page 0, current)
        p.pages.insert(1, rows(100, &vec![("2026-01-01", 1); 100]));
        p.refresh();
        let mut first = rows(0, &vec![("2026-01-02", 1); 100]);
        first[99].id = 150;
        p.pages.insert(0, first);
        p.stale.remove(&0);
        assert_eq!(p.row_of(150), Some(99));
        // only in a stale page: that row still counts for display
        assert_eq!(p.row_of(160), Some(160));
    }

    #[test]
    fn the_day_jump_counts_a_lingering_booking_after_the_day() {
        let mut p = Pages::default();
        p.reset(10);
        assert_eq!(p.row_for_rank(5, "2026-03-01"), 5);
        p.set_linger(5, rows(99, &[("2026-03-02", 1)]).remove(0));
        // the day jump: L (row 5) lies after 2026-03-01, so that day starts one row further;
        // on 2026-03-02 L itself is the first booking
        assert_eq!(p.row_for_rank(5, "2026-03-01"), 6);
        assert_eq!(p.row_for_rank(5, "2026-03-02"), 5);
        // a refresh put two newer core rows behind L: core rank 7 is display row 8, L comes first
        assert_eq!(p.row_for_rank(7, "2026-03-01"), 8);
        assert_eq!(p.row_for_rank(7, "2026-03-02"), 5);
        // L further down than the day's first core row: that row keeps its place
        assert_eq!(p.row_for_rank(3, "2026-03-02"), 3);
    }

    #[test]
    fn a_page_of_only_the_lingering_booking_is_installed() {
        let mut p = Pages::default();
        p.reset(101);
        p.set_linger(100, rows(99, &[("2026-03-02", 1)]).remove(0));
        let a = p.arrived(1, Some(Vec::new()));
        assert_eq!(a.installed, 1);
        assert_eq!(p.row(100).map(|r| r.id), Some(99));
    }

    #[test]
    fn rows_from_before_a_refresh_are_not_fresh() {
        let mut p = Pages::default();
        p.reset(300);
        p.arrived(0, Some(page_of(100, "2026-01-01")));
        assert!(p.fresh(5));
        p.refresh();
        assert!(
            p.row(5).is_some() && !p.fresh(5),
            "shown, but not for a selection"
        );
        p.arrived(0, Some(page_of(100, "2026-01-01")));
        assert!(p.fresh(5));
        assert!(!p.fresh(150));
    }

    #[test]
    fn a_new_row_count_keeps_the_list_and_fetches_the_last_view_again() {
        let mut p = Pages::default();
        p.reset(500);
        for page in 0..5 {
            p.arrived(page, Some(page_of(100, "2026-01-01")));
        }
        p.want(420, 440);
        p.resize(350);
        assert!(!p.pages.contains_key(&4), "past the new end");
        assert!(p.row(10).is_some(), "still shown until fetched again");
        assert_eq!(
            p.rewant(),
            vec![3, 2],
            "the last view (clamped), then the page before"
        );
    }

    #[test]
    fn a_shorter_replacement_reports_the_length_it_had() {
        let mut p = Pages::default();
        p.reset(1_000);
        p.arrived(2, Some(page_of(100, "2026-01-01")));
        p.refresh();
        assert_eq!(p.arrived(2, Some(page_of(90, "2026-01-01"))).replaced, 100);
    }

    #[test]
    fn the_pause_before_a_retry_stays_short() {
        let mut p = Pages::default();
        p.reset(1_000);
        for _ in 0..50 {
            p.arrived(0, None);
        }
        assert_eq!(p.attempts(0), MAX_ATTEMPTS);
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
    fn a_page_asks_for_exactly_its_rows() {
        let list = r#"{"account_ids":[],"category_id":null,"include_subcategories":true,
            "uncategorized_only":false,"search":null,"date_from":null,"date_to":null,"limit":300,
            "offset":0,"scope":"All","merchant_key":null,"direction":"All","checked":null,
            "whole_days":true,"amount_min_cents":null,"amount_max_cents":null,"with_balances":true}"#;
        let f = parse_filter(list, 4_200, PAGE).expect("the list filter parses");
        assert_eq!(
            (f.offset, f.limit, f.whole_days),
            (4_200, PAGE as u32, false)
        );
        assert!(f.with_balances, "the rest stays as the list asks");
    }

    /// requestRange: the bookings between two ids in list order, also with a lingering booking
    /// between them, at its row – from a real (demo) vault, as the core sorts.
    #[test]
    fn a_range_between_two_bookings_is_read_by_id() {
        let path =
            std::env::temp_dir().join(format!("girocrab-range-{}.girocrab", std::process::id()));
        let v = Vault::open(path.display().to_string(), vec![7; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let list = r#"{"account_ids":[],"category_id":null,"include_subcategories":true,
            "uncategorized_only":false,"search":null,"date_from":null,"date_to":null,"limit":0,
            "offset":0,"scope":"All","merchant_key":null,"direction":"All","checked":null,
            "whole_days":true,"amount_min_cents":null,"amount_max_cents":null,"with_balances":false}"#;
        let all = fetch_ids(&v, list, 0, 0).unwrap();
        assert!(all.len() > 40, "the demo has enough bookings");
        let end = |i: usize| (all[i].0, all[i].1.as_str());
        let ids = |r: Vec<(i64, String)>| r.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
        let want: Vec<i64> = all[3..=30].iter().map(|(id, _)| *id).collect();
        assert_eq!(ids(range_between(&v, list, end(3), end(30), None)), want);
        assert_eq!(
            ids(range_between(&v, list, end(30), end(3), None)),
            want,
            "either order"
        );
        // a booking lingering at row 10: rows before it as in the core, after it one further
        let l = (10, 999_999_999i64, all[10].1.clone());
        let mut with = all[3..10].iter().map(|(id, _)| *id).collect::<Vec<_>>();
        with.push(l.1);
        with.extend(all[10..=29].iter().map(|(id, _)| *id));
        assert_eq!(
            ids(range_between(&v, list, end(3), end(29), Some(&l))),
            with
        );
        let up_to_it = ids(range_between(&v, list, end(3), (l.1, &l.2), Some(&l)));
        assert_eq!(up_to_it.last(), Some(&l.1));
        assert_eq!(up_to_it.len(), 8, "rows 3..=9 and the lingering one");
        // the core booking right after it (core row 10): both, in list order, from either end
        let pair = vec![l.1, all[10].0];
        assert_eq!(
            ids(range_between(&v, list, (l.1, &l.2), end(10), Some(&l))),
            pair
        );
        assert_eq!(
            ids(range_between(&v, list, end(10), (l.1, &l.2), Some(&l))),
            pair
        );
        assert_eq!(
            ids(range_between(&v, list, (l.1, &l.2), (l.1, &l.2), Some(&l))),
            vec![l.1],
            "the lingering booking alone"
        );
        // outside the range it stays out
        assert!(!ids(range_between(&v, list, end(12), end(20), Some(&l))).contains(&l.1));
        // a booking that is not in the list: no range
        assert!(range_between(&v, list, end(3), (-1, all[5].1.as_str()), None).is_empty());
        drop(v);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_next_day_crosses_months_years_and_leap_days() {
        assert_eq!(next_day("2024-02-28").as_deref(), Some("2024-02-29"));
        assert_eq!(next_day("2024-02-29").as_deref(), Some("2024-03-01"));
        assert_eq!(next_day("2023-02-28").as_deref(), Some("2023-03-01"));
        assert_eq!(next_day("1900-02-28").as_deref(), Some("1900-03-01"));
        assert_eq!(next_day("2000-02-28").as_deref(), Some("2000-02-29"));
        assert_eq!(next_day("2026-04-30").as_deref(), Some("2026-05-01"));
        assert_eq!(next_day("2026-12-31").as_deref(), Some("2027-01-01"));
        assert_eq!(next_day("2026-06-15").as_deref(), Some("2026-06-16"));
        assert_eq!(next_day("2026-02-30"), None);
        assert_eq!(next_day("kein Datum"), None);
    }

    #[test]
    fn a_booking_moved_to_another_day_is_still_a_member() {
        let path =
            std::env::temp_dir().join(format!("girocrab-members-{}.girocrab", std::process::id()));
        let v = Vault::open(path.display().to_string(), vec![7; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let list = r#"{"account_ids":[],"category_id":null,"include_subcategories":true,
            "uncategorized_only":false,"search":null,"date_from":null,"date_to":null,"limit":0,
            "offset":0,"scope":"All","merchant_key":null,"direction":"All","checked":null,
            "whole_days":false}"#;
        let all = fetch_ids(&v, list, 0, 0).unwrap();
        let (a, b) = (
            all[0].clone(),
            all.iter().find(|(_, d)| *d != all[0].1).unwrap().clone(),
        );
        // `b` is remembered on `a`'s day (as if an edit had changed its date since)
        let mut by_day = HashMap::new();
        by_day.insert(a.1.clone(), vec![a.0, b.0, -1]);
        let m = members_in(&v, list, by_day);
        assert!(
            m.present.contains(&a.0) && m.present.contains(&b.0),
            "{m:?}"
        );
        assert_eq!(m.moved, vec![(b.0, b.1.clone())]);
        assert!(
            m.checked.contains(&-1) && !m.present.contains(&-1),
            "a deleted booking leaves"
        );
        drop(v);
        let _ = std::fs::remove_file(&path);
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
