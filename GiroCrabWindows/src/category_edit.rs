//! Category actions never discard a split implicitly. Keep ids, not UI indices, across the prompt.
use super::{MainWindow, State, Vault, is_current, privacy_on, reload, with_state};
use girocrab_core::CoreError;
use slint::ComponentHandle;
use std::sync::Arc;

/// `replace_splits_with_category` with what `category_replacement` returned.
type Replace = Box<dyn FnOnce(&Vault) -> Result<(), CoreError> + Send>;

pub(super) struct Pending {
    id: i64,
    generation: u64,
    marked: bool,
    /// Whether the booking is split; if not (any more), there is nothing to ask.
    split: bool,
    /// What goes with the split, for the question.
    lost: String,
    /// The answer „Aufteilung entfernen“: replaces only the split that was asked about (#4049).
    replace: Replace,
}

impl Pending {
    fn read(
        vault: &Vault,
        id: i64,
        category: Option<i64>,
        generation: u64,
        marked: bool,
    ) -> Result<Self, CoreError> {
        let r = vault.category_replacement(vec![id])?;
        Ok(Self {
            id,
            generation,
            marked,
            split: r.split_count > 0,
            lost: lost(r.notes, r.refunds, r.loans),
            replace: Box::new(move |v| v.replace_splits_with_category(r.targets, category)),
        })
    }

    /// Replaces the split; the status line for it. Refused when the split changed since `read`.
    fn apply(self, vault: &Vault) -> String {
        match (self.replace)(vault) {
            Ok(()) if self.split => "Aufteilung entfernt.".into(),
            Ok(()) => "1 zugeordnet.".into(),
            Err(e) => e.to_string(),
        }
    }

    fn still_selected(&self, st: &State) -> bool {
        self.generation == st.generation
            && if self.marked {
                st.marked.len() == 1 && st.marked.contains(&self.id)
            } else {
                st.selected_booking == Some(self.id)
            }
    }
}

/// What the parts carry besides their categories, as a sentence; empty when nothing.
fn lost(notes: bool, refunds: bool, loans: bool) -> String {
    let names: Vec<&str> = [
        (notes, "Notizen"),
        (refunds, "Erstattungszuordnungen"),
        (loans, "Darlehenszuordnungen"),
    ]
    .into_iter()
    .filter_map(|(goes, name)| goes.then_some(name))
    .collect();
    match names.split_last() {
        None => String::new(),
        Some((last, [])) => format!("Damit gehen auch verloren: {last}."),
        Some((last, rest)) => format!("Damit gehen auch verloren: {} und {last}.", rest.join(", ")),
    }
}

pub(super) struct Batch {
    pub ids: Vec<i64>,
    skipped: usize,
}

impl Batch {
    pub fn plan(rows: impl Iterator<Item = (i64, u32)>) -> Self {
        let mut batch = Self {
            ids: vec![],
            skipped: 0,
        };
        for (id, parts) in rows {
            if parts == 0 {
                batch.ids.push(id);
            } else {
                batch.skipped += 1;
            }
        }
        batch
    }

    pub fn notice(&self) -> String {
        match self.skipped {
            0 => String::new(),
            1 => " Eine Splitbuchung übersprungen.".into(),
            n => format!(" {n} Splitbuchungen übersprungen."),
        }
    }

    pub fn apply(&self, vault: &Vault, category: Option<i64>) -> Result<(), String> {
        for (done, &id) in self.ids.iter().enumerate() {
            vault.set_transaction_category(id, category).map_err(|e| {
                format!(
                    "{done} von {} zugeordnet. {e}{}",
                    self.ids.len(),
                    self.notice()
                )
            })?;
        }
        Ok(())
    }
}

pub(super) fn cancel(win: &MainWindow) {
    with_state(|st| st.pending_category = None);
    win.set_replace_category(Default::default());
    win.set_replace_lost(Default::default());
}

