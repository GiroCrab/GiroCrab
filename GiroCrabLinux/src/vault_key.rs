//! VaultKeyManager.swift for Linux: the SQLCipher master key lives in the
//! Secret Service (KWallet / GNOME Keyring) instead of the Apple Keychain.
//! Unlocking the keyring (the wallet password prompt) takes the place of
//! Touch ID / Face ID.

use base64::Engine as _;
use keyring::{Entry, Error as KeyringError};

const SERVICE: &str = "de.girocrab.vault";
const ACCOUNT: &str = "sqlcipher-master-key";

fn env_flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| ["1", "true", "yes"].contains(&v.to_lowercase().as_str()))
}

/// Developer switch (`GIROCRAB_NO_KEYCHAIN=1`, also with `GIROCRAB_DEMO_SEED`):
/// fixed throw-away key and a separate vault file, the keyring is never touched.
pub fn keychain_bypassed() -> bool {
    #[cfg(test)]
    if TEST_KEYRING.with(|k| k.borrow().is_some()) {
        return false;
    }
    env_flag("GIROCRAB_NO_KEYCHAIN") || env_flag("GIROCRAB_DEMO_SEED")
}

/// `GIROCRAB_DEMO_SEED=1|true|yes` (LaunchOptions.swift): start with the demo vault, like `--demo-seed`.
pub fn demo_seed_requested() -> bool {
    env_flag("GIROCRAB_DEMO_SEED")
}

const DEV_KEY: [u8; 32] = [0x42; 32];

pub struct Unlocked {
    pub key: zeroize::Zeroizing<Vec<u8>>,
    pub created: bool,
}

