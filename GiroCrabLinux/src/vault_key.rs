//! VaultKeyManager.swift for Linux: the SQLCipher master key lives in the
//! Secret Service (KWallet / GNOME Keyring) instead of the Apple Keychain.
//! Unlocking the keyring (the wallet password prompt) takes the place of
//! Touch ID / Face ID.

use base64::Engine as _;
use girocrab_core::app_log::AppLogCause;
use keyring::{Entry, Error as KeyringError};

const SERVICE: &str = "de.girocrab.vault";
const ACCOUNT: &str = "sqlcipher-master-key";

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| ["1", "true", "yes"].contains(&v.to_lowercase().as_str()))
}

/// CLI switches that start a demo run (`AppModel.qml` `optionDemoSeed`, `LaunchOptions.swift`):
/// `--demo-seed`, `--demo-sync`, or `--screenshot` / `--demo-sheet` / `--demo-settings` with a
/// non-empty value.
pub(crate) fn demo_seed_in_args<S: AsRef<std::ffi::OsStr>>(args: &[S]) -> bool {
    args.iter().enumerate().any(|(i, a)| {
        let a = a.as_ref();
        a == "--demo-seed"
            || a == "--demo-sync"
            || ((a == "--screenshot" || a == "--demo-sheet" || a == "--demo-settings")
                && args.get(i + 1).is_some_and(|v| !v.as_ref().is_empty()))
    })
}

#[cfg(test)]
static TEST_ARGS: std::sync::Mutex<Option<Vec<std::ffi::OsString>>> = std::sync::Mutex::new(None);

/// Replaces the process arguments read by [`demo_seed_requested`] for one test (under `SERIAL`).
#[cfg(test)]
pub fn set_test_args(args: Option<&[&str]>) {
    *TEST_ARGS.lock().unwrap_or_else(|e| e.into_inner()) =
        args.map(|a| a.iter().map(std::ffi::OsString::from).collect());
}

fn demo_seed_from_args() -> bool {
    #[cfg(test)]
    {
        let args = TEST_ARGS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| std::env::args_os().skip(1).collect());
        demo_seed_in_args(&args)
    }
    #[cfg(not(test))]
    {
        static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *CACHED.get_or_init(|| {
            let args: Vec<_> = std::env::args_os().skip(1).collect();
            demo_seed_in_args(&args)
        })
    }
}

/// Developer switch (`GIROCRAB_NO_KEYCHAIN=1`) or any demo run (`demo_seed_requested()`):
/// fixed throw-away key and a separate vault file, the keyring is never touched.
pub fn keychain_bypassed() -> bool {
    env_flag("GIROCRAB_NO_KEYCHAIN") || demo_seed_requested()
}

/// Demo run (`GIROCRAB_DEMO_SEED=1|true|yes`, `--demo-seed`, or a launch option that implies it):
/// never touches the user's vault, keyring entry or settings (`VaultKeyManager.isThrowAwayRun`).
pub fn demo_seed_requested() -> bool {
    env_flag("GIROCRAB_DEMO_SEED") || demo_seed_from_args()
}

const DEV_KEY: [u8; 32] = [0x42; 32];

pub struct Unlocked {
    pub key: zeroize::Zeroizing<Vec<u8>>,
    pub created: bool,
}

fn entry() -> Result<Entry, String> {
    Entry::new(SERVICE, ACCOUNT).map_err(describe)
}

fn describe(e: KeyringError) -> String {
    match e {
        KeyringError::NoStorageAccess(inner) => crate::i18n::tr(
            "Kein Zugriff auf den Schlüsselbund (KWallet / GNOME Schlüsselbund): %1. \
             Ist der Schlüsselbund entsperrt und der Secret-Service-Dienst aktiv?",
        )
        .replace("%1", &inner.to_string()),
        KeyringError::PlatformFailure(inner) => {
            crate::i18n::tr("Schlüsselbund-Fehler: %1").replace("%1", &inner.to_string())
        }
        other => crate::i18n::tr("Schlüsselbund-Fehler: %1").replace("%1", &other.to_string()),
    }
}

/// What the Secret Service client says when the user dismissed the keyring's prompt
/// (`dbus_secret_service::Error::Prompt`; the crate wraps it in `NoStorageAccess`).
const PROMPT_DISMISSED: &str = "Secret Service: unlock prompt was dismissed";