fn choose(win: &MainWindow, index: i32, marked: bool) {
    if privacy_on(win) || win.get_category_busy() || !win.get_replace_category().is_empty() {
        return;
    }
    let choice = with_state(|st| {
        let vault = st.vault.upgrade()?;
        let (category, label) = if index == 0 {
            (None, "Ohne Kategorie".to_string())
        } else {
            let cat = st
                .categories
                .get(usize::try_from(index).ok()?.checked_sub(1)?)?;
            (Some(cat.id), cat.path.clone())
        };
        let mut rows = st
            .rows
            .iter()
            .filter(|r| {
                if marked {
                    st.marked.contains(&r.id)
                } else {
                    st.selected_booking == Some(r.id)
                }
            })
            .map(|r| (r.id, r.split_count));
        let batch = Batch::plan(rows.clone());
        let split = if batch.ids.is_empty() && batch.skipped == 1 {
            Some((rows.next()?.0, st.generation))
        } else {
            None
        };
        Some((vault, category, label, batch, split))
    });
    let Some((vault, category, label, batch, split)) = choice else {
        return;
    };
    if let Some((id, generation)) = split {
        return ask(win, vault, label, move |v| {
            Pending::read(v, id, category, generation, marked)
        });
    }
    if batch.ids.is_empty() {
        win.set_sync_status(batch.notice().trim().into());
        return;
    }
    win.set_category_busy(true);
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let status = batch
            .apply(&vault, category)
            .map(|()| format!("{} zugeordnet.{}", batch.ids.len(), batch.notice()))
            .unwrap_or_else(|e| e);
        let _ = weak.upgrade_in_event_loop(move |win| {
            if is_current(&vault) {
                win.set_category_busy(false);
                win.set_sync_status(status.into());
                reload(&win, vault);
            }
        });
    });
}

/// Reads what a category would replace and asks before it does. Off the UI thread: the vault
/// may be busy, e.g. applying rules.
fn ask(
    win: &MainWindow,
    vault: Arc<Vault>,
    label: String,
    read: impl FnOnce(&Vault) -> Result<Pending, CoreError> + Send + 'static,
) {
    win.set_category_busy(true);
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let read = read(&vault);
        let _ = weak.upgrade_in_event_loop(move |win| {
            if !is_current(&vault) {
                return;
            }
            win.set_category_busy(false);
            if privacy_on(&win) {
                return;
            }
            match read {
                Ok(pending) if !with_state(|st| pending.still_selected(st)) => {
                    win.set_sync_status("Auswahl geändert. Bitte erneut wählen.".into());
                }
                Ok(pending) if pending.split => {
                    win.set_replace_lost(pending.lost.as_str().into());
                    with_state(|st| st.pending_category = Some(pending));
                    win.set_replace_category(label.into());
                }
                // the list still showed a split that is gone: nothing to ask, but still to check
                Ok(pending) => replace(&win, vault, pending),
                Err(e) => win.set_sync_status(e.to_string().into()),
            }
        });
    });
}

fn replace(win: &MainWindow, vault: Arc<Vault>, pending: Pending) {
    win.set_category_busy(true);
    let weak = win.as_weak();
    std::thread::spawn(move || {
        let status = pending.apply(&vault);
        let _ = weak.upgrade_in_event_loop(move |win| {
            if !is_current(&vault) {
                return;
            }
            win.set_category_busy(false);
            win.set_sync_status(status.into());
            reload(&win, vault);
        });
    });
}

