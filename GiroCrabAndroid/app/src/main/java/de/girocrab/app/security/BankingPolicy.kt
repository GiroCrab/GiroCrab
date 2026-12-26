package de.girocrab.app.security

import android.content.Context
import android.util.Base64
import android.util.Log
import de.girocrab.app.BuildConfig
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import java.net.URL
import javax.net.ssl.HttpsURLConnection
import org.json.JSONObject

/**
 * The rules of the signed "Sicherheitssperre" (docs/banking-policy.md), without Android: which
 * rules of a policy apply to this build and what follows from them. Same rules as on macOS,
 * Linux and Windows; this build's distribution is `android`.
 */
internal object BankingPolicyRules {
    const val DISTRIBUTION = "android"

    /** A build, and a successful online check, count for this long. */
    const val GRACE_SECONDS = 90L * 24 * 60 * 60

    data class Rule(
        val distributions: List<String>,
        val channels: List<String>?,
        val minimumVersion: String,
        val connectors: List<String>?,
    )

    data class Block(val all: Boolean = false, val connectorIds: List<String> = emptyList()) {
        val isBlocked: Boolean get() = all || connectorIds.isNotEmpty()
    }

    enum class Verdict { OPEN, BLOCKED, UNCHECKED }

    /** Numeric dotted comparison; anything after the first `-` is ignored. */
    fun versionLess(a: String, b: String): Boolean {
        fun parts(s: String) = s.substringBefore('-').split('.')
            .map { p -> p.takeWhile(Char::isDigit).toLongOrNull() ?: 0L }
        val (pa, pb) = parts(a) to parts(b)
        for (i in 0 until maxOf(pa.size, pb.size)) {
            val (x, y) = (pa.getOrElse(i) { 0L }) to (pb.getOrElse(i) { 0L })
            if (x != y) return x < y
        }
        return false
    }

    /** `0.8.0-beta.1` is a beta, any other suffix or a fourth part a nightly build. */
    fun channel(version: String): String = when {
        version.substringAfter('-', "").startsWith("beta") -> "beta"
        '-' in version || version.split('.').size >= 4 -> "nightly"
        else -> "stable"
    }

    /** Within `window` since the last check; a clock set back since then does not count as fresh. */
    fun isFresh(nowMs: Long, lastMs: Long, windowMs: Long): Boolean = (nowMs - lastMs) in 0 until windowMs

    /** What `rules` block for `version`. */
    fun block(rules: List<Rule>, version: String): Block {
        var all = false
        val ids = mutableListOf<String>()
        for (r in rules) {
            if (DISTRIBUTION !in r.distributions) continue
            if (r.channels != null && channel(version) !in r.channels) continue
            if (!versionLess(version, r.minimumVersion)) continue
            if (r.connectors.isNullOrEmpty()) all = true else ids += r.connectors
        }
        return Block(all, ids)
    }

    private fun withinGrace(sinceUnix: Long?, nowUnix: Long): Boolean =
        sinceUnix != null && (nowUnix - sinceUnix) in 0 until GRACE_SECONDS

    /**
     * `block` is what the newest verified policy says (null: none verifies, fail closed). Without
     * a block the build may contact banks while its own 90 days run, or for 90 days after the
     * last successful online check (`checkedUnix`); after that not until a check succeeds.
     */
    fun verdict(block: Block?, checkedUnix: Long?, buildUnix: Long?, nowUnix: Long): Verdict = when {
        block == null || block.all -> Verdict.BLOCKED
        // a policy that blocks some banks only says nothing current about the others
        !withinGrace(checkedUnix, nowUnix) && !withinGrace(buildUnix, nowUnix) -> Verdict.UNCHECKED
        block.isBlocked -> Verdict.BLOCKED
        else -> Verdict.OPEN
    }

    /** The whole stream, or null when it holds more than `limit` bytes (`readNBytes` needs Android 13). */
    fun readUpTo(input: InputStream, limit: Int): ByteArray? {
        val out = ByteArrayOutputStream()
        val buffer = ByteArray(8192)
        while (out.size() <= limit) {
            val n = input.read(buffer)
            if (n < 0) return out.toByteArray()
            out.write(buffer, 0, n)
        }
        return null
    }
}

