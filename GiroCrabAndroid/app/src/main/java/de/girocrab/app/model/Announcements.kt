package de.girocrab.app.model

import android.content.Context
import android.content.SharedPreferences
import java.io.ByteArrayOutputStream
import java.io.File
import javax.net.ssl.HttpsURLConnection
import java.net.URL
import java.time.LocalDate
import java.util.Base64
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * Signierte Projekt-Mitteilungen (Block 4.8, docs/announcements.md).
 *
 * Dieselbe Datei und derselbe Ed25519-Schlüssel wie die Banking-Policy:
 * `policy/announcements.json` plus `policy/announcements.json.sig`. Die Prüfung läuft über den
 * Kern (`verify_hybrid_policy_signature`), nicht über eine eigene Krypto-Implementierung.
 * Nur geprüfte Bytes werden gespeichert oder angezeigt; Abruf höchstens alle sechs Stunden,
 * ohne Cookies/Cache und nur solange der Schalter in den Einstellungen an ist. Fehler bleiben
 * still, weil Mitteilungen optional sind.
 */
class AnnouncementCenter(
    private val app: Context,
    private val nowMs: () -> Long = { System.currentTimeMillis() },
    private val today: () -> LocalDate = { LocalDate.now() },
    private val appVersion: () -> String = { AnnouncementCenter.versionName(app) },
    private val httpGet: (String, Int) -> ByteArray? = { url, max -> httpsGet(url, max) },
) {
    companion object {
        /** `AnnouncementCenter.defaultURL`: next to the banking policy, independent of releases. */
        const val URL = "https://raw.githubusercontent.com/GiroCrab/GiroCrab/main/policy/announcements.json"
        /** At most one download in this interval (iOS `freshness`). */
        const val FRESHNESS_MS = 6L * 60L * 60L * 1000L
        const val MAX_BYTES = 64 * 1024
        /** `BankingPolicy.publicKeys` (raw 32-byte Ed25519 key, Base64), identical to Linux/Windows. */
        const val ED25519_PUBLIC_KEY = "sy8puSCv1QXXl0hU5cYaPaaShIltXDIXiKLRXLuNW+A="

        private const val PREFS = "girocrab_announcements"
        /** Committed feed bytes, written atomically; never holds an uncommitted candidate. */
        private const val FEED_FILE = "announcements_feed.json"

        /**
         * Shared across every Activity-scoped center: each Activity gets its own ViewModel and
         * therefore its own AnnouncementCenter, while the manifest permits multiple Activities.
         * An instance-local lock or high-water mark lets a stale center adopt an older signed
         * sequence after another center already persisted a newer one.
         */
        private val feedLock = Any()

        /** Highest sequence whose persisted feed write succeeded. */
        @Volatile
        private var committedSequence: Long = -1L

        /** The verified feed corresponding to [committedSequence], shared by all centers. */
        @Volatile
        private var committedFeed: Feed? = null

        /** [committedFeed] and [committedSequence] are loaded from disk once per process. */
        @Volatile
        private var stateLoaded = false

        /** Every Activity-scoped center registers its listener here while the shared load is pending. */
        private val loadedListeners = AnnouncementLoadedListeners()

        private fun versionName(app: Context): String = runCatching {
            app.packageManager.getPackageInfo(app.packageName, 0).versionName.orEmpty()
        }.getOrDefault("")
    }

    private val prefs: SharedPreferences = app.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
    private val feedFile = File(app.filesDir, FEED_FILE)

    init {
        // Reading and verifying the persisted feed must not block the main thread at cold start.
        CoroutineScope(Dispatchers.IO + SupervisorJob()).launch {
            val listeners = synchronized(feedLock) {
                loadPersistedStateOnce()
                loadedListeners.onLoadedComplete()
            }
            withContext(Dispatchers.Main) { listeners.forEach { it.invoke() } }
        }
    }

    /** Runs [action] once the persisted state is loaded (immediately when already loaded). */
    fun onLoaded(action: () -> Unit) {
        val runNow = synchronized(feedLock) { loadedListeners.onLoaded(action) }
        if (runNow) action()
    }

    /**
     * Initializes the shared state only from a feed that was fully persisted, never from
     * SharedPreferences memory (where a failed `commit()` leaves its candidate behind).
     */
    private fun loadPersistedStateOnce() {
        if (stateLoaded) return
        feedFile.parentFile?.listFiles()?.forEach { file ->
            if (file.name.startsWith("announcements-") && file.name.endsWith(".tmp")) file.delete()
        }
        val stored = loadStored(feedFile)
        // A refresh may have committed a newer feed while this IO load was queued.
        if (stored != null && stored.sequence >= committedSequence) {
            committedFeed = stored
            committedSequence = stored.sequence
        }
        // Earlier builds kept the feed in PREFS, where a failed commit could leave an
        // unproven candidate that a later lastCheck.apply() flushed. Discard those keys and
        // reset the timestamp so the next refresh fetches a freshly verified signed feed.
        if (prefs.contains("jsonB64") || prefs.contains("sigB64") || prefs.contains("sequence")) {
            prefs.edit()
                .remove("jsonB64")
                .remove("sigB64")
                .remove("sequence")
                .remove("lastCheck")
                .commit()
        }
        stateLoaded = true
    }

    /** Sprache, die das System für diese App gewählt hat (unabhängig von der App-Wahl). */
    val systemLanguage: String
        get() = app.resources.configuration.locales[0].language.ifBlank { "de" }

    var enabled: Boolean
        get() = prefs.getBoolean("enabled", true)
        set(value) {
            prefs.edit().putBoolean("enabled", value).apply()
        }

    val dismissed: Set<String>
        get() = prefs.getStringSet("dismissed", emptySet())?.toSet().orEmpty()

    /** Die aktuell geltenden, bereits verifizierten Einträge in Dateireihenfolge. */
    fun visible(language: String): List<Announcement> {
        if (!enabled) return emptyList()
        val doc = committedFeed ?: return emptyList()
        val day = today()
        return applicableAnnouncements(doc, day, appVersion(), "android").map {
            it.toAnnouncement(language, day)
        }
    }

    fun dismiss(id: String) {
        prefs.edit().putStringSet("dismissed", (dismissed + id)).apply()
    }

    /**
     * Blocking fetch + verification, called off the main thread. Returns true when a document
     * with a new enough sequence was adopted. Failures are silent.
     */
    fun refresh(force: Boolean = false): Boolean {
        if (!enabled) return false
        val last = prefs.getLong("lastCheck", 0L)
        val elapsed = nowMs() - last
        if (!force && last > 0L && elapsed >= 0L && elapsed < FRESHNESS_MS) return false
        // Record the attempt even when a download or verification fails, so a broken feed is not hammered.
        // Feed candidates never enter this preference map; lastCheck.apply() cannot flush one.
        prefs.edit().putLong("lastCheck", nowMs()).apply()
        val json = httpGet(URL, MAX_BYTES) ?: return false
        // The user can switch announcements off while the JSON download is pending; don't
        // start the separate signature request for a feed that must not be shown.
        if (!enabled) return false
        val signature = httpGet("$URL.sig", 4096) ?: return false
        if (!verifyAnnouncements(json, signature)) return false
        val parsed = parseAnnouncementFeed(json) ?: return false
        // Compare-and-set under the shared lock: concurrent refreshes (including from a
        // different center/Activity) cannot both pass the check against an old sequence, and
        // the committed high-water mark is never lowered by a stale center.
        return synchronized(feedLock) {
            loadPersistedStateOnce()
            if (parsed.sequence < 0L || parsed.sequence <= committedSequence) return@synchronized false
            // Persist atomically before publishing: a failed write leaves the persisted feed
            // and committedSequence untouched, so a retry of the same sequence is allowed.
            if (!persistFeed(json, signature, parsed.sequence)) return@synchronized false
            committedSequence = parsed.sequence
            committedFeed = parsed
            true
        }
    }

    /** Writes the committed feed to a temp file and atomically replaces [feedFile]. */
    private fun persistFeed(json: ByteArray, signature: ByteArray, sequence: Long): Boolean {
        val payload = JSONObject()
            .put("jsonB64", Base64.getEncoder().encodeToString(json))
            .put("sigB64", Base64.getEncoder().encodeToString(signature))
            .put("sequence", sequence)
            .toString()
        val tmp = runCatching {
            File.createTempFile("announcements-", ".tmp", feedFile.parentFile)
        }.getOrNull() ?: return false
        return try {
            tmp.writeText(payload)
            tmp.renameTo(feedFile)
        } catch (_: Exception) {
            false
        } finally {
            if (tmp.exists()) tmp.delete()
        }
    }

    private fun loadStored(file: File): Feed? = runCatching {
        if (!file.exists()) return null
        val root = JSONObject(file.readText())
        val json = Base64.getDecoder().decode(root.getString("jsonB64"))
        val signature = Base64.getDecoder().decode(root.getString("sigB64"))
        val storedSeq = root.optLong("sequence", -1L)
        if (storedSeq < 0L || !verifyAnnouncements(json, signature)) return null
        val parsed = parseAnnouncementFeed(json) ?: return null
        if (parsed.sequence != storedSeq) return null
        parsed
    }.getOrNull()
}

