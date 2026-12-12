//! Android-only JNI entry points that must run before any network I/O.
//!
//! `rustls-platform-verifier` needs the hosting Android runtime (JVM, app
//! context and class loader) to build the platform certificate verifier.
//! Without initialization, every TLS handshake panics with
//! "Expect rustls-platform-verifier to be initialized" and all bank
//! connections fail. See the crate's Android setup documentation
//! (<https://docs.rs/rustls-platform-verifier> → "Crate initialization").
//!
//! `GiroCrabApplication.onCreate` calls [`init_tls_platform`] with the
//! application context, before any FinTS/PSD2 connector can dial out.

use jni::EnvUnowned;
use jni::errors::ThrowRuntimeExAndDefault;
use jni::jni_mangle;
use jni::objects::JObject;

/// Initialize the rustls-platform-verifier with the app's Android context.
/// Called once from `GiroCrabApplication.onCreate` before any networking.
///
/// Mirrors the crate's documented hosted initialization: capture the JNI
/// pointers of the calling frame, then hand context to the verifier.
#[jni_mangle("de.girocrab.app.GiroCrabApplication")]
pub fn init_tls_platform<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _this: JObject<'caller>,
    context: JObject<'caller>,
) {
    unowned_env
        .with_env(|env| rustls_platform_verifier::android::init_with_env(env, context))
        .resolve::<ThrowRuntimeExAndDefault>();
}
