package de.girocrab.app

import android.app.Application
import android.content.Context

/**
 * Application entry point. Registers the JNI hook that hands the Android
 * context to the Rust core's TLS certificate verifier
 * (rustls-platform-verifier) before any bank connector opens a connection.
 *
 * Without this initialization every HTTPS call fails with
 * "Expect rustls-platform-verifier to be initialized" (girocrab-core
 * `connectors/http.rs` uses `.with_platform_verifier()`).
 */
class GiroCrabApplication : Application() {

    override fun onCreate() {
        super.onCreate()
        initTlsPlatform(applicationContext)
    }

    private external fun initTlsPlatform(context: Context)

    companion object {
        init {
            // Same cdylib the UniFFI bindings use; loading it early lets the
            // JNI hook above resolve before any network connector dials out.
            System.loadLibrary("girocrab_core")
        }
    }
}