/**
 * Listeners of several Activity-scoped centers waiting for the one shared persisted-feed load.
 * Registration and draining happen under [AnnouncementCenter.feedLock], so a second center
 * registering before the load finishes never replaces the first one's callback.
 */
internal class AnnouncementLoadedListeners {
    private val actions = mutableListOf<() -> Unit>()
    private var loaded = false

    /** Returns true when the load is already complete and [action] must run immediately. */
    fun onLoaded(action: () -> Unit): Boolean {
        if (loaded) return true
        actions += action
        return false
    }

    /** Marks the load complete and returns every registered action once, in registration order. */
    fun onLoadedComplete(): List<() -> Unit> {
        loaded = true
        return actions.toList().also { actions.clear() }
    }
}

/** Verified feed document (parsed values only; schema != 1 is rejected before this). */
data class Feed(val sequence: Long, val entries: List<FeedEntry>)

/** One applicable-able announcement with every language map intact. */
data class FeedEntry(
    val id: String,
    val important: Boolean,
    val from: LocalDate?,
    val until: LocalDate?,
    val distributions: List<String>?,
    val minVersion: String?,
    val maxVersion: String?,
    val titles: Map<String, String>,
    val summaries: Map<String, String>,
    val bodies: Map<String, String>,
    val link: String?,
) {
    fun localized(field: Map<String, String>, language: String): String =
        field[language] ?: field["en"] ?: field.toSortedMap().values.firstOrNull().orEmpty()

    fun toAnnouncement(language: String, today: LocalDate): Announcement = Announcement(
        id = id,
        title = localized(titles, language),
        body = localized(bodies, language).ifBlank { localized(summaries, language) },
        date = from ?: today,
        url = link,
        summary = localized(summaries, language),
        important = important,
    )
}