/**
 * Fetches, verifies and keeps the banking policy and hands the result to the core
 * (`set_banking_block`), which refuses fetches, transfers and new logins while blocked. The
 * policy bundled at build time is the floor; a newer one is fetched before bank contact (at most
 * every 15 minutes) and kept in the app's private files. The file can only restrict.
 */
object BankingPolicy {
    private const val TAG = "BankingPolicy"
    private const val SOURCE =
        "https://raw.githubusercontent.com/GiroCrab/GiroCrab/main/policy/banking-policy.json"
    private const val FILE = "banking-policy.json"
    private const val MAX_BYTES = 64 * 1024
    private const val FRESH_MS = 15 * 60 * 1000L

    /** `BankingPolicy.publicKeys` (raw 32-byte Ed25519 keys, base64). */
    private val PUBLIC_KEYS = listOf("sy8puSCv1QXXl0hU5cYaPaaShIltXDIXiKLRXLuNW+A=")

    /** Optional ML-DSA-65 public keys (base64); enforced once populated. */
    private val PQ_PUBLIC_KEYS = emptyList<String>()

    private const val BLOCKED = "Diese Version darf wegen einer Sicherheitssperre keine Bank " +
        "abrufen. Bitte aktualisieren Sie GiroCrab."
    private const val UNCHECKED = "Sicherheitsprüfung nicht möglich. GiroCrab konnte nicht prüfen, " +
        "ob diese Version noch sicher mit Banken kommunizieren darf. Bitte später erneut versuchen " +
        "oder Verbindungen zu raw.githubusercontent.com erlauben."

    private class Signed(val json: ByteArray, val sig: ByteArray, val pq: ByteArray, val checked: Long?)

    private var context: Context? = null
    private var online: Signed? = null
    private var loaded = false
    private var lastCheckMs = 0L

    /** At app start: apply what is known, then check in the background. */
    fun init(appContext: Context) {
        synchronized(this) { context = appContext.applicationContext }
        apply()
        Thread({ refresh() }, "banking-policy").start()
    }

    private fun verified(s: Signed): Pair<Long, List<BankingPolicyRules.Rule>>? = try {
        val ok = uniffi.girocrab_core.verifyHybridPolicySignature(
            s.json, s.sig, PUBLIC_KEYS, s.pq.takeIf { it.isNotEmpty() }, PQ_PUBLIC_KEYS,
        )
        if (ok) parse(s.json) else null
    } catch (e: LinkageError) {
        null // no native core in this build: nothing can contact a bank either
    }

    private fun parse(json: ByteArray): Pair<Long, List<BankingPolicyRules.Rule>>? = try {
        val doc = JSONObject(String(json, Charsets.UTF_8))
        if (doc.getInt("schema") != 1) null else {
            val rules = doc.getJSONArray("rules")
            fun strings(o: JSONObject, key: String) = o.optJSONArray(key)?.let { a ->
                (0 until a.length()).map(a::getString)
            }
            doc.optLong("sequence", 0) to (0 until rules.length()).map { i ->
                val r = rules.getJSONObject(i)
                BankingPolicyRules.Rule(
                    strings(r, "distribution").orEmpty(), strings(r, "channels"),
                    r.getString("minimumVersion"), strings(r, "connectors"),
                )
            }
        }
    } catch (e: org.json.JSONException) {
        null
    }

    private fun bundled(ctx: Context): Signed? = try {
        fun asset(name: String) = ctx.assets.open(name).use { it.readBytes() }
        Signed(asset(FILE), asset("$FILE.sig"), runCatching { asset("$FILE.mldsa65.sig") }.getOrDefault(ByteArray(0)), null)
    } catch (e: java.io.IOException) {
        null
    }

    private fun store(ctx: Context) = File(ctx.filesDir, FILE)

    private fun load(ctx: Context): Signed? = try {
        val o = JSONObject(store(ctx).readText())
        fun bytes(key: String) = Base64.decode(o.optString(key), Base64.DEFAULT)
        Signed(bytes("json"), bytes("signature"), bytes("pq_signature"), o.getLong("checked"))
    } catch (e: Exception) {
        null
    }

