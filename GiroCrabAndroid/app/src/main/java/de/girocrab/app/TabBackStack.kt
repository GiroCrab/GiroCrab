package de.girocrab.app

/**
 * Tracks visited main tabs so the Android system Back button navigates back through recent tabs
 * (and from [MainTab.Portfolio] back to [MainTab.Accounts], or any non-home tab back to
 * [MainTab.Bookings]) instead of immediately closing the app.
 */
object TabBackStack {
    private const val MAX_HISTORY = 20

    fun push(history: List<MainTab>, from: MainTab, to: MainTab): List<MainTab> {
        if (from == to) return history
        val next = if (history.lastOrNull() == from) history else history + from
        return if (next.size > MAX_HISTORY) next.takeLast(MAX_HISTORY) else next
    }

    /** Returns the next tab and remaining history on Back, or `null` if Back should exit the app. */
    fun pop(history: List<MainTab>, current: MainTab): Pair<MainTab, List<MainTab>>? {
        if (history.isNotEmpty()) {
            return history.last() to history.dropLast(1)
        }
        return when (current) {
            MainTab.Portfolio -> MainTab.Accounts to emptyList()
            MainTab.Bookings -> null
            else -> MainTab.Bookings to emptyList()
        }
    }
}