/** Parses the exact signed bytes; entries without id or title are dropped. */
fun parseAnnouncementFeed(raw: ByteArray): Feed? = runCatching {
    val root = JSONObject(String(raw, Charsets.UTF_8))
    // Schema must be the exact integer 1: optInt coerces "1" or 1.9 to 1 and would accept
    // malformed or future feeds that the fail-closed versioning must reject.
    val schema = root.opt("schema")
    if (schema !is Int || schema != 1) return null
    // Sequence is a required non-negative integer (schema 1). Missing, null, non-numeric or
    // fractional values fail closed instead of defaulting to 0 and entering the high-water mark.
    val sequence = when (val value = root.opt("sequence")) {
        is Int -> value.toLong()
        is Long -> value
        else -> return null
    }
    if (sequence < 0L) return null
    val arr = root.getJSONArray("announcements")
    val entries = mutableListOf<FeedEntry>()
    for (i in 0 until arr.length()) {
        val o = arr.optJSONObject(i) ?: continue
        val id = o.optNullableString("id")?.trim().orEmpty()
        val titles = textMap(o.optJSONObject("title"))
        if (id.isEmpty() || titles.isEmpty()) continue
        // JSONObject.optString turns an explicit JSON null into the literal "null"; normalize
        // null optional bounds to absent before parsing so they do not drop valid entries.
        val fromRaw = o.optNullableString("from").orEmpty()
        val untilRaw = o.optNullableString("until").orEmpty()
        val from = dateOrNull(fromRaw)
        val until = dateOrNull(untilRaw)
        // A non-blank but malformed date drops the entry fail-closed instead of turning it
        // into an unbounded announcement that never expires.
        if ((fromRaw.isNotBlank() && from == null) || (untilRaw.isNotBlank() && until == null)) continue
        entries += FeedEntry(
            id = id,
            important = o.optString("severity") == "important",
            from = from,
            until = until,
            distributions = o.optJSONArray("distribution")?.let { list ->
                (0 until list.length()).mapNotNull { j ->
                    if (list.isNull(j)) null else list.optString(j).takeIf { it.isNotBlank() }
                }
            },
            minVersion = o.optNullableString("minVersion")?.takeIf { it.isNotBlank() },
            maxVersion = o.optNullableString("maxVersion")?.takeIf { it.isNotBlank() },
            titles = titles,
            summaries = textMap(o.optJSONObject("summary")),
            bodies = textMap(o.optJSONObject("body")),
            link = o.optNullableString("link")?.takeIf { it.isNotBlank() }
                ?.let { runCatching { URL(it) }.getOrNull() }
                ?.takeIf { it.protocol == "https" }
                ?.toString(),
        )
    }
    Feed(sequence, entries)
}.getOrNull()