pub(super) fn wire(win: &MainWindow) {
    let weak = win.as_weak();
    win.on_set_category(move |i| {
        if let Some(win) = weak.upgrade() {
            choose(&win, i, false);
        }
    });
    let weak = win.as_weak();
    win.on_batch_category(move |i| {
        if let Some(win) = weak.upgrade() {
            choose(&win, i, true);
        }
    });
    let weak = win.as_weak();
    win.on_replace_answer(move |yes| {
        let Some(win) = weak.upgrade() else { return };
        win.set_replace_category(Default::default());
        let request = with_state(|st| {
            let pending = st.pending_category.take()?;
            if !pending.still_selected(st) {
                return None;
            }
            Some((st.vault.upgrade()?, pending))
        });
        if !yes || privacy_on(&win) || win.get_category_busy() {
            return;
        }
        let Some((vault, pending)) = request else {
            win.set_sync_status("Auswahl geändert. Bitte erneut wählen.".into());
            return;
        };
        if !is_current(&vault) {
            return;
        }
        replace(&win, vault, pending);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use girocrab_core::models::TransactionSplitInput;

    #[test]
    fn changed_selection_or_reload_invalidates_confirmation() {
        let mut state = State {
            selected_booking: Some(5),
            ..Default::default()
        };
        let mut p = Pending {
            id: 5,
            generation: 0,
            marked: false,
            split: true,
            lost: String::new(),
            replace: Box::new(|_| Ok(())),
        };
        assert!(p.still_selected(&state));
        state.selected_booking = Some(6);
        assert!(!p.still_selected(&state));
        p.marked = true;
        state.marked.insert(5);
        assert!(p.still_selected(&state));
        state.marked.insert(6);
        assert!(!p.still_selected(&state));
        state.marked.remove(&6);
        state.generation += 1;
        assert!(!p.still_selected(&state));
    }

    #[test]
    fn mixed_batch_keeps_split_and_updates_both_neighbours() {
        let path = crate::test_tmp::path("category-batch.sqlite");
        let v = Vault::open(path.display().to_string(), vec![7; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let rows = v
            .list_transactions(Default::default())
            .unwrap()
            .transactions;
        let split = rows.iter().find(|r| r.split_count > 0).unwrap();
        let category = split.parts[0].category_id.unwrap();
        let mut plain = rows
            .iter()
            .filter(|r| r.split_count == 0 && r.category_id != Some(category));
        let a = plain.next().unwrap();
        let b = plain.next().unwrap();
        let batch = Batch::plan([a, split, b].into_iter().map(|r| (r.id, r.split_count)));
        assert_eq!(batch.ids, [a.id, b.id]);
        assert_eq!(batch.skipped, 1);
        batch.apply(&v, Some(category)).unwrap();
        let changed = v.list_bookings_by_ids(batch.ids.clone()).unwrap();
        assert_eq!(changed.len(), 2);
        assert!(changed.iter().all(|r| r.category_id == Some(category)));
        batch.apply(&v, None).unwrap();
        assert_eq!(
            v.list_bookings_by_ids(vec![split.id]).unwrap()[0].parts,
            split.parts
        );
    }

    #[test]
    fn the_answer_replaces_only_the_split_that_was_asked_about() {
        let path = crate::test_tmp::path("category-replace.sqlite");
        let v = Vault::open(path.display().to_string(), vec![7; 32]).unwrap();
        v.seed_demo_data().unwrap();
        let rows = v
            .list_transactions(Default::default())
            .unwrap()
            .transactions;
        let split = rows.iter().find(|r| r.split_count > 0).unwrap();
        let category = split.parts[0].category_id;
        let stored = || v.list_bookings_by_ids(vec![split.id]).unwrap().remove(0);
        let ask = |category| Pending::read(&v, split.id, category, 0, false).unwrap();
        let save = |note: &str| {
            let parts = split.parts.iter().map(|p| TransactionSplitInput {
                uuid: Some(p.uuid.clone()),
                category_id: p.category_id,
                amount_cents: p.amount_cents,
                note: note.into(),
            });
            v.set_transaction_splits(split.id, parts.collect()).unwrap();
        };

        save("");
        let asked = ask(category);
        assert!(asked.split);
        assert!(!asked.lost.contains("Notizen"), "{}", asked.lost);
        save("Geschenk");
        let changed = stored().parts;
        let status = asked.apply(&v);
        assert!(status.contains("inzwischen geändert"), "{status}");
        assert_eq!(stored().parts, changed);

        // a refused category keeps the split, too
        assert_ne!(ask(Some(-1)).apply(&v), "Aufteilung entfernt.");
        assert_eq!(stored().parts, changed);

        let asked = ask(category);
        assert!(asked.lost.contains("Notizen"), "{}", asked.lost);
        assert_eq!(asked.apply(&v), "Aufteilung entfernt.");
        assert!(stored().parts.is_empty());
        assert_eq!(stored().category_id, category);

        // no split any more: no question
        let plain = ask(None);
        assert!(!plain.split);
        assert_eq!(plain.lost, "");
        assert_eq!(plain.apply(&v), "1 zugeordnet.");
        assert_eq!(stored().category_id, None);
    }

    #[test]
    fn the_question_names_everything_that_goes() {
        assert_eq!(lost(false, false, false), "");
        assert_eq!(
            lost(false, false, true),
            "Damit gehen auch verloren: Darlehenszuordnungen."
        );
        assert_eq!(
            lost(true, true, true),
            "Damit gehen auch verloren: Notizen, Erstattungszuordnungen und Darlehenszuordnungen."
        );
    }
}
