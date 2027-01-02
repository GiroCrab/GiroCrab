import org.gradle.api.file.RegularFileProperty
import org.gradle.api.provider.ValueSource
import org.gradle.api.provider.ValueSourceParameters

// Version of the Kotlin component (rustls-platform-verifier-android) is
// pinned to the version resolved in the root Cargo.lock, so the Kotlin and
// Rust parts of rustls-platform-verifier can never drift apart.
abstract class RustlsPlatformVerifierVersion : ValueSource<String, RustlsPlatformVerifierVersion.Params> {
    interface Params : ValueSourceParameters {
        val lockFile: RegularFileProperty
    }

    override fun obtain(): String {
        val lines = parameters.lockFile.get().asFile.readLines()
        val nameIdx = lines.indexOfFirst { it.trim() == "name = \"rustls-platform-verifier-android\"" }
        val version = if (nameIdx < 0) {
            null
        } else {
            lines.drop(nameIdx + 1)
                .firstOrNull { it.trimStart().startsWith("version = ") }
                ?.substringAfter('"', "")
                ?.substringBefore('"', "")
                ?.takeIf { it.isNotEmpty() }
        }
        return version ?: error("rustls-platform-verifier-android not found in Cargo.lock")
    }
}

// Read the rustls-platform-verifier-android version from the root
// Cargo.lock so the Kotlin component always matches the Rust crate.
val rustlsPlatformVerifierVersion =
    providers.of(RustlsPlatformVerifierVersion::class) {
        parameters { lockFile.set(layout.projectDirectory.file("../../Cargo.lock")) }
    }

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "de.girocrab.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "de.girocrab.app"
        minSdk = 26
        targetSdk = 35
        // Version der APK (#Befund 14.12.2026): Obtainium vergleicht versionCode/versionName —
        // ohne Stempel bliebe jede APK bei 1/0.1.0 und ein Update sähe aus wie ein Reinstall.
        // CI (`android.yml`) und `scripts/signing.sh build` setzen die Variablen aus dem letzten
        // `v*`-Tag; ohne Variablen (Fork-Builds, lokale Entwickler) bleiben die Fallbacks.
        versionCode = (System.getenv("GIROCRAB_ANDROID_VERSION_CODE")?.toIntOrNull() ?: 1)
        versionName = System.getenv("GIROCRAB_ANDROID_VERSION_NAME") ?: "0.1.0"
        ndk { abiFilters += listOf("arm64-v8a", "armeabi-v7a", "x86_64") }
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // Build day (UTC, seconds): the bundled banking policy counts for 90 days from here
        // (security/BankingPolicy.kt). Day precision keeps the build cache usable.
        buildConfigField("long", "BUILD_UNIX", "${System.currentTimeMillis() / 86_400_000L * 86_400L}L")
    }

    // Alpha APKs: a stable key from the maintainer's Mac (scripts/signing.sh, #3159). Without the
    // variables (CI, other developers) the debug build keeps Android's per-machine debug key.
    val releaseKeystore = System.getenv("GIROCRAB_ANDROID_KEYSTORE")
    if (releaseKeystore != null) {
        val keystorePassword = System.getenv("GIROCRAB_ANDROID_KEYSTORE_PASSWORD")
        if (keystorePassword.isNullOrEmpty()) {
            error("GIROCRAB_ANDROID_KEYSTORE is set but GIROCRAB_ANDROID_KEYSTORE_PASSWORD is empty (use scripts/signing.sh build)")
        }
        signingConfigs.create("girocrabAlpha") {
            storeFile = file(releaseKeystore)
            storePassword = keystorePassword
            keyAlias = "girocrab"
            keyPassword = keystorePassword
        }
    }

    buildTypes {
        debug {
            // The published alpha (scripts/signing.sh build) is this build type with the stable
            // key: it is for users, so without the debugger and `run-as` access of a developer build.
            if (releaseKeystore != null) {
                signingConfig = signingConfigs.getByName("girocrabAlpha")
                isDebuggable = false
            }
        }
        release {
            isMinifyEnabled = true
            // UniFFI uses JNA reflection: keep generated bindings and JNA.
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    sourceSets["main"].apply {
        // Output of scripts/build-rust-android.sh
        jniLibs.srcDir("src/main/jniLibs")
        // The signed banking policy of this build (floor for security/BankingPolicy.kt).
        assets.srcDir("../../policy")
        java.srcDir("src/main/generated")
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2025.09.01")
    implementation(composeBom)
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    debugImplementation("androidx.compose.ui:ui-tooling")

    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.biometric:biometric:1.1.0")
    implementation("androidx.fragment:fragment-ktx:1.8.5")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.navigation:navigation-compose:2.8.5")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")

    // UniFFI Kotlin bindings load the native library through JNA (AAR ships libjnidispatch).
    // 5.17.0 aligns all ABIs (including x86_64/32-bit, which were 0x1000 in 5.15.0) to 16 KB.
    implementation("net.java.dev.jna:jna:5.17.0@aar")

    // Kotlin component of the Rust TLS verifier (rustls-platform-verifier).
    // The version is read from the root Cargo.lock so the Kotlin part always
    // matches the Rust crate (rustls-platform-verifier-android = 0.2.0).
    implementation("org.rustls:rustls-platform-verifier:${rustlsPlatformVerifierVersion.get()}")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.jetbrains.kotlinx:kotlinx-coroutines-test:1.9.0")

    // Instrumented tests: Keystore round-trips need a real device/emulator.
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation(platform(composeBom))
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}
