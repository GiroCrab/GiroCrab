package de.girocrab.app

import android.app.Application
import android.content.Context
import android.util.Log

/**
 * Application entry point. Registers the JNI hook that hands the Android
 * context to the Rust core's TLS certificate verifier
 * (rustls-platform-verifier) before any bank connector opens a connection.
 *
 * Without this initialization every HTTPS call fails with
 * "Expect rustls-platform-verifier to be initialized" (girocrab-core
 * `connectors/http.rs` uses `.with_platform_verifier()`).
 *
 * The app deliberately also builds and runs without the native library
 * (`NativeVaultOpener` reports "no core" by reflection instead of failing at
 * class load time). A missing `libgirocrab_core.so` therefore must not turn
 * into a boot crash: skip the hook, demo mode keeps working, and any
 * connector dialing out would fail for the "no core" reason anyway.
 */
class GiroCrabApplication : Application() {

    override fun onCreate() {
        super.onCreate()
        // Sweep once per process, before any Activity/ViewModel can stage a merge copy.
        // A ViewModel-scoped sweep would delete the staged file of another live Activity,
        // while missing copies left behind by process death until a new ViewModel appeared.
        sweepStaleMergeCopies()
        if (loadCore()) {
            initTlsPlatform(applicationContext)
            de.girocrab.app.security.BankingPolicy.init(applicationContext)
        }
    }

    private fun sweepStaleMergeCopies() {
        cacheDir.listFiles()?.forEach { file ->
            if (file.name.startsWith("girocrab-merge-")) file.delete()
        }
    }

    private fun loadCore(): Boolean = try {
        System.loadLibrary("girocrab_core")
        true
    } catch (e: UnsatisfiedLinkError) {
        Log.w(TAG, "native core not available; skipping TLS platform initialization", e)
        false
    }

    private external fun initTlsPlatform(context: Context)

    companion object {
        private const val TAG = "GiroCrabApplication"
    }
}
