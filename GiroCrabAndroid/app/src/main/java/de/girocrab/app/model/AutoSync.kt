package de.girocrab.app.model

/** Zeitplan und Rückstellung des automatischen Stillabgleichs; spiegelt iOS `AutoSync.swift`. */
object AutoSync {
    const val never = -1
    val hourOptions = listOf(0, 1, 2, 4, 6, 12, 24)
    const val scaBackOffHours = 24
    const val tickDelaySeconds = 60L
    const val tickPeriodSeconds = 15L * 60

    fun scheduleKey(id: Long) = "sync.schedule.$id"
    fun attemptKey(id: Long) = "autoSync.attempt.$id"
    fun scaBlockKey(id: Long) = "autoSync.sca_block.$id"

    enum class Decision { Off, SkippedLocked, NotDue, Run }

    fun hours(stored: String?): Int = stored?.trim()?.toIntOrNull()?.coerceAtLeast(0) ?: 0

    /**
     * Gespeicherter Dialogwert aus `sync.schedule.<id>`: `-1` („Nie") bleibt erhalten, jeder
     * andere nicht-negative Wert ebenfalls (z. B. ein von iOS oder einer älteren Fassung
     * geschriebenes Intervall außerhalb von [hourOptions]); nur fehlende, unlesbare oder sonst
     * negative Werte fallen auf 0 („Nur manuell") zurück. iOS zeigt einen solchen Wert im Picker
     * als zusätzliche Option (`ConnectionsUI.swift`).
     */
    fun storedHours(raw: String?): Int =
        raw?.trim()?.toIntOrNull()?.let { if (it == never) never else it.coerceAtLeast(0) } ?: 0

    /** Auswahl im Zeitplan-Dialog: die festen Optionen plus ein gespeicherter Sonderwert. */
    fun scheduleOptions(stored: Int): List<Int> {
        val base = hourOptions + never
        return if (stored in base) base else base + stored
    }

    fun isDue(lastSyncUnix: Long?, lastAttemptUnix: Long?, hours: Int, nowUnix: Long): Boolean {
        if (hours <= 0) return false
        val last = listOfNotNull(lastSyncUnix, lastAttemptUnix).maxOrNull() ?: return true
        return nowUnix - last >= hours.toLong() * 3600
    }

    fun decide(
        hours: Int,
        isUnlocked: Boolean,
        lastSyncUnix: Long?,
        lastAttemptUnix: Long?,
        nowUnix: Long,
    ): Decision = when {
        hours <= 0 -> Decision.Off
        !isUnlocked -> Decision.SkippedLocked
        isDue(lastSyncUnix, lastAttemptUnix, hours, nowUnix) -> Decision.Run
        else -> Decision.NotDue
    }

    fun scaBackOffActive(blockedUnix: Long?, nowUnix: Long): Boolean =
        blockedUnix != null && blockedUnix > 0 && nowUnix - blockedUnix < scaBackOffHours * 3600L

    /**
     * Bankfehlercodes, die eine verlangte Freigabe melden: `0030` (TAN), `3956` (App-Freigabe
     * offen) und `SCA` (`SCA_NOT_ASKED` im Kern, wenn ein automatischer Abruf ohne Frage nichts
     * sendet). Sie sperren den Zugang im geplanten Pfad ebenfalls 24 h (iOS `AppModel+Sync.swift`).
     */
    private val scaBankCodes = setOf("SCA", "0030", "3956")

    fun isScaBankCode(code: String?): Boolean = code in scaBankCodes

    /** Der Tick läuft nur bei entsperrtem Tresor und ohne Abruf, Überweisung oder offenen Dialog. */
    fun canRunTick(
        vaultUnlocked: Boolean,
        backgroundLocked: Boolean,
        syncActive: Boolean,
        transferActive: Boolean,
        dialogOpen: Boolean,
    ): Boolean = vaultUnlocked && !backgroundLocked && !syncActive && !transferActive && !dialogOpen

    fun label(hours: Int) = when (hours) {
        never -> "Nie"
        0 -> "Nur manuell"
        else -> if (hours == 1) "Jede Stunde" else "Alle $hours Stunden"
    }
}
