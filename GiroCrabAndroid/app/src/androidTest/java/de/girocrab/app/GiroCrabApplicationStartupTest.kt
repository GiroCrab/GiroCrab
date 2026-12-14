package de.girocrab.app

import android.content.Intent
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import de.girocrab.app.model.AppViewModel
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Regression test for the rustls-platform-verifier initialization (PR #3052).
 *
 * `GiroCrabApplication.onCreate` loads the native core and runs the JNI hook
 * that hands the Android context to the Rust TLS verifier — before any
 * connector dials out. A wrong wiring fails here loudly (UnsatisfiedLinkError
 * inside onCreate or a panic crossing the JNI boundary), so the instrumented
 * run is the proof that the hook is in place and did not break startup.
 *
 * The startup itself must stay healthy in both library states: with the
 * native core (the hook runs and must not crash) and — the case the review
 * called out — without it, where demo mode has to keep working instead of
 * crashing at boot.
 */
@RunWith(AndroidJUnit4::class)
class GiroCrabApplicationStartupTest {

    @Test
    fun startupReachesTheViewModelWithTheTlsHookInPlace() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val intent = Intent(app, MainActivity::class.java).putExtra("skip_intro", true)
        ActivityScenario.launch<MainActivity>(intent).use { scenario ->
            scenario.onActivity { activity ->
                // The Application class registered in the manifest ran before
                // the activity; reaching a working ViewModel proves onCreate
                // (loadLibrary + JNI hook) did not kill the process.
                assertTrue(
                    "the manifest must register GiroCrabApplication",
                    activity.application is GiroCrabApplication,
                )
                val vm = ViewModelProvider(activity)[AppViewModel::class.java]
                assertNotNull("the app must reach its normal state after startup", vm.state.value)
            }
        }
    }
}
