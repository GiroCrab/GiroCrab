//! Category actions never discard a split implicitly. Keep ids, not UI indices, across the prompt.
use super::{MainWindow, State, Vault, is_current, privacy_on, reload, with_state};
use slint::ComponentHandle;

pub(super) struct Pending {
    id: i64,
    category: Option<i64>,
    generation: u64,
    marked: bool,
}

impl Pending {
    fn still_selected(&self, st: &State) -> bool {
        self.generation == st.generation
            && if self.marked {
                st.marked.len() == 1 && st.marked.contains(&self.id)
            } else {
                st.selected_booking == Some(self.id)
            }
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
        if batch.ids.is_empty() && batch.skipped == 1 {
            st.pending_category = Some(Pending {
                id: rows.next()?.0,
                category,
                generation: st.generation,
                marked,
            });
            win.set_replace_category(label.into());
            return None;
        }
        Some((vault, category, batch))
    });
    let Some((vault, category, batch)) = choice else {
        return;
    };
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
        win.set_category_busy(true);
        let weak = win.as_weak();
        std::thread::spawn(move || {
            let result = vault.replace_split_with_category(pending.id, pending.category);
            let _ = weak.upgrade_in_event_loop(move |win| {
                if !is_current(&vault) {
                    return;
                }
                win.set_category_busy(false);
                match result {
                    Ok(()) => win.set_sync_status("Aufteilung entfernt.".into()),
                    Err(e) => win.set_sync_status(e.to_string().into()),
                }
                reload(&win, vault);
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_selection_or_reload_invalidates_confirmation() {
        let mut state = State {
            selected_booking: Some(5),
            ..Default::default()
        };
        let mut p = Pending {
            id: 5,
            category: None,
            generation: 0,
            marked: false,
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
        assert!(v.replace_split_with_category(split.id, Some(-1)).is_err());
        assert_eq!(
            v.list_bookings_by_ids(vec![split.id]).unwrap()[0].parts,
            split.parts
        );
        v.replace_split_with_category(split.id, Some(category))
            .unwrap();
        let after = v
            .list_bookings_by_ids(vec![split.id])
            .unwrap()
            .pop()
            .unwrap();
        assert!(after.parts.is_empty());
        assert_eq!(after.category_id, Some(category));
    }
}
