package de.girocrab.app.security

// Der Bankabruf in den Typen der App.
//
// `SyncSession.start()`, `submitCode()`, `poll()`, `skip()` und `cancel()` sind in den UniFFI-Bindings
// `suspend`, also auf der JVM Methoden mit `Continuation` — die Reflexionsschicht der Lesepfade kann
// sie nicht treiben. Die generierte Session bekommt deshalb denselben dünnen Adapter wie die
// Überweisung ([CoreSyncRun] in NativeVault.kt), der jeden Schritt in diese Typen abbildet. Diese
// Typen sehen ViewModel, Oberfläche und Tests, sodass ein Fake die Zustandsmaschine ohne native
// Bibliothek fahren kann.

/**
 * Die Bankfrage im Abruf ist dieselbe Aufzeichnung wie in der Überweisung (`Challenge` im Kern:
 * Art, Titel, Text, TAN-Verfahren, Weiterleitung, photoTAN-Bild, Ablauf, Abfragetakt). Ein eigener
 * Typ mit denselben acht Feldern wäre eine zweite Wahrheit, ein anderer Name hier nur irreführend.
 */
typealias SyncChallenge = TransferChallenge

/**
 * Was ein abgeschlossener Abruf geändert hat (`SyncSummary` im Kern). Alle Zahlen kommen von dort —
 * die App zählt nichts nach.
 */
data class SyncSummary(
    val accountsUpdated: Int = 0,
    val transactionsImported: Int = 0,
    val transactionsCategorized: Int = 0,
    val transactionsSkippedArchived: Int = 0,
    val documentsImported: Int = 0,
    /** Dokumente, deren Inhalt schon im Tresor lag: nicht noch einmal gespeichert (#4111). */
    val documentsDuplicate: Int = 0,
    val securityTransactions: Int = 0,
    val holdings: Int = 0,
    val newAccounts: List<String> = emptyList(),
    val revokedAccounts: List<String> = emptyList(),
    /** `null` = Postfach nicht abgerufen (nicht fällig, aus oder fehlgeschlagen). */
    val postboxDocuments: Int? = null,
    /** Teile des Abrufs, die nicht gelaufen sind, je ein Text (Konten mit Namen). */
    val warnings: List<String> = emptyList(),
    /** Was der Nutzer dagegen tun kann (`warnings`); nennt kein Konto. */
    val hints: List<String> = emptyList(),
    /** Der Verlauf ist nur teilweise gelesen; der nächste Abruf setzt fort. */
    val historyIncomplete: Boolean = false,
    /**
     * Die Bank verlangte für mindestens einen Auftrag eine Freigabe, die ausgelassen wurde
     * (#1828, #1997): die 24-h-SCA-Sperre des Zeitplans bleibt bestehen bzw. wird neu gesetzt.
     */
    val approvalSkipped: Boolean = false,
) {

    /**
     * Die Zeile für die Meldung, aus den Zahlen des Kerns. `null`, wenn der Abruf nichts geändert
     * hat — dann sagt die Oberfläche „ohne neue Buchungen" statt „fertig" (§UI: kein Erfolg ohne
     * Inhalt).
     */
    fun describe(): String? {
        val parts = buildList {
            if (accountsUpdated > 0) {
                add("$accountsUpdated ${if (accountsUpdated == 1) "Konto" else "Konten"} aktualisiert")
            }
            if (transactionsImported > 0) {
                add("$transactionsImported neue ${if (transactionsImported == 1) "Buchung" else "Buchungen"}")
            }
            if (transactionsCategorized > 0) add("$transactionsCategorized kategorisiert")
            if (documentsImported > 0) {
                add("$documentsImported ${if (documentsImported == 1) "Dokument" else "Dokumente"}")
            }
            if (documentsDuplicate > 0) {
                add("$documentsDuplicate ${if (documentsDuplicate == 1) "Dublette" else "Dubletten"} übersprungen")
            }
            if (securityTransactions > 0) add("$securityTransactions Wertpapier-Umsätze")
            if (holdings > 0) add("$holdings Depotpositionen")
            postboxDocuments?.takeIf { it > 0 }?.let { add("$it Postfach-Dokumente") }
            if (newAccounts.isNotEmpty()) add("neue Konten: ${newAccounts.joinToString(", ")}")
            if (revokedAccounts.isNotEmpty()) {
                add("nicht mehr freigegeben: ${revokedAccounts.joinToString(", ")}")
            }
            if (transactionsSkippedArchived > 0) {
                add("$transactionsSkippedArchived für archivierte Konten")
            }
            if (historyIncomplete) add("Verlauf wird beim nächsten Abruf fortgesetzt")
        }
        return if (parts.isEmpty()) null else parts.joinToString(", ")
    }

    /** Die Zeile für die Meldung auch dann, wenn nichts kam — die Oberfläche braucht immer Text. */
    fun notice(): String = describe() ?: "Abruf beendet, ohne dass sich etwas geändert hat."

    /** Der Protokolleintrag: „Teilweise“ braucht auch den Grund und was der Nutzer tun kann (#1788). */
    fun logMessage(): String = (listOf(notice()) + warnings + hints).joinToString(" · ")
}

/** Fortschritt des Abrufs, ein Typ je `SyncStep` des Kerns. */
sealed interface SyncStep {

    data class NeedsChallenge(val challenge: SyncChallenge) : SyncStep

    /** Freigabe in der Bank-App steht aus; weiter abfragen. */
    data class StillWaiting(val challenge: SyncChallenge) : SyncStep

    data class Finished(val summary: SyncSummary) : SyncStep
}

/**
 * Ein laufender Abruf. Implementiert von [CoreSyncRun] über die generierten Bindings; Tests fahren
 * das ViewModel mit ihrer eigenen Implementierung.
 */
interface SyncRun : AutoCloseable {

    /**
     * True, sobald die Anmeldung durch ist und der Abruf läuft: eine Frage von hier an gilt einem
     * einzelnen Auftrag, den [skip] auslassen darf. Eine Anmeldefrage lässt sich nicht überspringen.
     */
    fun isFetching(): Boolean

    suspend fun start(): SyncStep

    suspend fun submitCode(code: String): SyncStep

    suspend fun poll(): SyncStep

    suspend fun skip(): SyncStep

    suspend fun cancel()
}