fn entry() -> Result<Entry, String> {
    #[cfg(test)]
    if let Some(e) = TEST_KEYRING.with(|k| k.borrow().as_ref().map(FakeKeyring::entry)) {
        return Ok(e);
    }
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

/// `VaultKeyManager.unlock(allowCreate:)`: reads the key; creates and stores a
/// new one only when `allow_create` (no vault file yet). A missing key for an
/// existing vault is an error, never a fresh key that would shadow the real one.
pub fn unlock(allow_create: bool) -> Result<Unlocked, String> {
    if keychain_bypassed() {
        return Ok(Unlocked {
            key: zeroize::Zeroizing::new(DEV_KEY.to_vec()),
            created: false,
        });
    }
    let e = entry()?;
    match e.get_secret().map(decode_stored) {
        Ok(Some(key)) => Ok(Unlocked {
            key,
            created: false,
        }),
        // No vault file yet (`allow_create`): a damaged entry belongs to no vault (#3114).
        Ok(None) | Err(KeyringError::NoEntry) if allow_create => {
            let key = zeroize::Zeroizing::new(girocrab_core::generate_master_key());
            store_in(&e, &key)?;
            Ok(Unlocked { key, created: true })
        }
        Ok(None) => Err(crate::i18n::tr(
            "Der Tresor-Schlüssel im Schlüsselbund ist beschädigt (erwartet 32 Byte).",
        )),
        Err(KeyringError::NoEntry) => Err(crate::i18n::tr(
            "Der Schlüssel für den vorhandenen Tresor fehlt im Schlüsselbund. Es wurde kein neuer Schlüssel angelegt. \
             Stellen Sie den Schlüssel unter Einstellungen › Sicherheit wieder her (Base64 oder Hex).",
        )),
        Err(e) => Err(describe(e)),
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

/// What the keyring holds after storing a new key failed (`import_key`).
#[derive(Debug, PartialEq)]
pub enum Held {
    New,
    /// Still or again (written back and read back unchanged).
    Previous,
    /// Neither could be confirmed: the vault keeps the key the user just pasted.
    Unknown,
}

/// `import_key` after storing `new` failed: the write may have been rejected, or only the read-back
/// check after it failed. Reads what the keyring holds; if it is neither key, writes `previous` back.
pub fn held_after_failed_store(new: &[u8], previous: &[u8]) -> Held {
    entry().map_or(Held::Unknown, |e| settle_failed_store(&e, new, previous))
}

fn settle_failed_store(e: &Entry, new: &[u8], previous: &[u8]) -> Held {
    match e.get_secret().map(decode_stored) {
        Ok(Some(held)) if *held == new => Held::New,
        Ok(Some(held)) if *held == previous => Held::Previous,
        _ => match store_in(e, previous) {
            Ok(()) => Held::Previous,
            Err(_) => Held::Unknown,
        },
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

/// In-memory keyring for the failure paths: each `true` in `faults` makes the next call fail
/// without changing what is stored.
#[cfg(test)]
#[derive(Debug, Default, Clone)]
pub(crate) struct FakeKeyring {
    stored: std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>,
    faults: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<bool>>>,
    /// Runs at the start of every call, e.g. to check what the caller holds.
    on_call: Option<fn()>,
}

#[cfg(test)]
thread_local! {
    /// Set by a test: `entry()` and `keychain_bypassed()` on this thread use it.
    static TEST_KEYRING: std::cell::RefCell<Option<FakeKeyring>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn set_test_keyring(kr: Option<FakeKeyring>) {
    TEST_KEYRING.with(|k| *k.borrow_mut() = kr);
}

#[cfg(test)]
impl FakeKeyring {
    pub(crate) fn holding(key: &[u8]) -> Self {
        let kr = Self::default();
        *kr.stored.lock().unwrap() = Some(encode_stored(key).into_bytes());
        kr
    }
    pub(crate) fn fail_next(&self, calls: &[bool]) {
        self.faults.lock().unwrap().extend(calls);
    }
    pub(crate) fn on_call(mut self, f: fn()) -> Self {
        self.on_call = Some(f);
        self
    }
    fn fault(&self) -> keyring::Result<()> {
        if let Some(f) = self.on_call {
            f();
        }
        match self.faults.lock().unwrap().pop_front() {
            Some(true) => Err(KeyringError::PlatformFailure("fake".into())),
            _ => Ok(()),
        }
    }
    fn entry(&self) -> Entry {
        Entry::new_with_credential(Box::new(FakeKeyring {
            stored: self.stored.clone(),
            faults: self.faults.clone(),
            on_call: self.on_call,
        }))
    }
    pub(crate) fn held(&self) -> Option<Vec<u8>> {
        self.stored
            .lock()
            .unwrap()
            .clone()
            .and_then(|s| decode_stored(s).map(|k| k.to_vec()))
    }
}

#[cfg(test)]
impl keyring::credential::CredentialApi for FakeKeyring {
    fn set_secret(&self, secret: &[u8]) -> keyring::Result<()> {
        self.fault()?;
        *self.stored.lock().unwrap() = Some(secret.to_vec());
        Ok(())
    }
    fn get_secret(&self) -> keyring::Result<Vec<u8>> {
        self.fault()?;
        self.stored
            .lock()
            .unwrap()
            .clone()
            .ok_or(KeyringError::NoEntry)
    }
    fn delete_credential(&self) -> keyring::Result<()> {
        self.fault()?;
        self.stored
            .lock()
            .unwrap()
            .take()
            .map(|_| ())
            .ok_or(KeyringError::NoEntry)
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// `import_key` after a failed store (#3114 review): vault and keyring end on the same key,
/// whether the write was rejected or only the read-back check after it failed.
#[cfg(test)]
#[test]
fn failed_store_leaves_vault_and_keyring_on_one_key() {
    let (previous, new) = ([1u8; 32], [2u8; 32]);
    let setup = || {
        let kr = FakeKeyring::default();
        store_in(&kr.entry(), &previous).unwrap();
        kr
    };
    // the write is rejected: the keyring still holds the previous key, the vault goes back
    let kr = setup();
    kr.fail_next(&[true]);
    assert!(store_in(&kr.entry(), &new).is_err());
    assert_eq!(
        settle_failed_store(&kr.entry(), &new, &previous),
        Held::Previous
    );
    assert_eq!(kr.held().as_deref(), Some(&previous[..]));
    // the write went through, only the read-back failed: the vault keeps the new key
    let kr = setup();
    kr.fail_next(&[false, true]);
    assert!(store_in(&kr.entry(), &new).is_err());
    assert_eq!(settle_failed_store(&kr.entry(), &new, &previous), Held::New);
    assert_eq!(kr.held().as_deref(), Some(&new[..]));
    // the keyring holds neither key: the previous one is written back and confirmed
    let kr = setup();
    *kr.stored.lock().unwrap() = Some(b"altered".to_vec());
    assert_eq!(
        settle_failed_store(&kr.entry(), &new, &previous),
        Held::Previous
    );
    assert_eq!(kr.held().as_deref(), Some(&previous[..]));
    // ... but its read-back check fails: unknown, the vault must keep the pasted key
    let kr = setup();
    *kr.stored.lock().unwrap() = Some(b"altered".to_vec());
    kr.fail_next(&[false, false, true]);
    assert_eq!(
        settle_failed_store(&kr.entry(), &new, &previous),
        Held::Unknown
    );
    // the keyring cannot be read at all and the write-back is rejected: unknown as well
    let kr = setup();
    kr.fail_next(&[true, true]);
    assert_eq!(
        settle_failed_store(&kr.entry(), &new, &previous),
        Held::Unknown
    );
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