/** Entries that apply to this build right now, in file order (the first is the banner). */
fun applicableAnnouncements(
    feed: Feed,
    today: LocalDate,
    version: String,
    distribution: String,
): List<FeedEntry> = feed.entries.filter { e ->
    if (e.from != null && today.isBefore(e.from)) return@filter false
    if (e.until != null && today.isAfter(e.until)) return@filter false
    if (e.distributions != null && distribution !in e.distributions) return@filter false
    // Fail closed: with an unreadable build version we cannot prove a version-bound entry applies.
    if (version.isBlank() && (e.minVersion != null || e.maxVersion != null)) return@filter false
    if (version.isNotBlank()) {
        if (e.minVersion != null && compareVersions(version, e.minVersion) < 0) return@filter false
        if (e.maxVersion != null && compareVersions(version, e.maxVersion) > 0) return@filter false
    }
    true
}

/** Numeric component comparison like Sparkle/iOS `BankingVersion.compare`. */
fun compareVersions(a: String, b: String): Int {
    fun parts(s: String): List<Int> =
        s.trim().trimStart('v', 'V').split('.').map { part ->
            part.takeWhile { it.isDigit() }.toIntOrNull() ?: 0
        }
    val pa = parts(a)
    val pb = parts(b)
    for (i in 0 until maxOf(pa.size, pb.size)) {
        val cmp = pa.getOrElse(i) { 0 }.compareTo(pb.getOrElse(i) { 0 })
        if (cmp != 0) return cmp
    }
    return 0
}

private fun textMap(obj: JSONObject?): Map<String, String> {
    if (obj == null) return emptyMap()
    val out = mutableMapOf<String, String>()
    val keys = obj.keys()
    while (keys.hasNext()) {
        val key = keys.next()
        val value = if (obj.isNull(key)) continue else obj.optString(key)
        if (value.isNotBlank()) out[key] = value
    }
    return out
}

private fun JSONObject.optNullableString(key: String): String? =
    if (isNull(key)) null else optString(key)

private fun dateOrNull(value: String): LocalDate? =
    value.takeIf { it.isNotBlank() }?.let { runCatching { LocalDate.parse(it) }.getOrNull() }

/**
 * Signature check through the core's UniFFI export (`verify_hybrid_policy_signature`). Without
 * the native library nothing is trusted: an unverified announcement is never shown.
 */
fun verifyAnnouncements(payload: ByteArray, signature: ByteArray): Boolean = runCatching {
    val bindings = Class.forName("uniffi.girocrab_core.Girocrab_coreKt")
    val method = bindings.getMethod(
        "verifyHybridPolicySignature",
        ByteArray::class.java,
        ByteArray::class.java,
        List::class.java,
        ByteArray::class.java,
        List::class.java,
    )
    val edKeys = listOf(AnnouncementCenter.ED25519_PUBLIC_KEY)
    val pqKeys = emptyList<String>()
    val result = method.invoke(null, payload, signature, edKeys, null, pqKeys) as? Boolean
    result ?: false
}.getOrDefault(false)

/** Plain HTTPS GET without cookies, cache or identifier fields. */
private fun httpsGet(url: String, maxBytes: Int): ByteArray? = runCatching {
    val parsed = URL(url)
    require(parsed.protocol == "https")
    val connection = parsed.openConnection() as HttpsURLConnection
    try {
        connection.connectTimeout = 10_000
        connection.readTimeout = 10_000
        connection.useCaches = false
        connection.instanceFollowRedirects = false
        connection.setRequestProperty("Accept", "application/octet-stream")
        connection.inputStream.use { input ->
            val out = ByteArrayOutputStream()
            val buffer = ByteArray(8 * 1024)
            var total = 0
            while (true) {
                val read = input.read(buffer)
                if (read < 0) break
                total += read
                if (total > maxBytes) error("response too large")
                out.write(buffer, 0, read)
            }
            out.toByteArray()
        }
    } finally {
        connection.disconnect()
    }
}.getOrNull()