/// Why the key could not be read: the text to show and what the app log may say about it.
#[derive(Debug)]
pub struct KeyFailure {
    pub message: String,
    /// `None`: the user dismissed the prompt of the keyring, which is no failure.
    pub cause: Option<AppLogCause>,
}

fn failure(e: KeyringError) -> KeyFailure {
    let cause = match &e {
        KeyringError::NoStorageAccess(inner) => {
            (inner.to_string() != PROMPT_DISMISSED).then_some(AppLogCause::AccessDenied)
        }
        _ => Some(AppLogCause::Unknown),
    };
    KeyFailure {
        message: describe(e),
        cause,
    }
}

pub fn unlock(allow_create: bool) -> Result<Unlocked, String> {
    unlock_key(allow_create).map_err(|e| e.message)
}

/// `VaultKeyManager.unlock(allowCreate:)`: reads the key; creates and stores a
/// new one only when `allow_create` (no vault file yet). A missing key for an
/// existing vault is an error, never a fresh key that would shadow the real one.
pub fn unlock_key(allow_create: bool) -> Result<Unlocked, KeyFailure> {
    let unknown = |message| KeyFailure {
        message,
        cause: Some(AppLogCause::Unknown),
    };
    if keychain_bypassed() {
        return Ok(Unlocked {
            key: zeroize::Zeroizing::new(DEV_KEY.to_vec()),
            created: false,
        });
    }
    let e = entry().map_err(unknown)?;
    match e.get_secret().map(decode_stored) {
        Ok(Some(key)) => Ok(Unlocked { key, created: false }),
        // No vault file yet (`allow_create`): a damaged entry belongs to no vault (#3114).
        Ok(None) | Err(KeyringError::NoEntry) if allow_create => {
            let key = zeroize::Zeroizing::new(girocrab_core::generate_master_key());
            store_in(&e, &key).map_err(unknown)?;
            Ok(Unlocked { key, created: true })
        }
        Ok(None) => Err(unknown(crate::i18n::tr(
            "Der Tresor-Schlüssel im Schlüsselbund ist beschädigt (erwartet 32 Byte).",
        ))),
        Err(KeyringError::NoEntry) => Err(KeyFailure {
            message: "Der Schlüssel für den vorhandenen Tresor fehlt im Schlüsselbund. Es wurde kein neuer Schlüssel angelegt. \
             Stellen Sie den Schlüssel unter Einstellungen › Sicherheit wieder her (Base64 oder Hex)."
                .into(),
            cause: Some(AppLogCause::KeyMissing),
        }),
        Err(e) => Err(failure(e)),
    }
}

/// The keyring crate stores every secret as `text/plain`; KWallet's Secret Service keeps it
/// as text and returns raw key bytes altered (#3114). So the key is stored as Base64.
fn encode_stored(key: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(key)
}

/// Base64 (since #3114) or 32 raw bytes (entries written before); anything else is damaged.
/// Takes the buffer from the keyring so it is zeroized on every path.
fn decode_stored(secret: Vec<u8>) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    let secret = zeroize::Zeroizing::new(secret);
    if secret.len() == 32 {
        return Some(secret);
    }
    base64::engine::general_purpose::STANDARD
        .decode(&*secret)
        .ok()
        .map(zeroize::Zeroizing::new)
        .filter(|k| k.len() == 32)
}

/// Writes the key and reads it back: a vault is never encrypted with a key the keyring
/// cannot return unchanged.
fn store_in(e: &Entry, key: &[u8]) -> Result<(), String> {
    let text = zeroize::Zeroizing::new(encode_stored(key));
    e.set_secret(text.as_bytes()).map_err(describe)?;
    match e.get_secret().map(decode_stored) {
        Ok(Some(back)) if *back == key => Ok(()),
        Ok(_) => Err(crate::i18n::tr(
            "Der Schlüsselbund hat den Tresor-Schlüssel verändert zurückgegeben.",
        )),
        Err(e) => Err(describe(e)),
    }
}

/// `exportKeyBase64()`: for the backup of the key (Einstellungen › Sicherheit).
pub fn export_base64() -> Result<String, String> {
    let u = unlock(false)?;
    Ok(base64::engine::general_purpose::STANDARD.encode(&*u.key))
}

