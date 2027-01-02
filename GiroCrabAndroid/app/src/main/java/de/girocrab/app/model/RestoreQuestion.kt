package de.girocrab.app.model

import java.text.NumberFormat
import java.util.Locale

/** What a restore replaces in the open vault (`Vault::restore_preview`, #4049). */
data class RestorePreview(
    val needsConfirmation: Boolean = false,
    val accounts: Long = 0,
    val bookings: Long = 0,
    val categories: Long = 0,
    val rules: Long = 0,
    val tags: Long = 0,
    val documents: Long = 0,
    val other: Boolean = false,
    /** The state these figures belong to, for `restoreConfirmedBackup`. */
    val state: String = "",
)

/** Asked before a restore replaces [preview]; [changed]: the data changed after the first question. */
data class RestoreQuestion(val preview: RestorePreview, val changed: Boolean = false) {
    /** Same wording as RestoreConfirmation.swift; kinds without entries are left out. */
    val text: String
        get() = buildList {
            if (changed) add("Die Daten in diesem Tresor haben sich gerade geändert. Bitte bestätigen Sie erneut.\n")
            add("Diese Daten werden durch den Inhalt der Sicherung ersetzt:")
            listOf(
                "Konten" to preview.accounts,
                "Buchungen" to preview.bookings,
                "Kategorien" to preview.categories,
                "Regeln" to preview.rules,
                "Tags" to preview.tags,
                "Belege" to preview.documents,
            ).filter { it.second > 0 }.forEach { (name, count) ->
                add("$name: ${NumberFormat.getIntegerInstance(Locale.GERMANY).format(count)}")
            }
            if (preview.other) add("Weitere eigene Daten, z. B. Bankzugänge oder Vorlagen")
            add(
                "\nBank-Adressen dieses Geräts bleiben erhalten, gespeicherte PINs nur für Bankzugänge, " +
                    "die auch in der Sicherung stehen. Vorhandene Abrufintervalle pro Bankzugang werden " +
                    "aus der Sicherung übernommen. Fehlt für einen Zugang ein Intervall, gilt der " +
                    "bisherige globale Wert dieses Geräts.",
            )
        }.joinToString("\n")
}

/**
 * Restores through [restore], or returns the question to ask first: nothing is replaced then.
 * The core decides both (what there is to lose, and whether [confirmed] still is the state the
 * user was shown); a vault without own data is restored at once.
 */
internal fun restoreOrAsk(
    confirmed: String?,
    preview: () -> RestorePreview,
    restore: (state: String) -> Boolean,
): RestoreQuestion? {
    var state = confirmed
    var changed = false
    while (true) {
        if (state != null) {
            if (restore(state)) return null
            changed = true
        }
        val now = preview()
        if (now.needsConfirmation) return RestoreQuestion(now, changed)
        state = now.state
    }
}

