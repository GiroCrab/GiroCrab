//! GiroCrab for Linux – Qt6/QML front end on the GiroCrab Rust core.
//!
//! The QML views mirror the SwiftUI views of `GiroCrabApp/Sources/GiroCrabUI`
//! file by file (RootView.swift → Main.qml, SidebarView.swift → SidebarView.qml, …).

mod announcements;
mod app_log;
mod banking_policy;
mod booking_list;
mod bridge;
mod bug_report;
mod dispatch;
mod i18n;
mod initials;
mod local_api;
mod ocr;
mod payment_link;
mod qr_scan;
mod refunds;
mod search_terms;
mod sessions;
mod vault_key;
mod web_login;

use std::ffi::CString;
use std::os::raw::{c_char, c_int};
use std::os::unix::ffi::OsStrExt;

use cxx_qt_lib::{QQmlApplicationEngine, QQuickStyle, QString, QUrl};

unsafe extern "C" {
    fn girocrab_prepare_qt();
    fn girocrab_create_app(argc: c_int, argv: *mut *mut c_char, version: *const c_char);
    fn girocrab_set_settings_dir(path: *const c_char);
    fn girocrab_exec_app() -> c_int;
    fn girocrab_destroy_app();
    fn _exit(code: c_int) -> !;
}

/// Throw-away directory for QSettings during a demo run, created with mode 0700 and removed on exit.
fn create_demo_settings_dir() -> Result<std::path::PathBuf, std::io::Error> {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute() && p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    create_private_dir(
        &base,
        &format!("girocrab-demo-settings-{}", std::process::id()),
    )
}

