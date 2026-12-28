//! A transfer can finish while its vault is locked. Keep the result in memory
//! until acknowledged, independent of the status line and of any later job.

use super::{MainWindow, Vault};
use std::{cell::RefCell, fs::File, io, sync::Arc};
use zeroize::Zeroizing;

pub(super) enum Origin {
    // Holding the file prevents its ID being recycled. Keep neither the unlocked
    // vault nor its key. A replacement at the same path must not see the notice.
    File { id: (u64, u64), _handle: File },
    Demo,
}

impl Origin {
    fn open(vault: &Vault) -> io::Result<Self> {
        #[cfg(windows)]
        let (file, id) = {
            use std::os::windows::fs::OpenOptionsExt;
            // Metadata only. Share access with SQLite, including rename/delete.
            let file = File::options().access_mode(0).open(vault.path())?;
            let info = winapi_util::file::information(&file)?;
            (file, (info.volume_serial_number(), info.file_index()))
        };
        #[cfg(unix)]
        let (file, id) = {
            use std::os::unix::fs::MetadataExt;
            let file = File::open(vault.path())?;
            let info = file.metadata()?;
            (file, (info.dev(), info.ino()))
        };
        if id.1 == 0 {
            return Err(io::Error::other("missing file identity"));
        }
        Ok(Self::File { id, _handle: file })
    }

    fn matches(&self, active: &Self) -> bool {
        match (self, active) {
            (Self::File { id, .. }, Self::File { id: other, .. }) => id == other,
            // A demo vault is recreated on every open.
            _ => std::ptr::eq(self, active),
        }
    }
}

#[derive(Default)]
struct Notices {
    active: Option<Arc<Origin>>,
    pending: Vec<(Arc<Origin>, Zeroizing<String>)>,
}

thread_local! {
    static NOTICES: RefCell<Notices> = RefCell::default();
}

impl Notices {
    fn visible(&self) -> impl Iterator<Item = usize> + '_ {
        self.pending
            .iter()
            .enumerate()
            .filter_map(|(i, (origin, _))| origin.matches(self.active.as_deref()?).then_some(i))
    }

    fn refresh(&self, win: &MainWindow) {
        // A later completion must not replace a warning being read.
        let mut visible = self.visible();
        let mut text = visible.next().map_or_else(slint::SharedString::new, |i| {
            self.pending[i].1.as_str().into()
        });
        if visible.next().is_some() {
            text.push_str("\nWeitere Rückmeldungen warten.");
        }
        win.set_transfer_notice(text);
    }
}

pub(super) fn select(win: &MainWindow, vault: Option<&Vault>) {
    NOTICES.with_borrow_mut(|n| {
        n.pending
            .retain(|(source, _)| !matches!(**source, Origin::Demo));
        n.active = vault
            .and_then(|v| {
                if win.get_demo_active() {
                    Some(Origin::Demo)
                } else {
                    Origin::open(v).ok()
                }
            })
            .map(Arc::new);
        n.refresh(win);
    });
}

pub(super) fn origin() -> Option<Arc<Origin>> {
    NOTICES.with_borrow(|n| n.active.clone())
}

pub(super) fn deliver(win: &MainWindow, source: Arc<Origin>, message: String) {
    NOTICES.with_borrow_mut(|n| {
        let here = n
            .active
            .as_deref()
            .is_some_and(|active| source.matches(active));
        if !here && matches!(*source, Origin::Demo) {
            return;
        }
        n.pending.push((source, Zeroizing::new(message)));
        if here {
            n.refresh(win);
        }
    });
}

pub(super) fn acknowledge(win: &MainWindow) {
    if super::privacy_on(win) {
        return;
    }
    NOTICES.with_borrow_mut(|n| {
        let first = n.visible().next();
        if let Some(i) = first {
            n.pending.remove(i);
            n.refresh(win);
        }
    });
}
