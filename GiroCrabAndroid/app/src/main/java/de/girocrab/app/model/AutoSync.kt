package de.girocrab.app.model

/** Zeitplan und Rückstellung des automatischen Stillabgleichs; spiegelt iOS `AutoSync.swift`. */
object AutoSync {
    const val never = -1
    val hourOptions = listOf(0, 1, 2, 4, 6, 12, 24)
    const val scaBackOffHours = 24
    private const val tickDelaySeconds = 60L
    const val tickPeriodSeconds = 15L * 60

    fun scheduleKey(id: Long) = "sync.schedule.$id"
    fun attemptKey(id: Long) = "autoSync.attempt.$id"
    fun scaBlockKey(id: Long) = "autoSync.sca_block.$id"

    enum class Decision { Off, SkippedLocked, NotDue, Run }

    fun hours(stored: String?): Int = stored?.trim()?.toIntOrNull()?.coerceAtLeast(0) ?: 0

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

    fun label(hours: Int) = when (hours) {
        never -> "Nie"
        0 -> "Nur manuell"
        else -> if (hours == 1) "Jede Stunde" else "Alle $hours Stunden"
    }
}