/// Creates a new directory with mode 0700 in `base`. The temp dir is shared and the name can be
/// guessed, so a path that already exists (also a symlink) is never used: the next name is tried.
fn create_private_dir(
    base: &std::path::Path,
    name: &str,
) -> Result<std::path::PathBuf, std::io::Error> {
    use std::os::unix::fs::DirBuilderExt;
    let mut taken = None;
    for n in 0..100 {
        let dir = base.join(format!("{name}-{n}"));
        match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => taken = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(taken.unwrap_or_else(|| std::io::ErrorKind::AlreadyExists.into()))
}

fn main() {
    // `girocrab girocrab://transfer?…` (desktop file, %u): a running instance takes the
    // link and comes to the front; this process ends before it touches anything.
    if let Some(link) = std::env::args_os()
        .skip(1)
        .filter_map(|a| a.into_string().ok())
        .find(|a| payment_link::handles(a))
        && payment_link::forward(&link)
    {
        return;
    }
    // SAFETY: plain Qt setters, called once before the application object exists.
    unsafe { girocrab_prepare_qt() };
    // Demo runs keep QSettings in a throw-away folder so `~/.config/GiroCrab/GiroCrab.conf`
    // is never modified (issue #4371). Set before QApplication exists so no QSettings can ever
    // see the real config directory; fail closed rather than falling back to `~/.config`.
    let demo_settings_dir = if vault_key::demo_seed_requested() {
        let dir = match create_demo_settings_dir() {
            Ok(dir) => dir,
            Err(e) => {
                // Terminal only and before the language is known: English like in `ocr.rs`.
                eprintln!("GiroCrab: cannot create the settings folder for the demo run: {e}");
                std::process::exit(1);
            }
        };
        let Ok(c) = CString::new(dir.as_os_str().as_bytes()) else {
            let _ = std::fs::remove_dir_all(&dir);
            eprintln!("GiroCrab: invalid path of the settings folder for the demo run");
            std::process::exit(1);
        };
        // SAFETY: `QSettings::setPath` is static and called before any QApplication or QSettings exists.
        unsafe { girocrab_set_settings_dir(c.as_ptr()) };
        Some(dir)
    } else {
        None
    };
    // Decrypted QuickLook copies a crash or force quit may have left behind.
    dispatch::remove_quicklook_files();
    // QApplication (created in C++, cpp/prepare.cpp): the print dialog needs
    // Qt Widgets. argv stays alive for the whole process, as Qt requires.
    let argv: &mut Vec<*mut c_char> = Box::leak(Box::new(
        // args_os: a non-UTF-8 argument (e.g. a file name) must not panic
        std::env::args_os()
            .filter_map(|a| CString::new(a.as_bytes()).ok())
            .map(CString::into_raw)
            .chain(std::iter::once(std::ptr::null_mut()))
            .collect(),
    ));
    let argc = (argv.len() - 1) as c_int;
    let version = CString::new(env!("GIROCRAB_VERSION")).unwrap_or_default();
    // SAFETY: argv is leaked (valid for the program's lifetime) and null-terminated.
    unsafe { girocrab_create_app(argc, argv.as_mut_ptr(), version.as_ptr()) };
    // Settings › Allgemein › Sprache: translator, locale and core texts before any QML loads.
    i18n::setup();
    // Fusion follows the KDE/Plasma palette. Set after the QApplication exists:
    // the KDE platform theme it loads would otherwise pick org.kde.desktop, whose
    // native ToolButton background draws the label a second time.
    if std::env::var_os("QT_QUICK_CONTROLS_STYLE").is_none() {
        QQuickStyle::set_style(&QString::from("Fusion"));
    }
    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/GiroCrab/Main.qml"));
    }
    // SAFETY: the application object exists (created above).
    let code = unsafe { girocrab_exec_app() };
    // Einstellungen › Analyse (#136): the socket file goes before `_exit` (a file left by a
    // crash is replaced on the next start, see the core's lock file).
    local_api::stop();
    // girocrab://transfer links of later starts (src/payment_link.rs).
    payment_link::stop();
    // Normal quit: the decrypted QuickLook copies go too (start-up cleans up after a crash).
    dispatch::remove_quicklook_files();
    bug_report::clear_temp_dir();
    drop(engine);
    // SAFETY: the engine is dropped; nothing uses the application any more.
    unsafe { girocrab_destroy_app() };
    if let Some(dir) = demo_settings_dir {
        let _ = std::fs::remove_dir_all(dir);
    }
    // „App zurücksetzen“: QML `Settings` may have written values back while closing.
    if dispatch::app_was_reset()
        && let Err(e) = dispatch::remove_settings_file()
    {
        eprintln!("GiroCrab: {e}");
    }
    // "Neu starten" (Settings › Allgemein › Sprache): the settings are written, start anew.
    i18n::relaunch_if_requested();
    // A background load (Core.callAsync) may still be inside the core. `exit()` would run
    // the libraries' exit handlers under its feet (SQLCipher's codec, Qt's QML types): the
    // worker then crashed while decrypting a page, and writing the core dump made quitting
    // take seconds. Everything that must be saved is saved by now (QML `Settings` when the
    // engine went, the vault after every write), so end without exit handlers.
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    // SAFETY: `_exit` ends the process at once; nothing runs after it.
    unsafe { _exit(code) }
}

#[cfg(test)]
mod tests {
    use super::create_private_dir;
    use std::os::unix::fs::{MetadataExt, symlink};

    /// #4371: a directory or symlink placed under the expected name must not receive the
    /// settings of a demo run.
    #[test]
    fn private_dir_never_reuses_an_existing_path() {
        struct Workspace(std::path::PathBuf);
        impl Drop for Workspace {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        // also when an assertion fails or an earlier run left its folder behind
        let name = format!("girocrab-private-dir-{}", std::process::id());
        let workspace = Workspace(create_private_dir(&std::env::temp_dir(), &name).unwrap());
        let base = &workspace.0;
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::create_dir(base.join("demo-0")).unwrap();
        symlink(&elsewhere, base.join("demo-1")).unwrap();

        let dir = create_private_dir(base, "demo").unwrap();
        assert_eq!(dir, base.join("demo-2"));
        assert_eq!(
            std::fs::symlink_metadata(&dir).unwrap().mode() & 0o777,
            0o700
        );
    }
}