/// `VaultKeyManager.parseKey`: Base64 or 64 hex digits, 32 bytes.
pub fn parse_key(text: &str) -> Result<zeroize::Zeroizing<Vec<u8>>, String> {
    let t = text.trim();
    let b64 = base64::engine::general_purpose::STANDARD
        .decode(t)
        .ok()
        .filter(|k| k.len() == 32);
    let key = b64.or_else(|| (t.len() == 64).then(|| hex_decode(t)).flatten());
    key.map(zeroize::Zeroizing::new)
        .ok_or_else(|| crate::i18n::tr("Ungültiger Schlüssel (erwartet 32 Byte, Base64 oder Hex)."))
}

fn hex_decode(t: &str) -> Option<Vec<u8>> {
    (0..t.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(t.get(i..i + 2)?, 16).ok())
        .collect()
}

/// Stores `key` (after the vault was rekeyed to it).
pub fn store(key: &[u8]) -> Result<(), String> {
    if keychain_bypassed() {
        return Ok(());
    }
    store_in(&entry()?, key)
}

/// „App zurücksetzen“ (`VaultKeyManager.destroyKey`): removes the key from the Secret
/// Service; a missing entry is fine. The keychain bypass never touched the keyring.
pub fn destroy() -> Result<(), String> {
    if keychain_bypassed() {
        return Ok(());
    }
    match entry()?.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(e) => Err(describe(e)),
    }
}

#[cfg(test)]
#[test]
fn only_a_dismissed_prompt_is_no_failure() {
    let access = |text: &str| failure(KeyringError::NoStorageAccess(text.into()));
    assert_eq!(access(PROMPT_DISMISSED).cause, None);
    let locked = access("Secret Service: object locked");
    assert_eq!(locked.cause, Some(AppLogCause::AccessDenied));
    assert!(locked.message.contains("object locked"));
}

#[cfg(test)]
#[test]
fn stored_key_encoding() {
    let key = [0xffu8, 0x00, 0x80, 0xc3].repeat(8); // not valid UTF-8
    let text = encode_stored(&key);
    assert!(text.is_ascii());
    assert_eq!(decode_stored(text.into_bytes()).as_deref(), Some(&key));
    // entries written before #3114 hold the raw bytes
    assert_eq!(decode_stored(key.clone()).as_deref(), Some(&key));
    // what KWallet returned for raw bytes: lossy UTF-8, longer than 32 bytes
    let mangled = String::from_utf8_lossy(&key).into_owned();
    assert_eq!(decode_stored(mangled.into_bytes()), None);
    assert_eq!(decode_stored(encode_stored(&[1u8; 16]).into_bytes()), None);
}

// Tests the pure argument parser only (does not touch `TEST_ARGS`, so no `SERIAL` needed).
#[cfg(test)]
#[test]
fn demo_seed_launch_arguments() {
    assert!(!demo_seed_in_args::<&str>(&[]));
    assert!(!demo_seed_in_args(&["--dark"]));
    assert!(!demo_seed_in_args(&["girocrab://transfer?iban=DE89"]));
    assert!(demo_seed_in_args(&["--demo-seed"]));
    assert!(demo_seed_in_args(&["--dark", "--demo-seed"]));
    assert!(demo_seed_in_args(&["--demo-sync"]));
    assert!(demo_seed_in_args(&["--screenshot", "/tmp/a.png"]));
    assert!(!demo_seed_in_args(&["--screenshot"]));
    assert!(!demo_seed_in_args(&["--screenshot", ""]));
    assert!(demo_seed_in_args(&["--demo-sheet", "transfer"]));
    assert!(!demo_seed_in_args(&["--demo-sheet"]));
    assert!(!demo_seed_in_args(&["--demo-sheet", ""]));
    assert!(demo_seed_in_args(&["--demo-settings", "security"]));
    assert!(!demo_seed_in_args(&["--demo-settings"]));
    assert!(!demo_seed_in_args(&["--demo-settings", ""]));
}

/// Round trip through the real Secret Service with a throw-away entry
/// (`cargo test -- --ignored secret_service_round_trip`; needs a session keyring).
#[cfg(test)]
#[test]
#[ignore]
fn secret_service_round_trip() {
    let e = Entry::new("de.girocrab.selftest", "roundtrip").unwrap();
    e.set_secret(&[7u8; 32]).unwrap();
    assert_eq!(e.get_secret().unwrap(), vec![7u8; 32]);
    e.delete_credential().unwrap();
    assert!(matches!(e.get_secret(), Err(KeyringError::NoEntry)));
}