    private fun save(ctx: Context, s: Signed): Boolean {
        fun b64(b: ByteArray) = Base64.encodeToString(b, Base64.NO_WRAP)
        val o = JSONObject().put("json", b64(s.json)).put("signature", b64(s.sig))
            .put("pq_signature", b64(s.pq)).put("checked", s.checked)
        // complete or not at all: a half-written file would count as "nothing stored"
        val tmp = File(ctx.filesDir, "$FILE.tmp")
        return runCatching {
            tmp.writeText(o.toString())
            check(tmp.renameTo(store(ctx))) { "rename failed" }
        }.isSuccess
    }

    private fun get(address: String): ByteArray? = try {
        val c = URL(address).openConnection() as HttpsURLConnection
        c.connectTimeout = 10_000
        c.readTimeout = 10_000
        c.instanceFollowRedirects = false
        c.useCaches = false
        try {
            if (c.responseCode != 200) null
            else c.inputStream.use { BankingPolicyRules.readUpTo(it, MAX_BYTES) }
        } finally {
            c.disconnect()
        }
    } catch (e: Exception) {
        null
    }

    /**
     * Fetches and verifies the policy unless the last successful check is younger than 15
     * minutes, then applies it. Blocks for the download: never on the main thread.
     */
    fun refresh() {
        val ctx = synchronized(this) { context } ?: return
        if (synchronized(this) { BankingPolicyRules.isFresh(System.currentTimeMillis(), lastCheckMs, FRESH_MS) }) return
        val json = get(SOURCE)
        val sig = get("$SOURCE.sig")
        if (json != null && sig != null) {
            val pq = if (PQ_PUBLIC_KEYS.isEmpty()) ByteArray(0) else get("$SOURCE.mldsa65.sig") ?: ByteArray(0)
            val fetched = Signed(json, sig, pq, System.currentTimeMillis() / 1000)
            synchronized(this) {
                val known = maxOf(current(ctx)?.let(::verified)?.first ?: 0L, 0L)
                val sequence = verified(fetched)?.first
                // an older file than the one known changes nothing
                if (sequence != null && sequence >= known) {
                    online = fetched
                    apply() // before the check counts: who finds it fresh must meet the new block
                    // not stored: the next call tries again instead of waiting 15 minutes
                    if (save(ctx, fetched)) lastCheckMs = System.currentTimeMillis()
                }
            }
        }
        apply()
    }

    /** The newest verified policy: the stored one unless the bundled one is newer. */
    private fun current(ctx: Context): Signed? {
        if (!loaded) {
            loaded = true
            online = load(ctx)?.takeIf { verified(it) != null }
        }
        val floor = bundled(ctx)
        val stored = online ?: return floor
        val floorSequence = floor?.let(::verified)?.first ?: return stored
        return if ((verified(stored)?.first ?: -1L) >= floorSequence) stored else floor
    }

    /** Applies what is known now to the core's banking gate. Never touches the network. */
    @Synchronized
    fun apply() {
        val ctx = context ?: return
        try {
            val policy = current(ctx)
            val block = policy?.let(::verified)?.second?.let {
                BankingPolicyRules.block(it, BuildConfig.VERSION_NAME)
            }
            val now = System.currentTimeMillis() / 1000
            when (BankingPolicyRules.verdict(block, policy?.checked, BuildConfig.BUILD_UNIX, now)) {
                BankingPolicyRules.Verdict.OPEN -> uniffi.girocrab_core.clearBankingBlock()
                BankingPolicyRules.Verdict.UNCHECKED ->
                    uniffi.girocrab_core.setBankingBlock(true, emptyList(), UNCHECKED)
                BankingPolicyRules.Verdict.BLOCKED -> uniffi.girocrab_core.setBankingBlock(
                    block?.all ?: true, block?.connectorIds.orEmpty(), BLOCKED,
                )
            }
        } catch (e: LinkageError) {
            Log.w(TAG, "native core not available; banking policy not applied")
        }
    }
}
