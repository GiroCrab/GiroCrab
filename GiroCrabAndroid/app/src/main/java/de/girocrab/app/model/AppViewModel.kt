package de.girocrab.app.model

import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import androidx.annotation.MainThread
import androidx.core.content.FileProvider
import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import de.girocrab.app.security.BankingPolicy
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.ManagedVault
import de.girocrab.app.security.CoreBuiltinMerchant
import de.girocrab.app.security.CoreFileImportPreview
import de.girocrab.app.security.CoreMergeStats
import de.girocrab.app.security.NativeVaultOpener
import de.girocrab.app.security.CoreRecurringSeries
import de.girocrab.app.security.CoreTagTotal
import de.girocrab.app.security.BatchTransferRequest
import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.PayeeCheck
import de.girocrab.app.security.TransferCancel
import de.girocrab.app.security.TransferChallenge
import de.girocrab.app.security.TransferOutcome
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferStep
import de.girocrab.app.security.TransferTemplate
import de.girocrab.app.security.TransferUnknown
import de.girocrab.app.security.StandingOrderAction
import de.girocrab.app.security.StandingOrderRequest
import de.girocrab.app.security.CollectionItem
import de.girocrab.app.security.DebitFile
import de.girocrab.app.security.DirectDebitRequest
import de.girocrab.app.security.SyncChallenge
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.SyncStep
import de.girocrab.app.security.SyncSummary
import de.girocrab.app.ui.screens.BatchTransferDraft
import de.girocrab.app.ui.screens.CollectionLineDraft
import de.girocrab.app.ui.screens.MAX_FILE_IMPORT_BYTES
import de.girocrab.app.ui.screens.SepaTransferDraft
import de.girocrab.app.ui.screens.StandingOrderDraft
import de.girocrab.app.ui.screens.StreamCoreTotals
import de.girocrab.app.ui.screens.depotHistoryCurrency
import de.girocrab.app.ui.screens.formatFileImportNotice
import de.girocrab.app.ui.screens.isValidIban
import de.girocrab.app.ui.screens.resolveInitialImportTarget
import de.girocrab.app.ui.screens.validateFileImportSize
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.util.Base64
import java.util.Locale
import java.time.LocalDate
import java.time.YearMonth
import java.time.temporal.ChronoUnit
import kotlin.math.abs
import kotlin.math.roundToLong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.girocrab_core.CoreException
import uniffi.girocrab_core.CategoryRole as CoreCategoryRole
import uniffi.girocrab_core.fintsBuiltinProductIdAvailable
import uniffi.girocrab_core.TransactionSplitInput as CoreSplitInput
import uniffi.girocrab_core.ManualBookingSetup as CoreManualBookingSetup
import uniffi.girocrab_core.LoanSetup as CoreLoanSetup
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.RuleSkips as CoreRuleSkips
import uniffi.girocrab_core.SyncLogFilter as CoreSyncLogFilter
import uniffi.girocrab_core.SyncLogOutcome as CoreSyncLogOutcome
import uniffi.girocrab_core.SyncLogSource as CoreSyncLogSource
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

enum class VaultState { Locked, Demo, Own }

/** Structured kind of the last [AppUiState.transferDone] line, for state-driven UI cleanup. */
enum class TransferDoneKind { SingleSuccess }

/**
 * „Automatischer Abruf" eines Zugangs (iOS `AutoSync`): angezeigter Name und gespeicherte Stunde
 * im Tresor (`sync.schedule.<id>`, fehlt = 0 = nur manuell; -1 = nie).
 */
data class SyncSchedule(
    val connectionId: Long,
    val displayName: String,
    val stored: Int,
)

/** How far a direct-debit run with several `pain.008` files has got (`done` files are through). */
data class DebitProgress(val done: Int, val total: Int)

/**
 * 4.8a: Händler-Historie zur offenen Buchung (`merchant_history`). [bookingId] und [merchantKey]
 * halten eine späte Antwort davon ab, an einer anderen Buchung oder als leere Karte zu erscheinen;
 * ein Fehler steht in [error] statt in einer stillen Null.
 */
data class MerchantHistoryState(
    val bookingId: String,
    val merchantKey: String,
    val history: MerchantHistory? = null,
    val loading: Boolean = false,
    val error: String? = null,
)

/**
 * 4.8b: Logo der offenen Händler-Domain (`fetch_logo`). [domain] hält eine späte Antwort von
 * einer inzwischen anderen Domain fern; [error] ist nur ein echter Kernfehler. `bytes == null`
 * ohne Fehler heißt: Online-Logos sind aus, es gibt kein Logo oder ein Negativ-Cache ist frisch.
 */
data class MerchantLogoState(
    val domain: String,
    val bytes: ByteArray? = null,
    val loading: Boolean = false,
    val error: String? = null,
) {
    // ByteArray equality is identity by default: identical bytes re-fetched after a cache clear
    // would look "changed" and defeat StateFlow conflation/Compose equality (#926).
    override fun equals(other: Any?): Boolean =
        other is MerchantLogoState && domain == other.domain &&
            bytes.contentEquals(other.bytes) && loading == other.loading && error == other.error

    override fun hashCode(): Int {
        var result = domain.hashCode()
        result = 31 * result + (bytes?.contentHashCode() ?: 0)
        result = 31 * result + loading.hashCode()
        result = 31 * result + (error?.hashCode() ?: 0)
        return result
    }

    override fun toString(): String =
        "MerchantLogoState(domain=$domain, bytes=${bytes?.size}B, loading=$loading, error=$error)"
}
/** 4.1a: Ein Leseergebnis der Dokumentliste samt Zählern und Konto-Menüs. */
private data class DocumentsRead(
    val documents: List<DocumentInfo>,
    val unseen: Int,
    val accountIds: List<Long>,
    val connectionIds: List<Long>,
)

data class AppUiState(
    val vaultState: VaultState = VaultState.Locked,
    /** True once the own vault may contain real data; demo must then never overwrite it. */
    val vaultMayHoldRealData: Boolean = false,
    val loading: Boolean = false,
    /** A write through the core plus the reload behind it is running (#1430). */
    val saving: Boolean = false,
    /** A user-initiated metal/asset price refresh is running. */
    val assetPriceRefreshing: Boolean = false,
    val privacyMode: Boolean = false,
    /**
     * #1428 (2.5): the app left the foreground. The vault stays open and the data stays loaded —
     * only the window has to be unlocked again. Distinct from [VaultState.Locked], which means
     * there is no vault content at all.
     */
    val backgroundLocked: Boolean = false,
    val data: VaultSnapshot = VaultSnapshot(),
    val scope: Scope = Scope.All,
    val search: String = "",
    val filter: BookingFilter = BookingFilter(),
    /** Category that the current search text itself selected; cleared again when the text stops naming it. */
    val searchAppliedCategoryId: String? = null,
    /** Ausdrücklich gewählte Buchungs-Ids der Mehrfachauswahl (Long-Press in der Liste). */
    val selectedBookingIds: Set<String> = emptySet(),
    val error: String? = null,
    /** Erfolgsmeldung (z. B. Korrekturbuchung), die nicht als Fehler gerendert wird. */
    val notice: String? = null,
    /** Die Domain in [notice], damit der Datenschutzmodus sie noch beim Anzeigen verdecken kann. */
    val noticeDomain: String? = null,
    /**
     * 4.5a: Ids, die „Alle als gelesen“ im Kern markiert hat — die Snackbar der Buchungsliste
     * bietet damit `set_checked_for_ids(ids, false)` als Rücknahme an.
     */
    val undoCheckedIds: List<String> = emptyList(),
    val language: String = "de",
    /** Signierte, geprüfte Projekt-Mitteilungen, die für diesen Bau gerade gelten. */
    val announcements: List<Announcement> = emptyList(),
    val announcementsEnabled: Boolean = true,
    val dismissedAnnouncementIds: Set<String> = emptySet(),
    /** #789: false = GiroCrab's built-in FinTS registration (no product ID asked). */
    val useOwnFintsId: Boolean = false,
    /**
     * Die Bankzugänge des Tresors (Stufe 3), gelesen über `list_bank_connections`; leer im Demo und
     * solange nichts gelesen wurde. Sie stehen nicht im Speicherabzug.
     */
    val bankConnections: List<BankConnection> = emptyList(),
    /**
     * 4.5b: Ids der Konten, die manuelle Buchungen annehmen (`list_offline_account_ids`). Leer im
     * Demo-Modus und solange der Kern nicht gelesen wurde — der Editor blendet sich dann aus.
     */
    val offlineAccountIds: Set<Long> = emptySet(),
    /** „TAN-Verfahren" des Zugangs, dessen Dialog offen ist (#2047); null = kein Dialog. */
    val tanChoice: TanChoice? = null,
    /** „Automatischer Abruf" des Zugangs, dessen Dialog offen ist; null = kein Dialog. */
    val syncSchedule: SyncSchedule? = null,
    /** Wiederkehrende Zahlungen aus dem Kern (`list_recurring`); leer in der Demo. */
    val recurring: List<CoreRecurringSeries> = emptyList(),
    val recurringError: String? = null,
    /**
     * 4.5: eine Serienentscheidung wird noch geschrieben und die Serienliste danach neu gelesen.
     * Solange bleibt die Turnusauswahl gesperrt, damit kein Klick gegen die alte Liste läuft.
     */
    val recurringPending: Boolean = false,
    /** Wechsel des Tresors oder der Demo: stößt das Laden der wiederkehrenden Zahlungen an. */
    val recurringEpoch: Int = 0,
    /** Einstellungen › Händler (aus dem Kern, nur im eigenen Tresor). */
    val merchantEnabled: Boolean = false,
    val merchantBuiltin: List<CoreBuiltinMerchant> = emptyList(),
    val merchantCustomNames: List<String> = emptyList(),
    val merchantError: String? = null,
    /** Abrufprotokoll aus dem eigenen Tresor (#238); leer in der Demo. Meldungen sind kernbereinigt. */
    val syncLog: List<SyncLogEntry> = emptyList(),
    val syncLogError: String? = null,
    /** Zählt erfolgreiche Protokoll-Schreibvorgänge; ein offenes Abrufprotokoll liest danach neu. */
    val syncLogRevision: Int = 0,
    /**
     * Der laufende Abruf (Stufe 3.2): Bank-Roundtrip, TAN-Warten oder eine Frage während des
     * Abrufs. Getrennt von [saving], weil ein Abruf auch auf eine Freigabe in der Bank-App wartet.
     */
    val syncBusy: Boolean = false,
    /** Der Zugang, für den die Oberfläche die PIN abfragt; null = kein Dialog. */
    val syncPinFor: BankConnection? = null,
    /** Die Bank will einen Code, eine Freigabe in ihrer App oder eine Weiterleitung. */
    val syncChallenge: SyncChallenge? = null,
    /** Die Anmeldung ist durch: eine Frage gilt jetzt einem Auftrag, den man auslassen darf. */
    val syncFetching: Boolean = false,
    /**
     * Der letzte Poll scheiterte am Netz: der Lauf wartet weiter und fragt im nächsten Takt
     * erneut, statt die Freigabe abzubrechen ([CoreException.Network]).
     */
    val syncRetrying: Boolean = false,
    /** Eine Zeile zum letzten Abruf, aus den Zahlen des Kerns ([SyncSummary.notice]). */
    val syncNotice: String? = null,
    /** Teile des Abrufs, die nicht gelaufen sind — sichtbar, nicht nur im Log. */
    val syncWarnings: List<String> = emptyList(),
    val fintsProductId: String = "",
    /** Wahr, wenn dieser Bau die offizielle GiroCrab-Registrierung einbindet (CI-/Eigen-Bauten: falsch). */
    val fintsBuiltinAvailable: Boolean = false,
    /**
     * Die Einstellungen des Tresors (#1430), wie der Kern sie führt — leer im Demo und solange
     * nichts gelesen wurde. Geheimnisse kommen ohne Wert an; den holt nur `getSetting`.
     */
    val settings: List<VaultSetting> = emptyList(),
    /**
     * The rule draft's matches as the core reports them (`preview_rule`, at most
     * [AppViewModel.PREVIEW_LIMIT]). Empty in demo, which has no core to ask (#1880).
     */
    val rulePreview: List<Booking> = emptyList(),
    val rulePreviewLoading: Boolean = false,
    /**
     * Bekannte Empfänger aus dem Kern (#2401): Buchungen und Daueraufträge, in der Reihenfolge des
     * Kerns. Leer im Demo-Modus — dort gibt es keinen eigenen Tresor, das Formular rechnet dann aus
     * den Demodaten.
     */
    val knownRecipients: List<KnownRecipient> = emptyList(),
    /**
     * Einmalig angebotener recovery key nach dem Anlegen eines Tresors (#1472). Nur im
     * ViewModel-Speicher, nie im Bundle — Activity-Rekreation darf den Dialog nicht verlieren,
     * aber auch keine Schlüsselkopie in saved state schreiben. ACK löscht ihn.
     */
    val recoveryKey: String? = null,
    /**
     * Die Periodensummen der Auswertung über den Kern (`cashflow_by_period`), eine Zeile pro
     * Monat im Format `JJJJ-MM`; leer im Demo-Modus — dort rechnet die Oberfläche selbst aus den
     * Demodaten.
     */
    /**
     * Einnahmen/Ausgaben der Buchungsansicht aus `selection_flow` des Kerns; `null` in der Demo
     * und solange kein Ergebnis vorliegt — dann rechnet die Oberfläche weiter lokal (#3148).
     */
    val flowTotals: FlowTotals? = null,
    /**
     * 4.8a: Händler-Historie der offenen Buchung aus `merchant_history`; `null` = keine Buchung
     * offen oder Detail geschlossen. Im Demo-Modus bleibt sie leer.
     */
    val merchantHistory: MerchantHistoryState? = null,
    /**
     * 4.8b: Logo der zuletzt angefragten Händler-Domain aus `fetch_logo`; `null` = keine Buchung
     * offen oder keine Domain. Im Demo-Modus bleibt es leer.
     */
    val merchantLogo: MerchantLogoState? = null,
    /** Zählt Händler-Schreibzugriffe (Domain-Override); der Detail-Effekt lädt Logo/Historie neu. */
    val merchantSettingsRevision: Int = 0,
    /**
     * 4.1a: Dokumentliste aus `list_all_documents` mit dem zuletzt geladenen Filter. Leer im Demo
     * und solange nichts gelesen wurde.
     */
    val documents: List<DocumentInfo> = emptyList(),
    /** Ungelesene Dokumente für das Abzeichen (`unseen_document_count`), 0 im Demo. */
    val unseenDocuments: Int = 0,
    /** Wahr, solange der Kern die Dokumentliste liest. */
    val documentsLoading: Boolean = false,
    /** Warum die Dokumentliste nicht gelesen werden konnte; `null` = kein Fehler. */
    val documentsError: String? = null,
    /** Konten mit mindestens einem Dokument (`document_account_ids`). */
    val documentAccountIds: List<Long> = emptyList(),
    /** Konten, die der gewählte Verbindungsfilter zählt (`document_connection_account_ids`). */
    val documentConnectionAccountIds: List<Long> = emptyList(),
    /**
     * Verbindung, für die [documentConnectionAccountIds] zuletzt erfolgreich gelesen wurde;
     * `null`, solange kein erfolgreicher Leselauf für eine Verbindung vorliegt. Schützt die
     * Konto-Validierung im Screen vor veralteten und fehlgeschlagenen Läufen (#3602 follow-up).
     */
    val documentConnectionAccountIdsFor: Long? = null,
    /** Generation des letzten erfolgreichen Dokumenten-Leselaufs; nur dann wird validiert. */
    val documentsLoadedGen: Int = 0,
    /** Wahr, solange die Kernabfrage für [flowTotals] läuft — kein dauerhaftes „Lädt …" nach Fehler. */
    val flowTotalsLoading: Boolean = false,
    /**
     * `shown_cents` der kategorie-/tag-gefilterten Kernabfrage je Buchungs-Id (#3148), solange
     * ein solcher Filter aktiv ist; `null` = keine gefilterte Abfrage (dann gilt der Snapshot-Wert).
     * Die Liste ersetzt damit den Betrag des tatsächlich gefilterten Splitteils, statt lokal zu raten.
     */
    val splitShownCents: Map<String, Long>? = null,
    /** Kategorie-Vorschläge aus der Buchungshistorie (`suggest_categories`, #664), nach Buchungs-Id. */
    val categorySuggestions: Map<String, BookingCategorySuggestion> = emptyMap(),
    val analyticsCashflow: List<PeriodCashflow> = emptyList(),
    /** Tag-Summen aus dem Kern (`tag_totals`), inklusive Splitteilen und Erstattungsrollen. */
    val analyticsTagTotals: List<CoreTagTotal> = emptyList(),
    /**
     * Die Kategoriebeträge der Auswertung über den Kern (`list_categories_filtered_amount`),
     * positiv und über den gewählten Zeitraum; die Zeile mit `id == ""` sind die unkategorisierten
     * Ausgaben (Drill-down wie bisher mit `null`); leer im Demo-Modus.
     */
    val analyticsCategoryAmounts: List<CategoryAmount> = emptyList(),
    /**
     * Monatsaggregat für die Budgetnutzung (`list_categories_filtered_amount` über den laufenden
     * Monat): Schlüssel = Kategorie-Id, Wert = positiver Betrag; leer im Demo-Modus
     * (# CodeRabbit #3189 review).
     */
    val analyticsBudgetUsage: Map<String, Long> = emptyMap(),
    /**
     * Monatsbudgets mit Verbrauch aus dem Kern (`list_category_budget_progress`), tresorweit ohne
     * Kontoauswahl — wie die Budgetkarte in iOS (`PlanningUI.swift`). Leer im Demo-Modus.
     */
    val analyticsBudgetProgress: List<CoreCategoryBudgetProgress> = emptyList(),
    /**
     * KPI-Anteile einer ausdrücklich angefragten Buchungsauswahl (`booking_kpi_shares`); `null`,
     * solange keine Auswahl geladen wurde. Die Auswahl-UI folgt in einem eigenen PR.
     */
    val selectionKpi: SelectionKpi? = null,
    /** Zuletzt geladener Auswertungszeitraum in Monaten (# CodeRabbit #3189 review). */
    val analyticsMonths: Int = 6,
    /** Wahr, solange ein eigener-Tresor-Reload läuft — der Screen zeigt Ladezustand statt Nullen. */
    val analyticsLoading: Boolean = false,
    /**
     * Monatskopf und Top-Kategorien der Buchungsansicht aus dem Kern (#3148): Monatssummen aus
     * `cashflow_by_period` und Kategoriebeträge aus `list_categories_filtered_amount`.
     * `null` = keine Kernantwort (auch im Demo-Modus) — nie Ersatzsummen aus Rohbeträgen.
     */
    val streamCoreTotals: StreamCoreTotals? = null,
    /** Wahr, solange die Kernabfrage für [streamCoreTotals] läuft. */
    val streamCoreTotalsLoading: Boolean = false,
    /** Steigt bei jeder Übernahme eines eigenen Tresor-Handles; UI-Drafts werden daran gebunden. */
    val vaultSession: Int = 0,
    /**
     * Stable identity of the open own vault, derived from its canonical file path. Unlike
     * [vaultSession], it is identical after process death for the same vault and different for a
     * replacement vault, so saved drafts can be scoped to the vault that created them.
     */
    val currentVaultKey: String? = null,
    /** Steigt bei Tresorübernahme und nach jedem Bank-Schreibzugriff; der Screen-Effekt lädt neu. */
    val analyticsEpoch: Int = 0,
    /** Echter Depot-Wertverlauf aus dem Kern (`depot_value_history_aggregate`, #3927). */
    val depotHistory: List<DepotValuePoint> = emptyList(),
    /** Gewähltes Zeitfenster in Tagen; `null` = Depotkarte nicht sichtbar, kein Kern-Abruf. */
    val depotHistoryDays: Int? = null,
    /** Scope, für den die angezeigte Depot-Historie geladen wurde; Wechsel leert sie sofort. */
    val depotHistoryScopeKey: String? = null,
    /** Währung der geladenen Depot-Historie (EUR bei Aggregaten gemischter Währungen). */
    val depotHistoryCurrency: String = "EUR",
    /** 4.7: crypto positions loaded from the core's crypto accounts. */
    val cryptoPositions: List<CryptoPositionRow> = emptyList(),
    val cryptoLoading: Boolean = false,
    val cryptoRefreshing: Boolean = false,
    val cryptoError: String? = null,
    /** #3927: total wealth history across all counted accounts/items. */
    val wealthHistory: List<WealthHistoryPointRow> = emptyList(),
    val wealthHistoryOther: List<CurrencyWealthHistoryRow> = emptyList(),
    val wealthHistoryLoading: Boolean = false,
    val wealthHistoryError: String? = null,
    /** Open tangible-asset history dialog (4.7). */
    val assetHistoryItemId: String? = null,
    val assetHistoryName: String = "",
    val assetHistoryPoints: List<AssetHistoryPoint> = emptyList(),
    val assetHistoryLoading: Boolean = false,
    val assetHistoryError: String? = null,
    /** 4.7: per-depot detail lists for the currently selected single depot. */
    val depotDetailsAccountId: String? = null,
    val depotSecurityTransactions: List<SecurityTransactionRow> = emptyList(),
    val depotValuePositions: List<ValuePositionRow> = emptyList(),
    val depotSavingsPlans: List<SavingsPlanRow> = emptyList(),
    /** 4.7: lookback in months for the depot savings-plan recognition. */
    val depotSavingsMonths: Int = 12,
    val depotDetailsLoading: Boolean = false,
    val depotDetailsError: String? = null,
    /** 4.7: classification override dialog for one holding. */
    val classificationHoldingId: String? = null,
    val classificationAccountId: Long? = null,
    val classificationKey: String? = null,
    val classificationAssetClass: String = "",
    val classificationAssetClassSource: String = "",
    val classificationInstrument: String = "",
    val classificationInstrumentSource: String = "",
    val classificationLoading: Boolean = false,
    val classificationError: String? = null,
    /** What the last `apply_rule` from the editor changed; null until one ran. */
    val ruleApplied: Int? = null,
    /** Why that apply left matching bookings alone ("3 gesplittet, …", #2376); null = nothing or not asked. */
    val ruleSkipped: String? = null,
    /**
     * The core id of the rule the editor last saved. The editor adopts it, so a second apply or a
     * save edits that rule instead of creating a second one (#2309 review).
     */
    val ruleSavedId: String? = null,
    /**
     * Why the preview has no answer (an unfinished regex, a rule the core refuses). Kept apart from
     * [error]: the preview runs on every keystroke, and a half-typed pattern is not an app failure.
     */
    val rulePreviewError: String? = null,

    /** A transfer is running: bank roundtrip, TAN wait or polling. */
    val transferBusy: Boolean = false,
    /** The bank wants a code, a push approval or a redirect before the order goes out. */
    val transferChallenge: TransferChallenge? = null,
    /** Name check (Verification of Payee): the recipient did not confirm. */
    val transferPayee: PayeeCheck? = null,
    /** SEPA Instant was declined; nothing was sent and the draft stays in the form. */
    val transferInstantDeclined: String? = null,
    /** The order may have been executed and the result is unknown — never resend it. */
    val transferUnknown: TransferUnknown? = null,
    /** A cancellation the bank did not confirm; `cancel` again re-checks before anything is resent. */
    val transferCancelNotice: TransferCancel? = null,
    /**
     * The bank took the order but the core could not store the booking. Own field instead of
     * [error]: the reload after the transfer clears the error line, and this one has to stay (#2311).
     */
    val transferSentNotBooked: String? = null,
    /** One line about the last finished transfer. */
    val transferDone: String? = null,
    /**
     * Monotonic counter for finished payments. The demo reuses the same constant [transferDone]
     * string synchronously, so the screen keys its draft-clearing effect on this instead and a
     * repeated identical demo transfer still clears the retained draft.
     */
    val transferDoneSeq: Int = 0,
    /**
     * Whether [transferDone] belongs to a standing order. The screen clears only that kind's
     * retained draft, so finishing one payment does not discard the other's unfinished draft.
     */
    val transferDoneIsStanding: Boolean = false,
    /**
     * The open transfer run is a standing order: success and failure lines say "Dauerauftrag", and
     * the unknown/cancel dialogs do not call it an Überweisung.
     */
    val transferIsStanding: Boolean = false,
    /** Saved transfer templates (`list_transfer_templates`), loaded when the form opens. */
    val transferTemplates: List<TransferTemplate> = emptyList(),
    /** Structured kind of [transferDone], so the UI does not match on message wording. */
    val transferDoneKind: TransferDoneKind? = null,

    /** Direct-debit collection sheet open (`CollectionSheet` in iOS). */
    val collectionOpen: Boolean = false,
    /** The creditor account the collection sheet works on (`Account.id`). */
    val collectionAccountId: String? = null,
    /** `pain.008` files the core built for the current collection draft (`build_collection_files`). */
    val collectionFiles: List<DebitFile> = emptyList(),
    /** Due date (`YYYY-MM-DD`) the current files were built for; null while editing lines. */
    val collectionDue: String? = null,
    /** Creditor id of [collectionAccountId] as the vault stores it; null = not read yet. */
    val creditorId: String? = null,
    /** Message shown inside the collection sheet — a core refusal stays there, not in a snackbar. */
    val collectionError: String? = null,
    /** A core roundtrip of the collection sheet (build files, mark collected) runs. */
    val collectionBusy: Boolean = false,
    /** While files are submitted one after the other: done and total files. */
    val debitProgress: DebitProgress? = null,
    /**
     * The batch-transfer sheet's draft, kept in ViewModel memory only. It is deliberately never
     * written to saved state: recipient names, IBANs, amounts and purposes must not live in the
     * plaintext process-death bundle outside the encrypted vault. Recreating the ViewModel after
     * process death therefore starts a fresh sheet, the intentional privacy tradeoff that
     * supersedes retaining the draft across process death (round-4 findings 1254/1274).
     */
    val batchDraft: BatchTransferDraft? = null,
    /**
     * The lines the user edited in the open collection sheet, kept in ViewModel memory (not saved
     * state). A failed submission or a recreated composition returns to the entered amounts,
     * purposes and inclusion choices instead of mandate defaults, without putting payment data
     * into saved state.
     */
    val collectionLines: List<CollectionLineDraft>? = null,
    /** Due date chosen in the open collection sheet; ViewModel memory only, like [collectionLines]. */
    val collectionDraftDue: LocalDate? = null,
    /**
     * Accounts whose collection submission ended with an unknown bank outcome. Their sheet must
     * not fall back to the selected default lines or build/submit again until the user confirms
     * checking the bank; clearing [collectionLines] alone would show [CollectionSheet]'s defaults.
     * Memory only and cleared by an explicit confirmation, a lock or a replacement with a
     * different vault; a temporary demo visit keeps the markers for the retained vault session.
     */
    val collectionUncertainAccountIds: Set<String> = emptySet(),
    /** Accounts whose terminal debit result is still being reconciled with the vault. */
    val collectionReconcilingAccountIds: Set<String> = emptySet(),
    /** True only after the persisted uncertain-collection locks loaded for this vault. */
    val collectionLocksLoaded: Boolean = false,
) {
    val demoActive get() = vaultState == VaultState.Demo
    val isUnlocked get() = vaultState != VaultState.Locked

    /** Wahr, sobald mindestens eine Buchung ausgewählt ist. */
    val selectionActive get() = selectedBookingIds.isNotEmpty()
    /** Wie iOS `AppModel+Selection.isMultiSelection`: erst ab zwei ausgewählten Buchungen. */
    val isMultiSelection get() = selectedBookingIds.size > 1

    val selectedAccountId get() = (scope as? Scope.OneAccount)?.accountId

    /** The user's own choices behind the open classification dialog; null = automatic. */
    val classificationAssetClassOverride: String?
        get() = classificationAssetClass.takeIf { it.isNotBlank() && classificationAssetClassSource == "USER" }
    val classificationInstrumentOverride: String?
        get() = classificationInstrument.takeIf { it.isNotBlank() && classificationInstrumentSource == "USER" }

    val scopedAccountIds: Set<String>
        get() = when (val s = scope) {
            Scope.All -> data.accounts.map { it.id }.toSet()
            is Scope.Group -> data.accounts.filter { it.groupId == s.groupId }.map { it.id }.toSet()
            is Scope.OneAccount -> setOf(s.accountId)
        }

    val totalBalanceCents get() = data.accounts.filter { it.id in scopedAccountIds }.sumOf { it.balanceCents }
}

/**
 * Outcome of one offline account creation attempt, kept in the ViewModel so a composition
 * recreated by rotation still observes the completion of the submission it restored.
 */
data class OfflineAccountCreation(val token: Int, val success: Boolean)

/**
 * Vault-identity-scoped namespace for saveable offline account sheet drafts. The holder holding
 * the draft is backed by the Activity's saved instance state, so it survives process death, while
 * [AppUiState.vaultSession] restarts at 0 and can reach session 1 again after unlocking a
 * different vault. Keying the draft by the canonical path of the open vault keeps a draft for the
 * same vault reachable after process death (the user returns to the visible sheet and its draft),
 * while a replacement vault gets a different key and can never read or submit the old draft.
 */
object OfflineAccountDraftScope {
    /** Stable per-vault identity derived from its canonical path; unchanged across process death. */
    fun vaultKey(canonicalVaultPath: String): String {
        val digest = MessageDigest.getInstance("SHA-256")
            .digest(canonicalVaultPath.toByteArray(Charsets.UTF_8))
        return digest.joinToString("") { (it.toInt() and 0xff).toString(16).padStart(2, '0') }
    }

    /**
     * Full draft scope: the canonical path hash plus the persisted instance id of the vault file.
     * A replacement vault can reuse the same canonical path after the device key is invalidated;
     * rotating the instance id on replacement gives it a different scope while reopening the
     * original vault keeps the same scope and restores its draft.
     */
    fun instanceKey(canonicalVaultPath: String, instanceId: String): String {
        val base = vaultKey(canonicalVaultPath)
        return if (instanceId.isEmpty()) base else "$base-$instanceId"
    }

    /** SaveableStateHolder key for the draft of [vaultKey] (`null` when no own vault is open). */
    fun key(vaultKey: String?): String = "offline-account-${vaultKey ?: "none"}"

    /** Fields of a submitted offline-account draft, used as its persisted pending marker. */
    data class PendingSubmission(
        val name: String,
        val coreKind: String,
        val currency: String,
        val openingCents: Long,
        val note: String = "",
        val loanOriginalCents: Long? = null,
    ) {
        /** Bundle-safe string saved with the Activity state alongside the draft. */
        fun marker(): String = listOf(
            name.trim(), coreKind, currency.trim().uppercase(Locale.ROOT),
            openingCents.toString(), note.trim(), loanOriginalCents?.toString().orEmpty(),
        ).joinToString("\u001f") { it.replace("\u001f", "") }
    }

    /** An offline account in the loaded vault snapshot, reduced to the comparable fields. */
    data class PendingAccount(
        val id: Long,
        val name: String,
        val coreKind: String,
        val currency: String,
        val balanceCents: Long,
    )

    /**
     * True when the loaded snapshot contains an account attributable to a pending submission.
     * [baselineIds] are the offline account ids present when the submission started: an older
     * account with identical attributes is never proof of creation, because the core permits
     * duplicates and assigns every creation a fresh id. Loan submissions store the positive
     * remaining debt in the marker while the core stores its negative balance.
     */
    fun committedSubmissionExists(
        accounts: List<PendingAccount>,
        marker: String,
        baselineIds: Set<Long>,
    ): Boolean {
        val parts = marker.split("\u001f")
        if (parts.size != 6) return false
        val name = parts[0]
        val kind = parts[1]
        val currency = parts[2]
        val cents = parts[3].toLongOrNull() ?: return false
        val expectedBalance = if (kind == "LOAN") {
            cents.takeIf { it != Long.MIN_VALUE }?.unaryMinus() ?: return false
        } else cents
        return accounts.any {
            it.id !in baselineIds &&
                it.name == name && it.coreKind == kind && it.currency == currency &&
                it.balanceCents == expectedBalance
        }
    }

    /**
     * Holder keys whose saved draft must be dropped when the ViewModel reports [vaultSession]
     * and [currentVaultKey], given the [savedVaultKey] restored with the Activity state.
     *
     * `vaultSession == 0` is the cold start before any vault was adopted in this process: the
     * restored holder must stay untouched until unlock reveals whether the same vault or a
     * replacement came back. Once a vault is adopted, a different key means a vault switch
     * (in-process or after process death): both the old and any colliding new key are dropped.
     * The same key means the same vault was restored or re-adopted, so its draft stays.
     */
    fun keysToDropOnAdoption(
        vaultSession: Int,
        currentVaultKey: String?,
        savedVaultKey: String?,
    ): List<String> = when {
        vaultSession == 0 -> emptyList()
        currentVaultKey == savedVaultKey -> emptyList()
        else -> listOfNotNull(savedVaultKey, currentVaultKey).distinct().map(::key)
    }
}

data class BackupUiState(
    val busy: Boolean = false,
    val problem: String? = null,
    /** Localized notice from the core when legacy RAH-10 keys were not adopted (GCI-FD-2). */
    val notice: String? = null,
    val restoreFileName: String? = null,
    /** Non-empty when adopting legacy RAH-10 keys requires explicit confirmation (GCI-FD-2). */
    val legacyRah10Prompt: String? = null,
    /** Asked before a restore replaces the user's data (#4049); [AppViewModel.confirmRestore] answers. */
    val restoreQuestion: RestoreQuestion? = null,
)

/**
 * Named vaults in the app-private vault directory (#1472). [activePath] is the file the open
 * handle came from; that vault is never offered for deletion.
 */
data class VaultManagementState(
    val vaults: List<ManagedVault> = emptyList(),
    val activePath: String? = null,
    val loading: Boolean = false,
    val busy: Boolean = false,
    val error: String? = null,
    /** Error of the create action alone, so a list-reload failure never keeps its dialog open. */
    val createError: String? = null,
)

/** Zustand des Datei-Imports (CSV/XML/CAMT/MT940) für Vorschau und Ausführung. */
data class FileImportUiState(
    val open: Boolean = false,
    val fileName: String = "",
    val targetAccountId: Long? = null,
    val preview: CoreFileImportPreview? = null,
    val loading: Boolean = false,
    val importing: Boolean = false,
    val error: String? = null,
)

/**
 * Zustand von „Tresor zusammenführen\" (Block 4.8, iOS `SyncFolder.merge`):
 * Datei gewählt → Bestätigung → ggf. Schlüssel des anderen Tresors → Ergebnis/Fehler.
 */
data class MergeUiState(
    val busy: Boolean = false,
    /** Anzeigename der gewählten Datei; null = noch nichts gewählt/abgebrochen. */
    val fileName: String? = null,
    /** Die Datei öffnet ein anderer Schlüssel; der Dialog fragt ihn ab. */
    val keyNeeded: Boolean = false,
    val error: String? = null,
    /** Kurzbericht nach erfolgreichem Zusammenführen. */
    val result: String? = null,
)

/** Kurzbericht der Kernstatistik (`MergeStats`), sichtbar nach dem Zusammenführen. */
fun formatMergeStats(stats: CoreMergeStats): String {
    fun plural(n: Int, one: String, many: String) = "$n ${if (n == 1) one else many}"
    val parts = buildList {
        if (stats.accountsAdded > 0) add(plural(stats.accountsAdded, "Konto", "Konten") + " ergänzt")
        if (stats.categoriesAdded > 0) add(plural(stats.categoriesAdded, "Kategorie", "Kategorien") + " ergänzt")
        if (stats.rulesAdded > 0) add(plural(stats.rulesAdded, "Regel", "Regeln") + " ergänzt")
        if (stats.bookingsAdded > 0) add(plural(stats.bookingsAdded, "Buchung", "Buchungen") + " ergänzt")
        if (stats.bookingsUpdated > 0) add(plural(stats.bookingsUpdated, "Buchung", "Buchungen") + " aktualisiert")
        if (stats.groupsUpdated > 0) add(plural(stats.groupsUpdated, "Gruppe", "Gruppen") + " aktualisiert")
        if (stats.documentsUpdated > 0) add(plural(stats.documentsUpdated, "Dokument", "Dokumente") + " aktualisiert")
    }
    if (parts.isEmpty()) {
        return if (stats.changes > 0) {
            "Zusammengeführt: ${stats.changes} ${if (stats.changes == 1L) "Änderung" else "Änderungen"} übernommen."
        } else {
            "Zusammengeführt — keine Änderungen."
        }
    }
    return "Zusammengeführt: " + parts.joinToString(", ") + "."
}

/** Zugangsarten, die der Kern unter einem gemeinsamen Schlüssel führt (siehe [AppViewModel.addBankConnection]). */
private val SHARED_KEY_CONNECTORS = setOf(ConnectorKind.FinTS, ConnectorKind.EnableBanking)

class AppViewModel(
    private val core: CoreBridge = DefaultCoreBridge(),
    /** Wo Tresorarbeit läuft (nativ, nicht auf dem Main-Thread). Tests geben hier einen eigenen Thread. */
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    /**
     * True when the device already has a local vault (or wrapped device key). In that case cold
     * launch starts on the biometric lock screen instead of loading the demo app.
     */
    private val hasLocalVault: Boolean = false,
    /** Gespeicherte Sprachwahl (`system`, `de`, `en`), aus den Geräte-Einstellungen der Activity. */
    initialLanguage: String = "de",
    /** Signierte Projekt-Mitteilungen; null in Tests, die keine Ablage/Netz brauchen. */
    private val announcementCenter: AnnouncementCenter? = null,
    /** Persisted identity of the own-vault file instance; rotated when a replacement succeeds. */
    private val vaultInstanceId: () -> String = { "" },
) : ViewModel() {
    private val _state = MutableStateFlow(AppUiState(language = LanguageChoice.normalize(initialLanguage)))
    val state: StateFlow<AppUiState> = _state.asStateFlow()

    private val _backup = MutableStateFlow(BackupUiState())
    val backup: StateFlow<BackupUiState> = _backup.asStateFlow()

    private val _fileImport = MutableStateFlow(FileImportUiState())
    val fileImport: StateFlow<FileImportUiState> = _fileImport.asStateFlow()

    private val _merge = MutableStateFlow(MergeUiState())
    val merge: StateFlow<MergeUiState> = _merge.asStateFlow()
    private val _vaults = MutableStateFlow(VaultManagementState())
    val vaults: StateFlow<VaultManagementState> = _vaults.asStateFlow()
    // Offline account sheet completion survives Activity recreation: a callback from the old
    // composition cannot notify the restored sheet, so the current one observes this instead.
    private val _offlineAccountCreation = MutableStateFlow<OfflineAccountCreation?>(null)
    val offlineAccountCreation: StateFlow<OfflineAccountCreation?> = _offlineAccountCreation.asStateFlow()
    // In-memory ownership of a live submission. Unlike a remember flag in the Activity it
    // survives Activity recreation, and because it is not saved state it resets on process death:
    // reconciliation only treats a pending marker as dead-process when no live operation owns it.
    private val _offlineAccountSubmitting = MutableStateFlow(false)
    val offlineAccountSubmitting: StateFlow<Boolean> = _offlineAccountSubmitting.asStateFlow()
    private var offlineAccountSubmitToken = 0

    private var pendingFileImportBytes: ByteArray? = null
    private var fileImportJob: Job? = null

    // Activity results can arrive after a rotation. Keep the password in memory until consumed.
    private var pendingExportPassword: String? = null
    private var pendingExportVault: ManagedVault? = null
    private var pendingExportToken: Int = 0
    private var pendingExportGen: Int = 0
    private var exportTokenSeq: Int = 0
    /** Non-zero while a vault export owns the writer exclusion; sync must not start then. */
    @Volatile private var activeExportToken: Int = 0
    /** Zählt Tresorlisten- und -aktionen; ein später Abschluss darf keinen neueren Stand überschreiben. */
    @Volatile private var vaultMgmtGen: Int = 0
    // Same for the built collection file behind the SAF picker: a recreated activity still resolves it.
    private var pendingCollectionExport: DebitFile? = null
    /**
     * Shared invalidation for slow SAF exports (privacy changes, locking, vault/mode changes).
     * Starting another export does not bump this, so separate exports do not cancel each other.
     */
    private var collectionExportGeneration = 0
    /** Independent per-export tokens; an export stays allowed while its own token is active. */
    private val activeCollectionExportTokens = java.util.concurrent.ConcurrentHashMap.newKeySet<Int>()
    private val collectionExportTokenSeq = java.util.concurrent.atomic.AtomicInteger(0)
    private var awaitingRestoreDocument = false
    private var pendingRestoreFile: File? = null
    /** Staged backup and password waiting for an explicit RAH-10 decision (GCI-FD-2). */
    private var pendingLegacyRah10Restore: Pair<File, String>? = null

    /** A restore that waits for the answer to [BackupUiState.restoreQuestion]. */
    private var pendingRestore: PendingRestore? = null

    /** Counts background locks: one during the check drops the question, also once unlocked again. */
    private var backgroundLockCount = 0

    private class PendingRestore(
        val file: File,
        val password: String,
        val state: String?,
        val confirmLegacyRah10: Boolean? = null,
    )

    /** Zwischenkopie der ausgewählten Tresordatei; der Kern migriert sie beim Öffnen in place. */
    private var pendingMergeFile: File? = null
    private var awaitingMergeDocument = false
    /** Hält die laufende Zwischenkopie fest, damit Sperren/Abbrechen sie stoppen kann. */
    private var mergeStageJob: Job? = null
    /** Ungültig macht ein noch laufendes Staging, sobald der Tresor oder die Auswahl wechselt. */
    private var mergeStageGen = 0L
    /**
     * Die gerade geschriebene Zwischenkopie samt Generation, solange sie noch nicht als
     * [pendingMergeFile] veröffentlicht ist. Unter [recipientLock] lesen/schreiben.
     */
    private var activeMergeStageFile: File? = null
    private var activeMergeStageGen = -1L
    /** Der laufende Zusammenführen-Lauf; Tests warten darauf statt zu schlafen. */
    var mergeJob: Job? = null
        private set

    /** The demo load in flight; tests wait for it instead of guessing at timing. */
    var demoLoad: Job? = null

    /** Das Lesen der Tresor-Einstellungen (#1430); die Tests warten darauf wie auf [demoLoad]. */
    var settingsLoad: Job? = null
        private set

    /** Das Lesen von „Projekt-Mitteilungen“; muss vor dem init-Block stehen (Initialisierungsreihenfolge). */
    var announcementsLoad: Job? = null
    /** Das Lesen der benannten Tresore (#1472); die Tests warten darauf wie auf [settingsLoad]. */
    var vaultsLoad: Job? = null
        private set

    /** Das Lesen der Bankzugänge; die Tests warten darauf wie auf [demoLoad]. */
    var banksLoad: Job? = null
        private set

    /** Das Lesen von „TAN-Verfahren" (#2047); Tests warten darauf. */
    var tanLoad: Job? = null
        private set

    /** Das Lesen der Händlererkennung; Tests warten darauf wie auf [settingsLoad]. */
    var merchantLoad: Job? = null
        private set

    /** Das Lesen des Abrufprotokolls; Tests warten darauf wie auf [settingsLoad]. */
    var syncLogLoad: Job? = null
        private set

    /** 4.5b: das Lesen der Offline-Konto-Ids; Tests warten darauf statt zu schlafen. */
    var offlineAccountsLoad: Job? = null
        private set

    /** Das Lesen der wiederkehrenden Zahlungen; Tests warten darauf wie auf [settingsLoad]. */
    var recurringLoad: Job? = null
        private set

    /**
     * 4.5: Der zuletzt gewählte Turnus einer Serie, solange sein Write und der Serien-Reload
     * laufen. Der Vergleich in [setRecurringInterval] nutzt dieses Ziel statt der noch alten
     * Liste, damit ein zweiter Klick nicht verworfen wird (CodeRabbit #3738).
     */
    private val recurringPendingLock = Any()
    /** seriesKey to interval.coreName of the selection still being written/read. */
    private var recurringPendingTarget: Pair<String, String>? = null
    /** Identity of the latest queued recurring write; only it clears the pending state. */
    private var recurringPendingToken: Any? = null

    /** 4.8a: das Lesen der Händler-Historie; Tests warten darauf statt zu schlafen. */
    var merchantHistoryLoad: Job? = null
        private set

    /** 4.8b: das Laden des Händler-Logos; Tests warten darauf statt zu schlafen. */
    @Volatile
    var merchantLogoLoad: Job? = null
    /** 4.1a: das Lesen der Dokumentliste; Tests warten darauf statt zu schlafen. */
    var documentsLoad: Job? = null
        private set

    /** 4.1a: das Stagen einer Vorschau; Tests warten darauf statt zu schlafen. */
    var documentPreviewLoad: Job? = null
        private set

    /** Bookings after scope, search and filter, newest first. */
    val visibleBookings: StateFlow<List<Booking>> = _state
        .map { filterBookings(it) }
        .stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), emptyList())

    // Own vault snapshot is kept while demo is shown so switching back loses nothing.
    private var ownSnapshot: VaultSnapshot? = null
    /**
     * The open handle behind [ownSnapshot], kept for the unlocked session (#1880). The Apple
     * client does the same (`AppModel.swift`, `ownVault`), and it is what makes the core's own
     * rule application and paged reads reachable after the snapshot was taken. Dropped only by
     * [lock] — a background lock keeps it, because the vault stays unlocked there (#1428, 2.5).
     * `@Volatile`: der Lesevorgang der Empfänger prüft das Handle auf `Dispatchers.IO` (#2536 review).
     */
    @Volatile
    private var ownVault: OwnVault? = null

    /**
     * Hält Tresorwechsel und das Veröffentlichen der Empfänger auseinander (#2536 review):
     * `adoptOwn`/`lock` laufen auf dem Main-Thread, der Lesevorgang auf `Dispatchers.IO`. Ohne
     * gemeinsamen Halter kann der IO-Thread Tresor A prüfen und erst nach dem Wechsel zu B
     * schreiben — und wenn sich der Zustand dabei nicht ändert (gleiche Momentaufnahme, leere
     * Liste), sieht `_state.update` davon nichts.
     */
    private val recipientLock = Any()
    /**
     * Zählt die Auswertungs-Reads: ein älterer, langsamer Read darf einen neueren nicht rückwärts
     * überschreiben (# CodeRabbit #3189 review).
     */
    @Volatile private var flowTotalsGen = 0
    @Volatile private var streamTotalsGen = 0
    var streamTotalsLoad: Job? = null
    @Volatile private var analyticsGen = 0
    @Volatile private var selectionKpiGen = 0
    /** Zählt die Händler-Historie-Reads: eine späte Antwort darf keine neuere Buchung überschreiben. */
    @Volatile private var merchantHistoryGen = 0
    /** #3927: Zählt die Depotverlauf-Reads; eine späte Antwort gehört nicht in den neuen Tresor. */
    @Volatile private var depotHistoryGen = 0
    @Volatile private var cryptoPositionsGen = 0
    @Volatile private var cryptoRefreshGen = 0
    @Volatile private var wealthHistoryGen = 0
    @Volatile private var assetHistoryGen = 0
    @Volatile private var depotDetailsGen = 0
    @Volatile private var classificationGen = 0
    /** Fields a failed save may or may not have stored; the dialog's values count again once they are reloaded. */
    private var classificationUnsure = ClassificationFields()
    private var classificationSaves = 0
    private data class ClassificationFields(val assetClass: Boolean = false, val instrument: Boolean = false)
    /** 4.1a: Generation der Dokumentliste; ein älterer Filter darf keinen neueren Stand überschreiben. */
    @Volatile private var documentsGen = 0
    /** 4.1a: zuletzt angeforderter Filter, mit dem auch nach einem Write neu gelesen wird. */
    @Volatile private var documentFilter = DocumentFilter()
    /**
     * Entschlüsselte Vorschauen in `cacheDir/documents`, in der Reihenfolge ihrer Nutzung; höchstens
     * [MAX_RETAINED_PREVIEWS] bleiben liegen. Zugriff nur unter [recipientLock].
     */
    private val previewFiles = LinkedHashSet<File>()
    /**
     * Vorschauen, die an einen externen Viewer übergeben wurden, mit dem Zeitpunkt der Freigabe.
     * Solange eine Datei hier steht, darf die Verdichtung sie nicht löschen — der Viewer liest
     * sie möglicherweise noch, auch nach der Rückkehr in den Vordergrund oder einem
     * Prozessneustart. Entfernt wird sie erst durch eine ausdrückliche Bereinigung (Sperren,
     * Datenschutzmodus, Demo, onCleared) oder nach Ablauf von [PREVIEW_LEASE_TTL_MS].
     * Zugriff nur unter [recipientLock].
     */
    private val previewInUse = mutableMapOf<File, Long>()
    /**
     * Zuletzt gesehener `cacheDir`. Nach einem Prozessneustart bleibt [previewDir] bis zur ersten
     * Vorschau sonst leer, und Reste eines früheren Laufs würden beim Sperren nicht entfernt.
     */
    private var attachedCacheDir: File? = null
    /** Ordner der entschlüsselten Vorschauen, damit Sperren auch Reste eines früheren Laufs entfernt. */
    private var previewDir: File? = null
    /**
     * Zählt Bereinigungen der Vorschauen. Ein Schreibvorgang, der vor einer Bereinigung begann,
     * darf danach keine Datei mehr anlegen (z. B. Datenschutzmodus während des Schreibens).
     */
    @Volatile private var previewGen = 0

    /** Zählt die kategorie-/tag-gefilterten Kernabfragen für die Teilbetragsanzeige der Splitbuchung (#3148). */
    @Volatile private var splitShownGen = 0
    /** Die letzte Abfrage für die Split-Teile; Tests warten darauf statt zu schlafen (#3148). */
    var splitShownLoad: Job? = null
    @Volatile private var categorySuggestionsGen = 0
    /** Laufende Kernabfrage für Kategorie-Vorschläge (#664); Tests warten darauf. */
    var categorySuggestionsLoad: Job? = null
        private set
    /** 4.8b: Generationszähler des Logo-Ladens; späte Antworten verfallen. */
    @Volatile private var merchantLogoGen = 0
    @Volatile private var assetPriceRefreshGen = 0
    /**
     * 4.8b: Sitzungs-Cache je Domain; begrenzt auf 64 Einträge und 8 MiB rohe Bytes, damit lange
     * Lesesitzungen keinen Speicher füllen (#974, #1004). Der Byte-Stand wird inkrementell geführt
     * und der älteste Eintrag (access-order) direkt über den LinkedHashMap-Iterator entfernt, also
     * O(1) pro Einfügen statt einer Summe über alle Werte.
     */
    private val merchantLogoCache = object : LinkedHashMap<String, ByteArray>(64, 0.75f, true) {
        private val maxBytes = 8L * 1024 * 1024
        private var bytesHeld = 0L

        override fun put(key: String, value: ByteArray): ByteArray? {
            val old = super.put(key, value)
            bytesHeld += value.size.toLong() - (old?.size ?: 0)
            evict()
            return old
        }

        override fun remove(key: String): ByteArray? {
            val old = super.remove(key)
            if (old != null) bytesHeld -= old.size.toLong()
            return old
        }

        override fun clear() {
            super.clear()
            bytesHeld = 0L
        }

        private fun evict() {
            val it = entries.iterator()
            while ((size > 64 || bytesHeld > maxBytes) && it.hasNext()) {
                val eldest = it.next()
                bytesHeld -= eldest.value.size.toLong()
                it.remove()
            }
        }
    }
    /** 4.8b: laufender Abruf je Domain → Generation; ein zweiter Aufruf tritt dem ersten bei (#942). */
    private val merchantLogoInFlight = HashMap<String, Int>()
    /** Die letzte Analyse-Ladung; Tests warten darauf, statt zu schlafen. */
    var analyticsLoad: Job? = null
        private set
    /** Die letzte KPI-Ladung; Tests warten darauf, statt zu schlafen. */
    var selectionKpiLoad: Job? = null
        private set
    /** Auswahlrahmen des zuletzt geladenen Analytics-Stands; Abweichung ⇒ Listen leeren. */
    private var analyticsScopeKey: String? = null
    /** A background lock that arrived before the vault did (import still running). */
    private var pendingBackgroundLock = false
    /** Set in [onCleared]; a late import result must never resurrect a dead owner. */
    private var cleared = false

    /** The last write queued through the core; tests wait on it instead of guessing at timing. */
    var lastWrite: Job? = null
        private set
    /** The last asset-history read; kept separate so opening history never hides an in-flight write. */
    var assetHistoryJob: Job? = null
        private set
    /** The preview call in flight; a newer keystroke drops it instead of racing it (#1880). */
    private var previewJob: Job? = null
    /**
     * Bumped whenever the editor closes ([clearRulePreview]). An apply that finishes after that
     * must not hand its id to the next editor, which would then overwrite that rule (#2309 review).
     */
    private var ruleEditorSession = 0
    /**
     * One write and its reload at a time. Two overlapping runs would interleave the commit and the
     * snapshot, and the older snapshot could then land last and undo the newer write on screen.
     */
    private val writeLock = Mutex()

    init {
        bootstrap()
        startAnnouncements()
    }

    // ---- Vault lifecycle ----

    fun bootstrap() {
        if (hasLocalVault) {
            _state.update {
                it.copy(
                    vaultState = VaultState.Locked,
                    vaultMayHoldRealData = true,
                    loading = false,
                )
            }
            return
        }
        demoLoad = viewModelScope.launch {
            _state.update { it.copy(loading = true) }
            // No local vault yet: start in demo mode until the user creates or imports a vault.
            loadDemo(onlyWhileNoRealData = true)
        }
    }

    private fun adoptOwn(snapshot: VaultSnapshot, vault: OwnVault?) {
        if (cleared) {
            // The import finished after the activity was gone (review on #2213): the result belongs
            // to nobody, and storing the handle would keep the master key reachable until GC. Close
            // it here — `onCleared` already closed the previous one, so this is the only owner left.
            if (vault != null) closeQuietly(vault)
            return
        }
        // A second adoption (import after an unlock) must not leak the handle it replaces.
        // Handle und Zustand wechseln unter `recipientLock` (#2536 review): sonst kann der
        // Lesevorgang der Empfänger Tresor A prüfen und erst nach dem Wechsel zu B schreiben.
        synchronized(recipientLock) {
            // Der Handwechsel wird gemerkt: die Bankliste des alten Tresors darf nicht stehen bleiben,
            // sonst träfe ein Löschen die Id des anderen Tresors.
            val sameHandle = ownVault === vault
            // Ein laufender Offline-Konto-Anlagevorgang gehört zur vorherigen Sitzung.
            cancelOfflineAccountCreation()
            // Eine laufende Händler-Historie gehört zur vorherigen Buchung/Tresor.
            ++merchantHistoryGen
            ++depotHistoryGen
            ++cryptoRefreshGen
            ++assetHistoryGen
            // 4.7: eine laufende Klassifikationsabfrage darf ihren Stand nicht in den nächsten
            // Tresor tragen (#4529 review).
            ++classificationGen
            // 4.8b: dasselbe für das Händler-Logo.
            invalidateMerchantLogoLocked()
            // Ein anderer Tresor heißt: der alte Abruf gehört niemandem mehr (#2660 review). Ohne
            // das blieben `activeSync` und sein Treiber am Leben und schrieben in den neuen Zustand,
            // obwohl ihre Banksitzung zu einem anderen Tresor gehört.
            if (!sameHandle) {
                // Opening a vault settles what was on its way to the bank: nothing to wait for.
                mandatesRead = mandatesOutdated
                interruptedDebit = null
                // Ein Logo aus dem vorherigen Tresor darf nicht aus dem Sitzungs-Cache in den
                // neuen Tresor wandern; `loadMerchantLogo` würde es sonst ohne neues `fetchLogo`
                // ausliefern. `closeOwnVault` leert ihn ebenfalls, hier hält es der Wechsel selbst.
                merchantLogoCache.clear()
                // Nur ein echter Tresorwechsel beginnt eine neue Tresor-Sitzung; ein erneutes
                // Vorzeigen desselben Handles (z. B. nach showDemo) behält die gemerkten Zugänge.
                autoSyncAttemptedThisSession.clear()
                ++collectionExportGeneration
                pendingCollectionExport = null
                retireSync()
                ++templateGeneration
                retireTransfer()
                closeOwnVault()
            }
            documentFilter = DocumentFilter()
            ownVault = vault
            ownSnapshot = snapshot
            ++collectionGen
            // Bankzugänge führt der Kern in einer eigenen Tabelle; sie kommen nicht mit dem Snapshot.
            if (vault != null) reloadBankConnections(vault)
            // Two ways a lock arrives here: it was waiting for the vault (import in the background)
            // or it is already set (`showOwnVault` hands back the cached snapshot). Both have to
            // survive — only a successful prompt clears it.
            val locked = pendingBackgroundLock
            pendingBackgroundLock = false
            // Eine stabile Tresor-Kennung aus dem kanonischen Pfad überlebt den Prozessneustart
            // und unterscheidet einen Ersatz-Tresor vom wiederhergestellten eigenen Tresor.
            val vaultKey = vault?.let(::activeVaultPath)?.let {
                OfflineAccountDraftScope.instanceKey(it, vaultInstanceId())
            }
            _state.update {
                it.copy(
                    vaultState = VaultState.Own, vaultMayHoldRealData = true, loading = false,
                    data = snapshot, scope = Scope.All, filter = BookingFilter(), search = "", searchAppliedCategoryId = null, error = null,
                    selectedBookingIds = emptySet(),
                    currentVaultKey = vaultKey,
                    // Ein anderer Tresor-Handle beginnt mit leerem Belegzustand; entschlüsselte
                    // Metadaten des vorherigen Tresors dürfen nicht stehen bleiben (#3669 review).
                    documents = if (sameHandle) it.documents else emptyList(),
                    documentsLoading = if (sameHandle) it.documentsLoading else false,
                    documentsError = if (sameHandle) it.documentsError else null,
                    documentAccountIds = if (sameHandle) it.documentAccountIds else emptyList(),
                    documentConnectionAccountIds = if (sameHandle) it.documentConnectionAccountIds else emptyList(),
                    documentConnectionAccountIdsFor = if (sameHandle) it.documentConnectionAccountIdsFor else null,
                    documentsLoadedGen = if (sameHandle) it.documentsLoadedGen else 0,
                    cryptoPositions = if (sameHandle) it.cryptoPositions else emptyList(),
                    cryptoLoading = if (sameHandle) it.cryptoLoading else false,
                    cryptoRefreshing = if (sameHandle) it.cryptoRefreshing else false,
                    cryptoError = if (sameHandle) it.cryptoError else null,
                    classificationHoldingId = null,
                    classificationAccountId = null,
                    classificationKey = null,
                    classificationAssetClass = "",
                    classificationAssetClassSource = "",
                    classificationInstrument = "",
                    classificationInstrumentSource = "",
                    classificationLoading = false,
                    classificationError = null,
                    // Ein anderer Tresor-Handle beginnt mit einem leeren Beleg-Abzeichen.
                    unseenDocuments = if (sameHandle) it.unseenDocuments else 0,
                    backgroundLocked = locked || it.backgroundLocked,
                    bankConnections = if (sameHandle) it.bankConnections else emptyList(),
                    offlineAccountIds = if (sameHandle) it.offlineAccountIds else emptySet(),
                    transferTemplates = if (sameHandle) it.transferTemplates else emptyList(),
                    tanChoice = if (sameHandle) it.tanChoice else null,
                    syncSchedule = if (sameHandle) it.syncSchedule else null,
                    // Die Auswertung gehört zum Tresor/dem Modus, nicht in den nächsten
                    // (# CodeRabbit #3189 review). `analyticsEpoch` stößt den Screen-Effekt
                    // an, auch wenn Modus, Scope und Monate gleich bleiben.
                    analyticsEpoch = it.analyticsEpoch + 1,
                    vaultSession = it.vaultSession + 1,
                    analyticsLoading = false,
                    analyticsCashflow = emptyList(), analyticsTagTotals = emptyList(), analyticsCategoryAmounts = emptyList(),
                    analyticsBudgetUsage = emptyMap(),
                    analyticsBudgetProgress = emptyList(),
                    selectionKpi = null,
                    flowTotals = null,
                    streamCoreTotals = null, streamCoreTotalsLoading = false,
                    merchantHistory = null,
                    depotHistory = emptyList(),
                    wealthHistory = emptyList(),
                    wealthHistoryOther = emptyList(),
                    wealthHistoryLoading = false,
                    wealthHistoryError = null,
                    depotHistoryDays = null,
                    depotHistoryScopeKey = null,
                    depotHistoryCurrency = "EUR",
                    assetHistoryItemId = null,
                    assetHistoryName = "",
                    assetHistoryPoints = emptyList(),
                    assetHistoryLoading = false,
                    assetHistoryError = null,
                    merchantLogo = null,
                    splitShownCents = null,
                    categorySuggestions = emptyMap(),
                    // Das Lastschriftformular gehört zum Tresor: ein Wechsel/Kaltstart schließt es.
                    collectionOpen = false, collectionAccountId = null, collectionFiles = emptyList(),
                    collectionDue = null, creditorId = null, collectionError = null, collectionBusy = false,
                    debitProgress = null, batchDraft = null, collectionLines = null,
                    collectionDraftDue = null,
                    // Ein kurzer Demo-Besuch behält die gemerkten Konten desselben Tresors; nur die
                    // Bestätigung im Online-Banking oder ein anderer Tresor darf sie löschen.
                    collectionUncertainAccountIds = if (sameHandle || uncertainMarksAfterLock) {
                        it.collectionUncertainAccountIds
                    } else emptySet(),
                    collectionReconcilingAccountIds = emptySet(),
                    collectionLocksLoaded = false,
                )
            }
            uncertainMarksAfterLock = false
            // Die Übernahme leert die KPI-Auswahl; eine Antwort des alten Laufs darf sie danach
            // nicht wieder füllen (auch wenn derselbe Handle erneut adoptiert wird).
            ++selectionKpiGen
        }
        // Read settings after the state update above so persisted uncertain-collection locks
        // cannot be overwritten by the adoption's state reset (#4098 review).
        if (vault != null) reloadSettings(vault)
        autoSyncStart()
        reloadFlowTotals()
        reloadSplitShownCents()
        reloadCategorySuggestions()
        loadKnownRecipients(vault)
        loadDepotHistory(); loadWealthHistory()
        if (vault != null) reloadOfflineAccountIds(vault)
        else _state.update { it.copy(offlineAccountIds = emptySet()) }
    }

    /**
     * Die bekannten Empfänger aus dem Kern (#2401). Der Kern kennt Buchungen und Daueraufträge und
     * entscheidet Reihenfolge und Verstecken; die App fragt einmal je geöffnetem Tresor statt bei
     * jedem Tastendruck. Ein Fehler wird sichtbar: eine stille leere Liste sähe aus wie "kein
     * Empfänger bekannt".
     *
     * Geprüft und geschrieben wird unter [recipientLock] (#2536 review): der Lesevorgang läuft auf
     * `Dispatchers.IO`, der Tresorwechsel auf dem Main-Thread. Ohne gemeinsamen Halter konnte der
     * IO-Thread Tresor A prüfen und erst nach dem Wechsel zu B schreiben — bei gleichen
     * Momentaufnahmen merkt das auch `_state.update` nicht, weil der Zustand sich nicht ändert.
     */
    private fun loadKnownRecipients(vault: OwnVault?) {
        if (vault == null) {
            _state.update { it.copy(knownRecipients = emptyList()) }
            return
        }
        viewModelScope.launch(ioDispatcher) {
            val outcome = try {
                Result.success(VaultSnapshotMapper.knownRecipients(vault.knownRecipients()))
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(e)
            }
            synchronized(recipientLock) {
                // Derselbe Halter, den `adoptOwn` und `lock` nehmen: Handle und Modus gehören zum
                // Ergebnis, und dazwischen kann jetzt kein Wechsel mehr rutschen.
                if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { rows -> _state.update { it.copy(knownRecipients = rows) } },
                    onFailure = { e ->
                        // Ein Fehler wird sichtbar, aber nur im eigenen Tresor: im Demo-Modus sähe er
                        // nach einem Problem der Demodaten aus.
                        _state.update {
                            it.copy(knownRecipients = emptyList(), error = errorText("Empfänger", e))
                        }
                    },
                )
            }
        }
        // Erst nach dem Veröffentlichen lesen: sonst könnte das Lesen die Liste schreiben, bevor
        // dieser Zustandswechsel sie leert. Bankzugänge stehen nicht im Speicherabzug.
        if (vault != null) reloadBankConnections(vault)
    }

    /**
     * Lädt die Auswertungsdaten aus dem Kern (`cashflow_by_period` und `list_categories_filtered_amount`).
     * Ohne eigenen Tresor bleiben beide Listen leer und die Screens behalten ihren lokalen Fallback.
     */
    fun reloadAnalytics(months: Int) {
        // Generation, Scope-Schlüssel, Zustands-Reset und Konto-Ids werden VOR dem Start der
        // Coroutine unter `recipientLock` beansprucht. Zwei schnelle Aufrufe bekommen ihre
        // Generation damit in Aufrufreihenfolge, auch wenn die IO-Arbeit in umgekehrter
        // Reihenfolge läuft — sonst könnte der ältere zuletzt gewinnen.
        val request = synchronized(recipientLock) {
            val vault = ownVault
            // Demo behält `ownVault`, der Modus ist aber Demo (# CodeRabbit #3189 review).
            if (vault == null || _state.value.vaultState != VaultState.Own) {
                // Generationswechsel und Invalidierung unter demselben Halter wie Prüfung und
                // Veröffentlichung (# CodeRabbit #3189 review): JEDER Generationswechsel passiert
                // unter `recipientLock`, also kann ein alter Read entweder vollständig vorher
                // publizieren oder wird an der Prüfung abgewiesen — nie danach.
                ++analyticsGen
                val demoUsage =
                    if (_state.value.vaultState == VaultState.Demo) demoBudgetUsage(_state.value)
                    else emptyMap()
                analyticsScopeKey = null
                _state.update {
                    it.copy(
                        analyticsMonths = months, analyticsLoading = false,
                        analyticsCashflow = emptyList(), analyticsTagTotals = emptyList(), analyticsCategoryAmounts = emptyList(),
                        // Demo berechnet die Budgetnutzung lokal aus den Demobuchungen
                        // (# CodeRabbit #3189 review): die Kern-Queries laufen im Demo-Modus nicht.
                        analyticsBudgetUsage = demoUsage,
                        analyticsBudgetProgress = emptyList(),
                    )
                }
                null
            } else {
                // Generationswechsel + Invalidierung (Rahmenwechsel) unter `recipientLock`
                // (# CodeRabbit #3189 review); `analyticsLoading` zeigt Ladezustand statt Nullen.
                val generation = ++analyticsGen
                val state = _state.value
                val scopeKey = "$months|${state.scopedAccountIds.joinToString(",")}"
                val staleScope = scopeKey != analyticsScopeKey
                analyticsScopeKey = scopeKey
                // Nicht-numerische Ids (Demo) fliegen raus statt zu crashen
                // (# CodeRabbit #3189 review). Konto-Ids und Zustand kommen aus demselben Schnappschuss.
                val accountIds = state.scopedAccountIds.mapNotNull(String::toLongOrNull)
                _state.update {
                    if (staleScope) {
                        it.copy(
                            analyticsMonths = months, analyticsLoading = true,
                            analyticsCashflow = emptyList(), analyticsTagTotals = emptyList(), analyticsCategoryAmounts = emptyList(),
                            analyticsBudgetUsage = emptyMap(),
                            analyticsBudgetProgress = emptyList(),
                        )
                    } else {
                        it.copy(analyticsMonths = months, analyticsLoading = true)
                    }
                }
                AnalyticsLoad(vault, generation, accountIds)
            }
        }
        if (request == null) return
        val vault = request.vault
        val generation = request.generation
        val accountIds = request.accountIds
        analyticsLoad = viewModelScope.launch(ioDispatcher) {
            val outcome = try {
                val today = java.time.LocalDate.now()
                val periodStart = today.minusMonths((months - 1).toLong()).withDayOfMonth(1)
                // `count` ist ein `Int` auf purpose: ein `u32`-Parameter erzeugt ein `int`, und
                // Reflection lehne ein boxed `UInt` ab (siehe `previewRule`).
                val cashflow = vault.cashflowByPeriod(
                    granularity = CorePeriodGranularity.MONTH,
                    count = months,
                    accountIds = accountIds.ifEmpty { null },
                    respectInTotal = false,
                )
                val categories = vault.listCategoriesFilteredAmount(
                    dateFrom = periodStart.toString(),
                    // Gleiche Obergrenze wie der Cashflow (Monatsende): sonst erscheint eine
                    // kategorisierte Ausgabe mit späterem Datum im Monat als „Ohne Kategorie“
                    // (# CodeRabbit #3189 review).
                    dateTo = today.withDayOfMonth(today.lengthOfMonth()).toString(),
                    accountIds = accountIds,
                    checked = null,
                    direction = CoreBookingDirection.EXPENSE,
                    amountMinCents = null,
                    amountMaxCents = null,
                    tagIds = emptyList(),
                    untaggedOnly = false,
                )
                // Budgetfortschritt kommt tresorweit aus dem Kern (`list_category_budget_progress`);
                // der Kern kennt keinen Konto-Scope, iOS zeigt die Budgetkarte bewusst ungescoped.
                val budgetProgress = vault.listCategoryBudgetProgress(today.year, today.monthValue)
                val categoryAmounts = categories.map(::categoryAmount).toMutableList()
                // „Ohne Kategorie“ direkt aus dem Kern mit denselben Regeln (Filter,
                // Richtung, Fenster, Erstattungen) wie die Kategorie-Summen — nicht als
                // Differenz zum Cashflow (# CodeRabbit #3189 review). Der Kern liefert diese
                // NULL-Kategorie-Summe nicht als ID-0-Zeile von list_categories_filtered_amount,
                // sondern über das eigene Aggregat uncategorized_filtered_amount (#4102 review).
                val uncategorized = abs(vault.uncategorizedFilteredAmount(
                    dateFrom = periodStart.toString(),
                    // Dieselbe Obergrenze wie die Kategorie-Query (Monatsende).
                    dateTo = today.withDayOfMonth(today.lengthOfMonth()).toString(),
                    accountIds = accountIds,
                    checked = null,
                    direction = CoreBookingDirection.EXPENSE,
                    amountMinCents = null,
                    amountMaxCents = null,
                    tagIds = emptyList(),
                    untaggedOnly = false,
                ))
                if (uncategorized > 0) {
                    categoryAmounts += CategoryAmount(
                        id = "", name = "Ohne Kategorie", colorHex = 0xFF607D8B,
                        monthlyBudgetCents = null, amountCents = uncategorized,
                    )
                }
                Result.success(
                    AnalyticsResult(
                        cashflow.map { row -> PeriodCashflow(row.key, row.incomeCents, row.expenseCents) },
                        categoryAmounts,
                        budgetProgress,
                        vault.tagTotals(
                            from = periodStart.toString(),
                            to = today.withDayOfMonth(today.lengthOfMonth()).toString(),
                            accountIds = accountIds,
                        ),
                    ),
                )
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(e)
            }
            synchronized(recipientLock) {
                if (
                    cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                    analyticsGen != generation
                ) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { r ->
                        _state.update {
                            it.copy(
                                analyticsCashflow = r.cashflow,
                                analyticsTagTotals = r.tagTotals,
                                analyticsCategoryAmounts = r.categories,
                                analyticsBudgetUsage = emptyMap(),
                                analyticsBudgetProgress = r.budgetProgress,
                                analyticsLoading = false,
                            )
                        }
                    },
                    onFailure = { e ->
                        // Neuer Scope: alte Werte dürfen nicht unter ihm stehen bleiben
                        // (# CodeRabbit #3189 review).
                        _state.update {
                            it.copy(
                                analyticsCashflow = emptyList(),
                                analyticsTagTotals = emptyList(),
                                analyticsCategoryAmounts = emptyList(),
                                analyticsBudgetUsage = emptyMap(),
                                analyticsBudgetProgress = emptyList(),
                                analyticsLoading = false,
                                error = errorText("Auswertung", e),
                            )
                        }
                    },
                )
            }
        }
    }

    /**
     * Budgetnutzung im Demo-Modus: Monatsausgaben je Kategorie, lokal aus den Demobuchungen
     * im aktuellen Auswahlrahmen berechnet (inklusive Splits) (# CodeRabbit #3189 review) —
     * dieselbe Abgrenzung wie der Demo-Kategorien-Block im Screen.
     */
    private fun demoBudgetUsage(s: AppUiState): Map<String, Long> {
        val current = java.time.YearMonth.now()
        val scoped = filterBookings(s.copy(filter = BookingFilter(), search = ""))
        val sums = HashMap<String, Long>()
        for (b in scoped) {
            if (b.amountCents >= 0) continue
            if (java.time.YearMonth.from(b.bookingDate) != current) continue
            if (b.splits.isEmpty()) {
                b.categoryId?.let { sums.merge(it, -b.amountCents, Long::plus) }
            } else {
                for (p in b.splits) p.categoryId?.let { sums.merge(it, abs(p.amountCents), Long::plus) }
            }
        }
        return sums
    }

    private data class AnalyticsResult(
        val cashflow: List<PeriodCashflow>,
        val categories: List<CategoryAmount>,
        val budgetProgress: List<CoreCategoryBudgetProgress>,
        val tagTotals: List<CoreTagTotal>,
    )

    /** Was ein Analytics-Aufruf beim Beanspruchen der Generation festgehalten hat. */
    private class AnalyticsLoad(
        val vault: OwnVault,
        val generation: Int,
        val accountIds: List<Long>,
    )

    private fun categoryAmount(row: CoreCategory): CategoryAmount =
        CategoryAmount(
            id = row.id.toString(),
            name = row.name,
            colorHex = color(row.colorHex, 0xFF607D8B),
            monthlyBudgetCents = row.budgetCents,
            amountCents = abs(row.ownTotalCents),
        )

    /** Der Kern liefert `#RRGGBB`; die App-Modelle tragen ARGB als Long. */
    private fun color(hex: String, fallback: Long): Long {
        val digits = hex.removePrefix("#")
        if (digits.length != 6) return fallback
        val rgb = digits.toLongOrNull(16) ?: return fallback
        return 0xFF000000L or rgb
    }

    fun showDemo() {
        val state = _state.value
        // A payment owns a bank session and possibly a TAN challenge; entering the demo must not
        // hide it while its in-flight begin could still leave `transferBusy` behind. Refuse before
        // touching any state, and let [loadDemo] retire a race that started after this check.
        if (state.transferBusy || activeTransfer != null || debitRun != null) {
            _state.update {
                it.copy(error = "Während einer laufenden Zahlung lässt sich der Demo-Tresor nicht öffnen.")
            }
            return
        }
        autoSyncStop()
        // Switching to demo abandons a pending/staging own-vault merge: delete its copy and
        // release the reservation; an older staging completion must not touch newer state.
        synchronized(recipientLock) {
            ++mergeStageGen
            mergeStageJob?.cancel()
            mergeStageJob = null
            discardActiveMergeStage()
            pendingMergeFile?.delete()
            pendingMergeFile = null
            awaitingMergeDocument = false
            mergeJob?.cancel()
            mergeJob = null
            _merge.value = MergeUiState()
        }
        demoLoad = viewModelScope.launch { loadDemo(onlyWhileNoRealData = false) }
    }

    /**
     * Loads the demo snapshot. The cold start passes [onlyWhileNoRealData]: that load was started
     * before the user could reach the vault, so finishing late must not replace a snapshot that may
     * hold real data (`vaultMayHoldRealData`, #1985 review). An explicit "show demo" does replace it.
     */
    private suspend fun loadDemo(onlyWhileNoRealData: Boolean) {
        val demo = withContext(Dispatchers.Default) { core.demoSnapshot() }
        // Unter demselben Halter wie der Lesevorgang (#2536 review): sonst kann ein spätes Ergebnis
        // des eigenen Tresors in den Demo-Zustand schreiben, weil der Wechsel zwischen Prüfung und
        // Veröffentlichung läge.
        synchronized(recipientLock) {
            // Nur beim echten Wechsel invalidieren; ein verworfener Kaltstart-Load darf
            // keine laufende eigene Flow-Abfrage um ihren Nachweis bringen.
            val discard = onlyWhileNoRealData && _state.value.vaultMayHoldRealData
            var interrupted: String? = null
            if (!discard) {
                ++flowTotalsGen
                ++streamTotalsGen
                ++merchantHistoryGen
                ++depotHistoryGen
                ++cryptoRefreshGen
                ++assetHistoryGen
                ++documentsGen
                clearPreviewFilesLocked()
                ++splitShownGen
                // Ein echter Moduswechsel leert `selectionKpi`; eine späte KPI-Antwort darf nach
                // Demo → Own nicht wieder auftauchen.
                ++selectionKpiGen
                ++merchantHistoryGen
                invalidateMerchantLogoLocked()
                ++categorySuggestionsGen
                synchronized(recurringPendingLock) {
                    recurringPendingToken = null
                    recurringPendingTarget = null
                }
                ++collectionGen
                ++collectionExportGeneration
                pendingCollectionExport = null
                // A mode switch to demo ends the lock/unlock window of the same own vault.
                uncertainMarksAfterLock = false
                // A payment session belongs to the own vault: cancel its driver, close the
                // session and make late answers stale before the mode changes to Demo.
                interrupted = retireTransferInOpenVault()
            }
            val demoSuggestions = if (discard) emptyMap() else computeDemoCategorySuggestions(demo.bookings)
            _state.update {
                if (discard) it.copy(loading = false)
                else it.copy(
                    vaultState = VaultState.Demo, loading = false, data = demo,
                    currentVaultKey = null,
                    // Bankzugänge gehören zum eigenen Tresor (#1431), nicht in die Demo.
                    bankConnections = emptyList(), tanChoice = null, syncSchedule = null,
                    // 4.5b: Offline-Konten gehören zum eigenen Tresor, nicht in die Demo.
                    offlineAccountIds = emptySet(),
                    // 4.1a: Belege & Postbox gehören zum eigenen Tresor, nicht in die Demo.
                    documents = emptyList(), unseenDocuments = 0, documentsLoading = false,
                    documentsError = null, documentAccountIds = emptyList(),
                    documentConnectionAccountIds = emptyList(),
                    documentConnectionAccountIdsFor = null,
                    documentsLoadedGen = 0,
                    // Die Empfänger gehören zum eigenen Tresor und nicht in die Demo (#2401).
                    knownRecipients = emptyList(),
                    recoveryKey = null,
                    // Die Einstellungen liegen im Tresor (#1430), nicht in der Demo.
                    settings = emptyList(), useOwnFintsId = false,
                    // Die Händlererkennung gehört zum eigenen Tresor, nicht in die Demo (#3432 review).
                    merchantEnabled = false, merchantBuiltin = emptyList(),
                    merchantCustomNames = emptyList(), merchantError = null,
                    // Das Protokoll liegt ebenfalls im eigenen Tresor, nicht in der Demo (#238).
                    syncLog = emptyList(), syncLogError = null,
                    recurring = emptyList(), recurringError = null, recurringPending = false,
                    // Die Auswertung gehört zum Tresor/dem Modus, nicht in den nächsten
                    // (# CodeRabbit #3189 review).
                    analyticsEpoch = it.analyticsEpoch + 1,
                    analyticsLoading = false,
                    analyticsCashflow = emptyList(), analyticsTagTotals = emptyList(), analyticsCategoryAmounts = emptyList(),
                    analyticsBudgetUsage = emptyMap(),
                    analyticsBudgetProgress = emptyList(),
                    selectionKpi = null,
                    flowTotals = null, flowTotalsLoading = false,
                    streamCoreTotals = null, streamCoreTotalsLoading = false,
                    merchantHistory = null,
                    merchantLogo = null,
                    depotHistory = emptyList(),
                    cryptoPositions = emptyList(),
                    cryptoLoading = false,
                    cryptoRefreshing = false,
                    cryptoError = null,
                    wealthHistory = emptyList(),
                    wealthHistoryOther = emptyList(),
                    wealthHistoryLoading = false,
                    wealthHistoryError = null,
                    assetHistoryItemId = null,
                    assetHistoryName = "",
                    assetHistoryPoints = emptyList(),
                    assetHistoryLoading = false,
                    assetHistoryError = null,
                    splitShownCents = null,
                    categorySuggestions = demoSuggestions,
                    scope = Scope.All, filter = BookingFilter(), search = "", searchAppliedCategoryId = null, error = interrupted,
                    selectedBookingIds = emptySet(),
                    transferBusy = false, transferChallenge = null, transferPayee = null,
                    transferInstantDeclined = null, transferUnknown = null,
                    transferCancelNotice = null, transferSentNotBooked = null, transferDone = null, transferDoneKind = null,
                    collectionOpen = false, collectionAccountId = null, collectionFiles = emptyList(),
                    collectionDue = null, creditorId = null, collectionError = null, collectionBusy = false,
                    debitProgress = null, batchDraft = null, collectionLines = null,
                    collectionDraftDue = null,
                    collectionLocksLoaded = true,
                    // `collectionUncertainAccountIds` bleibt auch im Demo-Modus erhalten, damit
                    // showOwnVault() denselben Tresor nicht ohne Bestätigung wieder freigibt.
                )
            }
            if (!discard) {
                // Tresorverwaltung gehört zum vorherigen eigenen Tresor, nicht in die Demo.
                resetVaultManagement()
            }
        }
    }

    /**
     * Adopts the snapshot read from the own vault (#1429, 3.1) together with the handle it came
     * from (#1880). The ViewModel owns the handle from here on and closes it on [lock]; [vault] is
     * null only for callers that have no native handle (tests, demo-only paths).
     */
    fun adoptOwnVault(snapshot: VaultSnapshot, vault: OwnVault? = null) = adoptOwn(snapshot, vault)

    fun showOwnVault() {
        val own = ownSnapshot
        if (own != null) {
            adoptOwn(own, ownVault)
        } else {
            // Nothing read yet: back to the unlock screen. Falling into the demo here looked like
            // the own vault had been opened, only to reload demo data (#1429).
            _state.update { it.copy(vaultState = VaultState.Locked, loading = false, error = null) }
        }
    }

    /** Merkt den Zeitpunkt des Hintergrund-Wechsels; gesperrt wird erst beim Zurückkommen. */
    private var backgroundedAtMs: Long? = null

    /** Frist wie im Apple-Client (`AutoLockOnBackground`, 60 s): danach sperrt die Rückkehr. */
    private val backgroundLockGraceMs = 60_000L

    /**
     * #1428: Die Oberfläche sperrt erst, wenn die App länger als [backgroundLockGraceMs] im
     * Hintergrund war — wie im Apple-Client (`AutoLockOnBackground`, 60 s). Der kurze Wechsel in
     * die Bank-App und zurück (Freigabe einer pushTAN) lässt das Fenster damit offen; der Tresor
     * bleibt ohnehin offen, gesperrt wird nur die Oberfläche.
     */
    fun appWentToBackground(nowMs: Long) {
        backgroundedAtMs = nowMs
    }

    /** Rückkehr in den Vordergrund: nur nach abgelaufener Frist sperrt [lockForBackground]. */
    fun appCameToForeground(nowMs: Long) {
        // Die Rückkehr sagt nicht, dass der externe Viewer die URI nicht mehr liest. Nur
        // abgelaufene Freigaben werden gelöst; frische bleiben geschützt, bis eine ausdrückliche
        // Bereinigung (Sperren, Datenschutzmodus) oder der Ablauf sie freigibt.
        synchronized(recipientLock) {
            val retained = previewLeasesAfterForeground(previewInUse, nowMs)
            if (retained.size != previewInUse.size) {
                previewInUse.clear()
                previewInUse.putAll(retained)
                persistPreviewLeasesLocked()
            }
            trimPreviewFilesLocked()
        }
        val since = backgroundedAtMs ?: return
        backgroundedAtMs = null
        if (nowMs - since >= backgroundLockGraceMs) lockForBackground()
    }

    /**
     * #1428 (2.5): leaving the foreground locks the window, not the vault. Dropping the snapshot
     * here would mean reading the whole vault again on every app switch for nothing.
     */
    fun lockForBackground() {
        autoSyncStop()
        if (_state.value.vaultState != VaultState.Own) {
            // A running import: the vault arrives after the app is gone. Remember the lock, or the
            // imported data would be readable on return without a new prompt.
            pendingBackgroundLock = true
            return
        }
        // The question would stay usable above the lock screen (#4478 review).
        if (pendingRestore != null) cancelBackupRestore()
        ++backgroundLockCount
        _state.update { it.copy(backgroundLocked = true) }
    }

    fun clearBackgroundLock() {
        pendingBackgroundLock = false
        backgroundedAtMs = null
        _state.update { it.copy(backgroundLocked = false) }
        autoSyncStart()
    }

    fun lock() {
        autoSyncStop()
        autoSyncAttemptedThisSession.clear()
        // A running transfer belongs to the vault that is about to be closed: drop the session with
        // it, and let no late answer of it land in the fresh state (#2311 review). Closing is not a
        // cancellation — the bank is told nothing here.
        retireTransfer()
        retireSync()
        if (pendingRestore != null) cancelBackupRestore()
        // Order matters: the handle has to go before the state, because closing fails when the
        // core no longer answers and the lock must not depend on it. The vault file is replaced by
        // "Wiederherstellen" right after this call — an open handle would still hold it.
        // Unter demselben Halter wie der Lesevorgang (#2536 review), damit ein spätes Ergebnis die
        // gesperrte Liste nicht wieder füllt.
        synchronized(recipientLock) {
            ++splitShownGen
            // In-flight template reads/writes belong to the vault being closed; the full state
            // reset below also clears `transferTemplates` (recipient names and IBANs).
            ++templateGeneration
            ++collectionExportGeneration
            pendingCollectionExport = null
            // A staged prompt or picked backup belongs to the vault being closed: after unlocking
            // another vault it must never be confirmed into that fresh session (GCI-FD-2).
            pendingLegacyRah10Restore?.first?.delete()
            pendingLegacyRah10Restore = null
            pendingRestore?.file?.delete()
            pendingRestore = null
            pendingRestoreFile?.delete()
            pendingRestoreFile = null
            _backup.update {
                it.copy(
                    busy = false,
                    legacyRah10Prompt = null,
                    restoreQuestion = null,
                    restoreFileName = null,
                )
            }
            closeOwnVault()
            ownSnapshot = null
            cancelOfflineAccountCreation()
            pendingBackgroundLock = false
            backgroundedAtMs = null
            // Der Zustandsreset leert `selectionKpi`; die Generation muss mitziehen, damit eine
            // Antwort des geschlossenen Handles nicht in den nächsten Zustand routing.
            ++selectionKpiGen
            // Die Build-Eigenschaft hängt nicht am Tresor: gesperrt bleibt der Status, sonst
            // zeigen Einstellungen und Bank-Dialog nach dem Sperren eine falsche Warnung.
            val uncertainIds = _state.value.collectionUncertainAccountIds
            uncertainMarksAfterLock = uncertainIds.isNotEmpty()
            _state.update {
                AppUiState(
                    privacyMode = it.privacyMode, vaultMayHoldRealData = it.vaultMayHoldRealData,
                    fintsBuiltinAvailable = it.fintsBuiltinAvailable, selectedBookingIds = emptySet(),
                    language = it.language,
                    announcements = it.announcements,
                    announcementsEnabled = it.announcementsEnabled,
                    dismissedAnnouncementIds = it.dismissedAnnouncementIds,
                    // Only an explicit bank-check confirmation clears an uncertain collection;
                    // lock/unlock of the same vault must not bypass that guard.
                    collectionUncertainAccountIds = uncertainIds,
                )
            }
        }
    }

    // ---- Tresorverwaltung (#1472) ----

    private fun requireOpenVault(what: String, isCreate: Boolean = false): OwnVault? {
        val vault = ownVault?.takeIf { _state.value.vaultState == VaultState.Own }
        if (vault == null) {
            val message = "$what: kein Tresor geöffnet."
            _vaults.update {
                it.copy(
                    loading = false,
                    error = message,
                    createError = if (isCreate) message else it.createError,
                )
            }
        }
        return vault
    }

    /** One canonical spelling for the open path and every listed path, so the UI can compare them. */
    private fun canonicalVaultPath(path: String): String =
        runCatching { File(path).canonicalPath }.getOrElse {
            runCatching { File(path).absolutePath }.getOrDefault(path)
        }

    private fun activeVaultPath(vault: OwnVault): String? =
        vault.openVaultPath?.let(::canonicalVaultPath)

    private fun canonicalVaults(rows: List<ManagedVault>): List<ManagedVault> =
        rows.map { it.copy(path = canonicalVaultPath(it.path)) }

    /** Drops the vault list and invalidates every in-flight list/action of the old session. */
    private fun resetVaultManagement() {
        ++vaultMgmtGen
        pendingExportVault = null
        pendingExportToken = 0
        pendingExportGen = 0
        activeExportToken = 0
        _vaults.value = VaultManagementState()
    }

    private fun clearExportToken(token: Int) {
        if (token != 0 && activeExportToken == token) activeExportToken = 0
    }

    /** Reads the named vaults in the open vault's directory; a failure stays visible in [vaults]. */
    fun loadVaults(): Job? {
        val vault = requireOpenVault("Tresorliste") ?: return null
        val current = _vaults.value
        if (current.busy || current.loading) return vaultsLoad
        val generation = ++vaultMgmtGen
        val active = activeVaultPath(vault)
        _vaults.update { it.copy(loading = true, error = null, activePath = active) }
        val job = viewModelScope.launch(ioDispatcher) {
            val listed: Result<List<ManagedVault>> = try {
                Result.success<List<ManagedVault>>(canonicalVaults(vault.listVaults()))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure<List<ManagedVault>>(e)
            }
            synchronized(recipientLock) {
                if (cleared || generation != vaultMgmtGen || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                ) return@launch
                _vaults.update { s ->
                    listed.fold(
                        onSuccess = { rows ->
                            s.copy(vaults = rows, activePath = active, loading = false, error = null)
                        },
                        onFailure = { e -> s.copy(loading = false, error = errorText("Tresore lesen", e)) },
                    )
                }
            }
        }
        vaultsLoad = job
        return job
    }

    /** Clears any earlier create failure so reopening the dialog starts with a clean error state. */
    fun clearVaultCreateError() {
        _vaults.update { it.copy(error = null, createError = null) }
    }

    /** Shared path for create/delete: run on IO, reload the list, and publish any failure. */
    private fun runVaultAction(
        what: String,
        isCreate: Boolean = false,
        action: (OwnVault) -> String?,
    ): Job? {
        val vault = requireOpenVault(what, isCreate) ?: return null
        val current = _vaults.value
        if (current.busy || current.loading) {
            val message = "Es läuft bereits eine Tresor-Aktion."
            _vaults.update {
                it.copy(
                    error = message,
                    createError = if (isCreate) message else it.createError,
                )
            }
            return null
        }
        val generation = ++vaultMgmtGen
        val active = activeVaultPath(vault)
        _vaults.update {
            it.copy(
                busy = true,
                error = null,
                activePath = active,
                createError = if (isCreate) null else it.createError,
            )
        }
        return viewModelScope.launch(ioDispatcher) {
            // The job may have waited behind other core work while the vault was locked or another
            // one opened. Check and run the directory-based FFI under the same holder as lock(), so
            // a handle cannot be closed between the check and the action (#1088). The native
            // handle also rejects directory calls once closed.
            val outcome: Result<String?> = synchronized(recipientLock) {
                val stale = cleared || generation != vaultMgmtGen || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                if (stale) return@launch
                try {
                    Result.success<String?>(action(vault))
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Result.failure<String?>(e)
                }
            }
            val staleBeforeReload = synchronized(recipientLock) {
                cleared || generation != vaultMgmtGen || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
            }
            if (staleBeforeReload) return@launch
            val listed: Result<List<ManagedVault>> = try {
                Result.success<List<ManagedVault>>(canonicalVaults(vault.listVaults()))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure<List<ManagedVault>>(e)
            }
            synchronized(recipientLock) {
                if (cleared || generation != vaultMgmtGen || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                ) return@launch
                val actionFailure = outcome.exceptionOrNull()
                val listFailure = listed.exceptionOrNull()
                val actionError = actionFailure?.let { errorText(what, it) }
                _vaults.update { s ->
                    s.copy(
                        vaults = listed.getOrNull() ?: s.vaults,
                        activePath = active,
                        busy = false,
                        loading = false,
                        error = when {
                            actionError != null -> actionError
                            listFailure != null -> errorText("Tresorliste lesen", listFailure)
                            else -> null
                        },
                        createError = if (isCreate) actionError else s.createError,
                    )
                }
                val notice = outcome.getOrNull()
                if (actionFailure == null && notice != null) {
                    val suffix = if (listFailure != null) " Die Liste konnte nicht neu geladen werden." else ""
                    _state.update { it.copy(notice = notice + suffix) }
                }
            }
        }
    }

    /** Creates a named vault; the core owns name validation and duplicate detection. */
    fun createVault(name: String): Job? = runVaultAction("Tresor anlegen", isCreate = true) { vault ->
        val created = vault.createVault(name)
        "Tresor „${created.name}“ angelegt."
    }

    /** Deletes a named vault; the open vault itself is never deleted. */
    fun deleteVault(vault: ManagedVault): Job? {
        val active = _vaults.value.activePath ?: ownVault?.let(::activeVaultPath)
        if (active != null && sameVaultPath(vault.path, active)) {
            _vaults.update { it.copy(error = "Der geöffnete Tresor kann nicht gelöscht werden.") }
            return null
        }
        return runVaultAction("Tresor löschen") {
            it.deleteVault(vault.id)
            "Tresor „${vault.name}“ gelöscht."
        }
    }

    /** Fail closed: an unresolvable comparison counts as the same vault, never as distinct. */
    private fun sameVaultPath(a: String, b: String): Boolean {
        val left = runCatching { File(a).canonicalFile }.getOrNull()
        val right = runCatching { File(b).canonicalFile }.getOrNull()
        if (left != null && right != null) return left == right
        val absLeft = runCatching { File(a).absoluteFile }.getOrNull()
        val absRight = runCatching { File(b).absoluteFile }.getOrNull()
        if (absLeft != null && absRight != null) return absLeft == absRight
        return true
    }

    @MainThread
    fun prepareVaultExport(vault: ManagedVault): String? {
        val open = ownVault?.takeIf { _state.value.vaultState == VaultState.Own }
        if (open == null) {
            _vaults.update { it.copy(error = "Export: kein Tresor geöffnet.") }
            return null
        }
        val current = _vaults.value
        if (current.busy || current.loading) {
            _vaults.update { it.copy(error = "Es läuft bereits eine Tresor-Aktion.") }
            return null
        }
        // A sync writes through the same handle outside the write lock; exports need it quiet.
        if (activeSync != null || syncStarting || _state.value.syncBusy ||
            lastSync?.isActive == true || autoSyncTickJob?.isActive == true
        ) {
            _vaults.update { it.copy(error = "Export: während eines Abrufs nicht möglich.") }
            return null
        }
        if (!File(vault.path).isFile) {
            _vaults.update { it.copy(error = "Tresordatei nicht gefunden: ${vault.path}") }
            return null
        }
        // No autoSyncStop() here: activeExportToken below blocks ticks while the picker is open,
        // and picker-unavailable/cancel paths clear it again, so the scheduler never stays stopped.
        val generation = ++vaultMgmtGen
        val token = ++exportTokenSeq
        pendingExportVault = vault
        pendingExportToken = token
        pendingExportGen = generation
        activeExportToken = token
        _vaults.update { it.copy(busy = true, error = null, activePath = activeVaultPath(open)) }
        return "${vault.name}.girocrab"
    }

    @MainThread
    fun vaultExportPickerUnavailable() {
        val token = pendingExportToken
        val generation = pendingExportGen
        pendingExportVault = null
        pendingExportToken = 0
        pendingExportGen = 0
        clearExportToken(token)
        if (cleared || generation != vaultMgmtGen) return
        _vaults.update { it.copy(busy = false, error = "Die Dateiauswahl ist nicht verfügbar.") }
    }

    /** Copies the chosen `.girocrab` file to the SAF URI; cancelling leaves the vault untouched. */
    @MainThread
    fun finishVaultExport(uri: Uri?, app: Context): Job? {
        val vault = pendingExportVault
        val token = pendingExportToken
        val generation = pendingExportGen
        pendingExportVault = null
        pendingExportToken = 0
        pendingExportGen = 0
        if (vault == null) {
            clearExportToken(token)
            if (uri != null && !cleared && generation == vaultMgmtGen) {
                _vaults.update { it.copy(busy = false, error = "Der Export wurde unterbrochen. Bitte erneut starten.") }
            }
            return null
        }
        if (uri == null) {
            clearExportToken(token)
            if (!cleared && generation == vaultMgmtGen) {
                _vaults.update { it.copy(busy = false) }
            }
            return null
        }
        val open = ownVault
        val stillOpen = open != null && _state.value.vaultState == VaultState.Own && open === ownVault
        return viewModelScope.launch {
            var problem: String? = null
            var stale = !stillOpen
            var staged: File? = null
            try {
                if (!stale) {
                    stale = withContext(ioDispatcher) {
                        // Hold the writer lock only for the checkpoint and the local staged copy:
                        // the checkpoint makes the main file self-contained, and the provider
                        // receives the staged copy after the lock is released. Provider I/O then
                        // cannot stall writers (#1085, #1090), and later vault writes or syncs
                        // cannot tear the snapshot being exported (#1083).
                        writeLock.withLock {
                            if (open == null || cleared || generation != vaultMgmtGen ||
                                ownVault !== open || _state.value.vaultState != VaultState.Own
                            ) return@withLock true
                            val active = open.openVaultPath
                            if (active != null && sameVaultPath(vault.path, active)) {
                                // Recheck and checkpoint share recipientLock with lock()/closeOwnVault()
                                // so the handle cannot be closed between the check and the native call
                                // (#1108). writeLock is always acquired before recipientLock (same order
                                // as the writer/reload paths), so no reverse-order deadlock is possible.
                                synchronized(recipientLock) {
                                    if (cleared || generation != vaultMgmtGen || ownVault !== open ||
                                        _state.value.vaultState != VaultState.Own
                                    ) return@withLock true
                                    open.checkpoint()
                                }
                            }
                            val source = File(vault.path)
                            if (!source.isFile) error("Tresordatei wurde nicht gefunden.")
                            val file = File.createTempFile(
                                "girocrab-export-", ".girocrab", app.cacheDir,
                            )
                            staged = file
                            source.copyTo(file, overwrite = true)
                            false
                        }
                    }
                }
                // The vault can be locked or replaced while the staged copy is written: re-check
                // the generation, handle and state before opening the picked destination (#1100).
                if (!stale) {
                    stale = synchronized(recipientLock) {
                        cleared || generation != vaultMgmtGen || open == null ||
                            ownVault !== open || _state.value.vaultState != VaultState.Own
                    }
                }
                if (!stale) {
                    val file = staged ?: error("Exportdatei wurde nicht vorbereitet.")
                    withContext(ioDispatcher) {
                        app.contentResolver.openOutputStream(uri)?.use { output ->
                            file.inputStream().use { input -> input.copyTo(output) }
                        } ?: error("Zieldatei lässt sich nicht öffnen")
                    }
                }
            } catch (e: CancellationException) {
                clearExportToken(token)
                if (!cleared && generation == vaultMgmtGen) {
                    _vaults.update { it.copy(busy = false) }
                }
                throw e
            } catch (e: Throwable) {
                problem = "Export nicht möglich (${e.javaClass.simpleName}: ${e.message})"
            } finally {
                staged?.delete()
            }
            clearExportToken(token)
            synchronized(recipientLock) {
                if (cleared || generation != vaultMgmtGen || open == null || ownVault !== open ||
                    _state.value.vaultState != VaultState.Own
                ) return@launch
                _vaults.update { it.copy(busy = false, error = problem) }
                if (problem == null && !stale) {
                    _state.update { it.copy(notice = "Tresor „${vault.name}“ exportiert.") }
                }
            }
        }
    }

    /** Flushes committed WAL frames before exporting, so the copy includes recent changes. */
    internal fun checkpointVault(vault: OwnVault? = ownVault): String? {
        if (vault == null) return "Kein Tresor geöffnet — Sicherung nicht erstellt."
        return try {
            vault.checkpoint()
            null
        } catch (e: Exception) {
            "Sicherung nicht erstellt: der Tresor konnte nicht auf die Platte geschrieben werden " +
                "(${e.javaClass.simpleName}: ${e.message})."
        }
    }

    // The Activity calls these on Main. Reserve the entire flow before showing either picker.
    @MainThread
    fun prepareBackupExport(password: String): Boolean {
        if (!beginBackup()) return false
        if (password.length < 8) {
            finishBackup("Das Passwort muss mindestens 8 Zeichen lang sein.")
            return false
        }
        pendingExportPassword = password
        return true
    }

    @MainThread
    fun prepareBackupRestore(): Boolean {
        if (!beginBackup()) return false
        awaitingRestoreDocument = true
        return true
    }

    @MainThread
    fun backupPickerUnavailable() {
        pendingExportPassword = null
        awaitingRestoreDocument = false
        finishBackup("Die Dateiauswahl ist nicht verfügbar.")
    }

    @MainThread
    fun finishBackupExport(uri: Uri?, app: Context): Job? {
        val password = pendingExportPassword
        pendingExportPassword = null
        if (password == null) {
            reportInterruptedPicker(uri)
            return null
        }
        if (uri == null) {
            finishBackup()
            return null
        }
        val vault = ownVault ?: run {
            finishBackup("Kein Tresor geöffnet — Sicherung nicht erstellt.")
            return null
        }
        return runBackup("Sicherung nicht erstellt") {
            var staged: File? = null
            try {
                // Same writer exclusion as the vault export: the checkpoint and backup read must
                // not race a vault write or a simultaneous raw export. The SAF copy happens after
                // the lock is released, from the closed temporary file.
                val problem = writeLock.withLock {
                    withContext(ioDispatcher) {
                        checkpointVault(vault)?.let { return@withContext it }
                        val file = File.createTempFile("girocrab-backup-", ".girocrab-backup", app.cacheDir)
                        staged = file
                        vault.writeBackup(file.path, password)
                        null
                    }
                }
                if (problem != null) return@runBackup problem
                val file = staged ?: error("Sicherung wurde nicht erstellt")
                withContext(ioDispatcher) {
                    app.contentResolver.openOutputStream(uri)?.use { output ->
                        file.inputStream().use { it.copyTo(output) }
                    } ?: error("Zieldatei lässt sich nicht öffnen")
                }
                null
            } finally {
                staged?.delete()
            }
        }
    }

    /** Remembers the built file while the SAF picker is open, so a recreated activity can export it. */
    @MainThread
    fun prepareCollectionExport(file: DebitFile): Boolean {
        if (file !in _state.value.collectionFiles) {
            _state.update { it.copy(collectionError = "Die Datei lässt sich nicht exportieren.") }
            return false
        }
        pendingCollectionExport = file
        return true
    }

    /** Consumes the file remembered by [prepareCollectionExport] (the picker result arrives later). */
    @MainThread
    fun takePendingCollectionExport(): DebitFile? {
        val file = pendingCollectionExport
        pendingCollectionExport = null
        return file
    }

    /**
     * Removes a destination created by the SAF picker; documents providers may expose deletion
     * either way. Returns whether the destination was actually removed, so the caller can warn
     * about a possible partial file when cleanup failed.
     */
    private fun deleteCollectionExportDestination(app: Context, target: Uri): Boolean {
        val deleted = runCatching { DocumentsContract.deleteDocument(app.contentResolver, target) }.getOrDefault(false)
        return deleted || runCatching { app.contentResolver.delete(target, null, null) > 0 }.getOrDefault(false)
    }

    /** Names a possible partial file when a failed export could not remove its destination. */
    private fun collectionExportCleanupWarning(target: Uri, removed: Boolean): String =
        if (removed) "" else " Die Zieldatei (${target.lastPathSegment ?: "Ziel"}) konnte nicht " +
            "entfernt werden; es bleibt möglicherweise eine unvollständige Datei zurück."

    private class CollectionExportAborted : Exception()

    /** Writes one built `pain.008` file to the document the user picked from the sheet. */
    @MainThread
    fun finishCollectionExport(uri: Uri?, app: Context, file: DebitFile?): Job? {
        val exportFile = file ?: run {
            // After process death while the picker was open the pending file lives only in ViewModel
            // memory; still delete the SAF destination so no empty file is left behind.
            return if (uri != null) viewModelScope.launch(ioDispatcher) {
                deleteCollectionExportDestination(app, uri)
            } else null
        }
        val target = uri ?: return null
        val vault = ownVault
        val exportAccountId = _state.value.collectionAccountId
        fun startAllowed(): Boolean {
            val state = _state.value
            return !state.privacyMode && state.vaultState == VaultState.Own &&
                exportFile in state.collectionFiles
        }
        if (vault == null || !startAllowed()) {
            // The file may have left the collection (closed sheet / edit lines) while the picker
            // was open: do not leave the empty destination behind. Provider IPC belongs on IO.
            return viewModelScope.launch(ioDispatcher) {
                val removed = deleteCollectionExportDestination(app, target)
                // A lock, privacy switch or vault change while the picker was open must not
                // post this error into the fresh state (same guard as reportFailure).
                if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own) return@launch
                val message = "Die Datei lässt sich nicht exportieren." +
                    collectionExportCleanupWarning(target, removed)
                _state.update { state ->
                    val sameSheet = state.collectionOpen && state.collectionAccountId == exportAccountId
                    state.copy(
                        collectionError = if (sameSheet) message else state.collectionError,
                        error = if (sameSheet) state.error else message,
                    )
                }
            }
        }
        val token = collectionExportTokenSeq.incrementAndGet()
        val invalidationEpoch = collectionExportGeneration
        activeCollectionExportTokens.add(token)
        // Validity combines this export's own token with the shared invalidation for privacy
        // changes, locking and vault changes; starting another export must not cancel this one.
        // The collection file list still invalidates an export when the sheet leaves that file.
        fun exportAllowed(): Boolean {
            val state = _state.value
            return !cleared && activeCollectionExportTokens.contains(token) &&
                invalidationEpoch == collectionExportGeneration && ownVault === vault &&
                state.vaultState == VaultState.Own && !state.privacyMode &&
                exportFile in state.collectionFiles
        }
        fun reportFailure(message: String, destinationRemoved: Boolean = true) {
            if (cleared || ownVault !== vault) return
            val state = _state.value
            if (state.vaultState != VaultState.Own) return
            val text = message + collectionExportCleanupWarning(target, destinationRemoved)
            _state.update {
                val sameSheet = it.collectionOpen && it.collectionAccountId == exportAccountId
                it.copy(
                    collectionError = if (sameSheet) text else it.collectionError,
                    // Keep the explanation visible even after the sheet closed or switched to
                    // its lines; the global error survives that transition and is shown as snackbar.
                    error = text,
                    notice = null,
                )
            }
        }
        return viewModelScope.launch {
            var aborted = false
            var destinationRemoved = true
            try {
                val problem = withContext(ioDispatcher) {
                    try {
                        // A lock, privacy switch or vault change during a slow SAF provider must
                        // stop the write itself, not just suppress the success notice afterwards.
                        if (!exportAllowed()) throw CollectionExportAborted()
                        app.contentResolver.openOutputStream(target)?.use { output ->
                            val bytes = exportFile.xml.toByteArray(Charsets.UTF_8)
                            var offset = 0
                            while (offset < bytes.size) {
                                if (!exportAllowed()) throw CollectionExportAborted()
                                val count = minOf(4096, bytes.size - offset)
                                output.write(bytes, offset, count)
                                offset += count
                            }
                            if (!exportAllowed()) throw CollectionExportAborted()
                        } ?: error("Zieldatei lässt sich nicht öffnen")
                        null
                    } catch (_: CollectionExportAborted) {
                        aborted = true
                        // The destination can hold a truncated file after the last chunk.
                        destinationRemoved = deleteCollectionExportDestination(app, target)
                        null
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        deleteCollectionExportDestination(app, target)
                        throw e
                    } catch (e: Exception) {
                        destinationRemoved = deleteCollectionExportDestination(app, target)
                        "Datei konnte nicht gespeichert werden (${e.javaClass.simpleName}: ${e.message})."
                    }
                }
                if (aborted) {
                    reportFailure("Export unterbrochen — die Datei wurde nicht gespeichert.", destinationRemoved)
                    return@launch
                }
                if (problem != null) {
                    reportFailure(problem, destinationRemoved)
                    return@launch
                }
                // The vault may have been locked or privacy mode enabled while the document
                // provider was writing; a stale completion must not post into the fresh state.
                // The complete file is left in place.
                if (!exportAllowed()) return@launch
                _state.update { state ->
                    val sameSheet = state.collectionOpen && state.collectionAccountId == exportAccountId
                    state.copy(
                        collectionError = if (sameSheet) null else state.collectionError,
                        notice = "Datei gespeichert: ${exportFile.fileName}",
                    )
                }
            } finally {
                activeCollectionExportTokens.remove(token)
            }
        }
    }

    @MainThread
    fun collectionExportPickerUnavailable() {
        pendingCollectionExport = null
        _state.update { it.copy(collectionError = "Die Dateiauswahl ist nicht verfügbar.") }
    }

    @MainThread
    fun stageBackupRestore(uri: Uri?, app: Context): Job? {
        if (!awaitingRestoreDocument) {
            reportInterruptedPicker(uri)
            return null
        }
        awaitingRestoreDocument = false
        if (uri == null) {
            finishBackup()
            return null
        }

        return viewModelScope.launch {
            var staged: File? = null
            var problem: String? = null
            try {
                val name = withContext(ioDispatcher) {
                    val file = File.createTempFile("girocrab-restore-", ".incoming", app.cacheDir)
                    staged = file
                    app.contentResolver.openInputStream(uri)?.use { input ->
                        file.outputStream().use { input.copyTo(it) }
                    } ?: error("Quelldatei lässt sich nicht öffnen")
                    require(file.length() > 0) { "Sicherung ist leer" }
                    restoreDisplayName(app, uri)
                }
                pendingRestoreFile = staged
                _backup.update { it.copy(restoreFileName = name) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                problem = "Sicherung nicht gelesen (${e.javaClass.simpleName}: ${e.message})."
            } finally {
                if (pendingRestoreFile == null) {
                    staged?.delete()
                    finishBackup(problem)
                }
            }
        }
    }

    @MainThread
    fun cancelBackupRestore() {
        val staged = pendingRestoreFile ?: pendingRestore?.file ?: return
        pendingRestoreFile = null
        pendingRestore = null
        staged.delete()
        finishBackup()
    }

    /**
     * Checks the staged backup for adoptable legacy RAH-10 keys (GCI-FD-2). If the core
     * returns a prompt, the restore waits for [confirmLegacyRah10Restore]; otherwise it
     * proceeds with default-deny. Existing tests and callers without a confirmation UI
     * therefore never adopt keys silently.
     */
    @MainThread
    fun restoreBackup(password: String): Job? {
        val staged = pendingRestoreFile ?: return null
        pendingRestoreFile = null
        _backup.update { it.copy(restoreFileName = null) }
        return runRestore(PendingRestore(staged, password, state = null))
    }

    /** The user confirmed [BackupUiState.restoreQuestion]. */
    @MainThread
    fun confirmRestore(): Job? {
        val request = pendingRestore ?: return null
        pendingRestore = null
        _backup.update { it.copy(restoreQuestion = null) }
        return runRestore(request)
    }

    /**
     * Resolves the pending restore after the user's explicit RAH-10 decision (GCI-FD-2).
     * The staged backup stays until the restore either replaces the vault or asks the
     * restore question; cancelling drops it and leaves the vault untouched.
     */
    @MainThread
    fun confirmLegacyRah10Restore(confirm: Boolean): Job? {
        val pending = pendingLegacyRah10Restore ?: return null
        pendingLegacyRah10Restore = null
        _backup.update { it.copy(legacyRah10Prompt = null) }
        return runRestore(
            PendingRestore(pending.first, pending.second, state = null, confirmLegacyRah10 = confirm),
        )
    }

    /** Dismissed without a choice: the vault is left untouched. */
    @MainThread
    fun cancelLegacyRah10Restore() {
        val pending = pendingLegacyRah10Restore ?: return
        pendingLegacyRah10Restore = null
        pending.first.delete()
        _backup.update { it.copy(legacyRah10Prompt = null) }
        finishBackup()
    }

    private fun runRestore(request: PendingRestore): Job = runBackup("Sicherung ließ sich nicht einspielen") {
        val vault = ownVault
        val locksBefore = backgroundLockCount
        try {
            if (vault == null) return@runBackup "Kein Tresor geöffnet — Wiederherstellen nicht möglich."
            var question: RestoreQuestion? = null
            var prompt: String? = null
            var notice: String? = null
            try {
                writeLock.withLock {
                    withContext(ioDispatcher) {
                        // The core never adopts device-bound RAH-10 keys without an explicit
                        // answer (GCI-FD-2): ask before the first preview/restore attempt.
                        val legacyPrompt = if (request.confirmLegacyRah10 == null) {
                            vault.legacyRah10ConfirmationMessage(request.file.path, request.password)
                        } else {
                            ""
                        }
                        if (legacyPrompt.isNotEmpty()) {
                            prompt = legacyPrompt
                        } else {
                            val confirmLegacyRah10 = request.confirmLegacyRah10 ?: false
                            question = restoreOrAsk(request.state, vault::restorePreview) { state ->
                                val outcome = vault.restoreConfirmedBackupWithLegacyRah10Confirmation(
                                    request.file.path,
                                    request.password,
                                    state,
                                    confirmLegacyRah10,
                                )
                                notice = outcome.notice
                                outcome.replaced
                            }
                        }
                    }
                }
            } finally {
                // Der Kern kann die Datenbank bereits verändert haben, wenn er einen Fehler
                // meldet (#2706). Den betroffenen Tresor schließen und beim Entsperren neu lesen.
                if (question == null && prompt == null && ownVault === vault) lock()
            }
            // Locked meanwhile, also in the background: the restore has to be started again.
            if ((question != null || prompt != null) && ownVault === vault &&
                !_state.value.backgroundLocked && backgroundLockCount == locksBefore
            ) {
                if (prompt != null) {
                    pendingLegacyRah10Restore = request.file to request.password
                    _backup.update { it.copy(legacyRah10Prompt = prompt) }
                } else {
                    pendingRestore = PendingRestore(
                        request.file,
                        request.password,
                        question!!.preview.state,
                        request.confirmLegacyRah10,
                    )
                    _backup.update { it.copy(restoreQuestion = question) }
                }
            }
            if (!notice.isNullOrEmpty()) {
                if (_backup.value.notice != null) clearBackupNotice()
                // Shown as a dialog by MainActivity: keys were skipped, re-setup may be needed.
                _backup.update { it.copy(notice = notice) }
            }
            null
        } finally {
            if (pendingRestore == null && pendingLegacyRah10Restore == null) request.file.delete()
        }
    }

    fun clearBackupProblem() = _backup.update { it.copy(problem = null) }
    fun clearBackupNotice() = _backup.update { it.copy(notice = null) }

    // ---- Weiteren Tresor zusammenführen (Block 4.8, iOS SyncFolder.merge) ----

    /** Muss unter [recipientLock] laufen; entfernt nur die eigene aktive Zwischenkopie. */
    private fun clearActiveMergeStage(file: File?, gen: Long) {
        if (file != null && activeMergeStageFile === file && activeMergeStageGen == gen) {
            activeMergeStageFile = null
            activeMergeStageGen = -1L
        }
    }

    /** Muss unter [recipientLock] laufen; gibt die laufende Zwischenkopie zum Löschen frei. */
    private fun discardActiveMergeStage() {
        activeMergeStageFile?.delete()
        activeMergeStageFile = null
        activeMergeStageGen = -1L
    }

    /** Aktiviert die Dateiauswahl (SAF) für eine andere Tresordatei. */
    @MainThread
    fun prepareMerge(): Boolean {
        if (_merge.value.busy) {
            _merge.update { it.copy(error = "Es läuft bereits ein Zusammenführen.") }
            return false
        }
        if (_state.value.vaultState != VaultState.Own || ownVault == null) {
            _merge.value = MergeUiState(error = "Kein Tresor geöffnet — Zusammenführen nicht möglich.")
            return false
        }
        synchronized(recipientLock) {
            mergeStageJob?.cancel()
            mergeStageJob = null
            ++mergeStageGen
            discardActiveMergeStage()
            pendingMergeFile?.delete()
            pendingMergeFile = null
            awaitingMergeDocument = true
            _merge.value = MergeUiState(busy = true)
        }
        return true
    }

    @MainThread
    fun mergePickerUnavailable() {
        awaitingMergeDocument = false
        _merge.value = MergeUiState(error = "Die Dateiauswahl ist nicht verfügbar.")
    }

    /**
     * Kopiert die gewählte Datei in den privaten Zwischenspeicher: der Kern öffnet und migriert
     * sie beim Zusammenführen in place, die SAF-Quelle darf er nicht schreiben. Danach steht die
     * Bestätigung an ([MergeUiState.fileName]); erst [confirmMerge] schreibt in den eigenen Tresor.
     */
    @MainThread
    fun stageMergeDocument(uri: Uri?, app: Context): Job? {
        if (!awaitingMergeDocument) return null
        awaitingMergeDocument = false
        if (uri == null) {
            _merge.value = MergeUiState()
            return null
        }
        val vault = ownVault
        if (cleared || vault == null || _state.value.vaultState != VaultState.Own) {
            _merge.value = MergeUiState()
            return null
        }
        val stageGen = mergeStageGen
        mergeStageJob?.cancel()
        var staged: File? = null
        val job = viewModelScope.launch {
            try {
                val name = withContext(ioDispatcher) {
                    // Check and create atomically with respect to prepare/cancel/close:
                    // a cancelled predecessor must not sweep after a replacement staged its file.
                    val file = synchronized(recipientLock) {
                        if (!isActive || stageGen != mergeStageGen) {
                            throw CancellationException("Zusammenführen abgebrochen")
                        }
                        File.createTempFile("girocrab-merge-", ".girocrab", app.cacheDir).also {
                            staged = it
                            activeMergeStageFile = it
                            activeMergeStageGen = stageGen
                        }
                    }
                    app.contentResolver.openInputStream(uri)?.use { input ->
                        file.outputStream().use { output ->
                            val buffer = ByteArray(16 * 1024)
                            var total = 0L
                            while (true) {
                                if (!isActive) throw CancellationException("Zusammenführen abgebrochen")
                                val read = input.read(buffer)
                                if (read < 0) break
                                total += read
                                if (total > MAX_MERGE_VAULT_BYTES) {
                                    throw IllegalArgumentException("Die Datei ist zu groß (maximal 512 MB).")
                                }
                                output.write(buffer, 0, read)
                            }
                        }
                    } ?: error("Quelldatei lässt sich nicht öffnen")
                    require(file.length() > 0L) { "Die gewählte Datei ist leer" }
                    restoreDisplayName(app, uri)
                }
                synchronized(recipientLock) {
                    if (cleared || stageGen != mergeStageGen || ownVault !== vault ||
                        _state.value.vaultState != VaultState.Own) {
                        staged?.delete()
                        clearActiveMergeStage(staged, stageGen)
                        // The staging operation was discarded by a mode/lock change. Its
                        // generation still owns the reservation, so release it; an older job
                        // must not clear a newer selection's busy state.
                        if (!cleared && stageGen == mergeStageGen && _merge.value.busy) {
                            _merge.value = MergeUiState()
                        }
                        return@launch
                    }
                    pendingMergeFile?.delete()
                    pendingMergeFile = staged
                    clearActiveMergeStage(staged, stageGen)
                    _merge.value = MergeUiState(fileName = name)
                }
            } catch (e: CancellationException) {
                staged?.delete()
                synchronized(recipientLock) { clearActiveMergeStage(staged, stageGen) }
                throw e
            } catch (e: Exception) {
                staged?.delete()
                synchronized(recipientLock) { clearActiveMergeStage(staged, stageGen) }
                if (stageGen == mergeStageGen && !cleared) {
                    _merge.value = MergeUiState(
                        error = "Datei nicht gelesen (${e.javaClass.simpleName}: ${e.message}).",
                    )
                }
            }
        }
        mergeStageJob = job
        return job
    }

    /** Bestätigt das Zusammenführen mit dem eigenen Schlüssel; bei fremdem Schlüssel fragt der Dialog. */
    fun confirmMerge() = runMerge(remoteKey = null)

    /**
     * Zweiter Versuch mit dem Base64-Schlüssel des anderen Geräts (wie iOS `remoteKey`).
     * Der Schlüssel bleibt nur im Aufruf; der Puffer wird danach genullt.
     */
    fun submitMergeKey(keyBase64: String) {
        val key = try {
            Base64.getDecoder().decode(keyBase64.trim())
        } catch (_: IllegalArgumentException) {
            _merge.update { it.copy(error = "Der Schlüssel ist kein gültiger Base64-Text.") }
            return
        }
        if (key.size != NativeVaultOpener.MASTER_KEY_BYTES) {
            key.fill(0)
            _merge.update { it.copy(error = "Der Schlüssel muss 32 Byte lang sein.") }
            return
        }
        runMerge(key)
    }

    private fun runMerge(remoteKey: ByteArray?) {
        val staged = pendingMergeFile
        if (staged == null) {
            remoteKey?.fill(0)
            return
        }
        if (_merge.value.busy) {
            remoteKey?.fill(0)
            return
        }
        if (!staged.exists() || staged.length() <= 0L) {
            // The core would open a missing path as a new, empty vault and report "keine
            // Änderungen" after merging nothing; require the staged copy to still be there.
            remoteKey?.fill(0)
            pendingMergeFile = null
            _merge.update {
                it.copy(
                    busy = false,
                    error = "Die ausgewählte Tresordatei ist nicht mehr verfügbar. " +
                        "Bitte wähle die Datei erneut aus.",
                    // The staged copy is gone, so a key-entry retry cannot work; show the
                    // error-only dialog instead of looping with a cleared key field.
                    keyNeeded = false,
                    fileName = null,
                )
            }
            return
        }
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            remoteKey?.fill(0)
            _merge.update { it.copy(error = "Kein Tresor geöffnet — Zusammenführen nicht möglich.") }
            return
        }
        _merge.update {
            it.copy(busy = true, error = null, keyNeeded = it.keyNeeded && remoteKey != null)
        }
        mergeJob = viewModelScope.launch {
            try {
                writeLock.withLock {
                    var committed = false
                    // No collection action may build from the pre-merge view while the merge is
                    // running. On success adoptOwn starts the settings reload; on a committed
                    // merge whose snapshot read fails, reloadSettings below refreshes the locks
                    // independently and keeps collection actions blocked if that read fails.
                    val locksWereLoaded = _state.value.collectionLocksLoaded
                    if (locksWereLoaded) {
                        _state.update { it.copy(collectionLocksLoaded = false) }
                    }
                    try {
                        val stats = withContext(ioDispatcher) {
                            if (remoteKey == null) vault.mergePeerSnapshot(staged.path)
                            else vault.mergeOtherVault(staged.path, remoteKey)
                        }
                        committed = true
                        val snapshot = withContext(ioDispatcher) { vault.snapshot() }
                        if (!isCurrent(vault) || _state.value.vaultState != VaultState.Own) return@withLock
                        // Same handle: adoptOwn re-reads settings/banks and resets the view state
                        // to the merged content without closing the vault.
                        adoptOwn(snapshot, vault)
                        pendingMergeFile = null
                        staged.delete()
                        _merge.value = MergeUiState(result = formatMergeStats(stats))
                    } catch (e: CancellationException) {
                        // The core may have finished the merge all the same: read before collecting.
                        if (isCurrent(vault)) ++mandatesOutdated
                        throw e
                    } catch (e: CoreException.WrongKey) {
                        if (!isCurrent(vault)) return@withLock
                        if (locksWereLoaded) {
                            _state.update { it.copy(collectionLocksLoaded = mandatesRead == mandatesOutdated) }
                        }
                        _merge.update {
                            it.copy(
                                busy = false,
                                keyNeeded = true,
                                error = if (remoteKey == null) {
                                    "Die Datei lässt sich mit dem Schlüssel dieses Geräts nicht öffnen. " +
                                        "Bitte den Base64-Schlüssel des anderen Geräts eingeben."
                                } else {
                                    "Der eingegebene Schlüssel öffnet die Datei nicht."
                                },
                            )
                        }
                    } catch (e: Exception) {
                        if (committed) {
                            // The merge is in the vault; only the reload failed. Retrying would
                            // merge new data again, so report the stale view instead.
                            if (isCurrent(vault)) {
                                pendingMergeFile = null
                                staged.delete()
                                _merge.value = MergeUiState(
                                    error = "Zusammengeführt, aber die Anzeige ließ sich nicht neu laden " +
                                        "(${e.javaClass.simpleName}: ${e.message}).",
                                )
                                // The merged fallback locks must be visible even though the full
                                // snapshot read failed; reloadSettings keeps the collection blocked
                                // until the mandates are read, too.
                                ++mandatesOutdated
                                closeCollection()
                                reloadSettings(vault)
                            }
                        } else if (isCurrent(vault)) {
                            // Not if a collection was interrupted meanwhile.
                            if (locksWereLoaded) {
                                _state.update { it.copy(collectionLocksLoaded = mandatesRead == mandatesOutdated) }
                            }
                            // A failed retry with the other vault's key must keep the key entry
                            // available; otherwise the next dialog retry runs without a key.
                            _merge.update {
                                it.copy(
                                    busy = false,
                                    keyNeeded = remoteKey != null,
                                    error = errorText("Zusammenführen", e),
                                )
                            }
                        }
                    }
                }
            } finally {
                remoteKey?.fill(0)
            }
        }
    }

    /** Schließt Bestätigungs-/Schlüssel-/Ergebnisdialog und verwirft die Zwischenkopie. */
    fun cancelMerge() {
        if (_merge.value.busy && mergeJob?.isActive == true) return
        synchronized(recipientLock) {
            ++mergeStageGen
            mergeStageJob?.cancel()
            mergeStageJob = null
            mergeJob?.cancel()
            mergeJob = null
            discardActiveMergeStage()
            pendingMergeFile?.delete()
            pendingMergeFile = null
            awaitingMergeDocument = false
            _merge.value = MergeUiState()
        }
    }

    // ---- Buchungsimport aus Datei (CSV/XML/CAMT/MT940) ----

    @MainThread
    fun fileImportPickerUnavailable() {
        setNotice("Die Dateiauswahl ist nicht verfügbar.")
    }

    @MainThread
    fun stageFileImport(uri: Uri?, app: Context): Job? {
        if (uri == null) return null
        if (_fileImport.value.importing) return null
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _fileImport.value = FileImportUiState(
                open = true,
                error = "Kein Tresor geöffnet — Import im Demo-Modus nicht möglich.",
            )
            return null
        }
        fileImportJob?.cancel()
        pendingFileImportBytes = null
        _fileImport.value = FileImportUiState(open = true, loading = true)

        val job = viewModelScope.launch {
            // Bleiben auch dann erhalten, wenn schon die erste Vorschau scheitert: Mehrkonten-
            // Dateien melden dann „Zielkonto wählen", und die Auswahl braucht Dateiname und Bytes.
            var loadedName: String? = null
            var loadedBytes: ByteArray? = null
            try {
                val staged = withContext(ioDispatcher) {
                    val name = restoreDisplayName(app, uri).ifBlank { "Importdatei" }
                    val bytes = readBoundedBytes(app, uri, MAX_FILE_IMPORT_BYTES)
                    validateFileImportSize(bytes.size.toLong())?.let { throw IllegalArgumentException(it) }
                    loadedName = name
                    loadedBytes = bytes
                    val initialPreview = vault.previewFileImport(bytes, name, null)
                    val initialTarget = resolveInitialImportTarget(
                        initialPreview.suggestedAccountId,
                        _state.value.data.accounts,
                    )
                    val effectivePreview = if (initialTarget != null) {
                        vault.previewFileImport(bytes, name, initialTarget)
                    } else {
                        initialPreview
                    }
                    Triple(name, bytes, initialTarget to effectivePreview)
                }
                if (!isActive || !isCurrent(vault) || !_fileImport.value.open) return@launch
                val (name, bytes, targetAndPreview) = staged
                pendingFileImportBytes = bytes
                _fileImport.value = FileImportUiState(
                    open = true,
                    fileName = name,
                    targetAccountId = targetAndPreview.first,
                    preview = targetAndPreview.second,
                    loading = false,
                )
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (!isActive || !isCurrent(vault) || !_fileImport.value.open) return@launch
                // Die Bytes bleiben, damit die Zielkontowahl trotz Vorschaufehler möglich ist.
                pendingFileImportBytes = loadedBytes
                _fileImport.update {
                    it.copy(
                        fileName = loadedName ?: it.fileName,
                        targetAccountId = null,
                        preview = null,
                        loading = false,
                        error = errorText("Datei-Vorschau", e),
                    )
                }
            }
        }
        fileImportJob = job
        return job
    }

    @MainThread
    fun selectFileImportTarget(accountId: Long?) {
        val current = _fileImport.value
        if (!current.open || current.importing) return
        if (current.targetAccountId == accountId && current.preview != null && current.error == null) return
        val bytes = pendingFileImportBytes ?: return
        val vault = ownVault ?: return

        fileImportJob?.cancel()
        // Eine alte Vorschau gehört zum alten Ziel und darf nach einem Fehler nicht stehen bleiben.
        _fileImport.update {
            it.copy(targetAccountId = accountId, preview = null, loading = true, error = null)
        }
        val fileName = current.fileName

        fileImportJob = viewModelScope.launch {
            try {
                val preview = withContext(ioDispatcher) {
                    vault.previewFileImport(bytes, fileName, accountId)
                }
                if (!isActive || !isCurrent(vault) || !_fileImport.value.open) return@launch
                _fileImport.update { it.copy(preview = preview, loading = false, error = null) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (!isActive || !isCurrent(vault) || !_fileImport.value.open) return@launch
                _fileImport.update { it.copy(loading = false, error = errorText("Datei-Vorschau", e)) }
            }
        }
    }

    @MainThread
    fun runFileImport(preserveCategories: Boolean, preserveNotes: Boolean): Job? {
        val current = _fileImport.value
        if (!current.open || current.importing || current.loading || current.preview == null) return null
        val bytes = pendingFileImportBytes ?: return null
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _fileImport.update { it.copy(error = "Kein Tresor geöffnet — Import nicht möglich.") }
            return null
        }

        _fileImport.update { it.copy(importing = true, error = null) }
        val fileName = current.fileName
        val targetAccountId = current.targetAccountId

        return viewModelScope.launch {
            writeLock.withLock {
                var committed = false
                try {
                    // Erst der Import, dann der Snapshot: hat der Kern geschrieben, darf ein
                    // fehlendes Neuladen nicht als „Import fehlgeschlagen“ erscheinen (#3651 review).
                    val result = withContext(ioDispatcher) {
                        vault.importFileData(
                            bytes,
                            fileName,
                            targetAccountId,
                            preserveCategories,
                            preserveNotes,
                        ).also { committed = true }
                    }
                    if (!isCurrent(vault)) return@withLock
                    val snapshot = try {
                        withContext(ioDispatcher) { vault.snapshot() }
                    } catch (e: CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        if (!isCurrent(vault)) return@withLock
                        fileImportStale(e)
                        return@withLock
                    }
                    ownSnapshot = snapshot
                    val notice = formatFileImportNotice(result)
                    // Auch der Import ersetzt den ganzen Snapshot; gespeicherte Einstellungen
                    // können sich geändert haben, die Logo-Abkürzung gilt nicht mehr (#940).
                    // Laufende Abrufe werden abgebrochen und eine späte Antwort verfällt über
                    // die Generation; Revision und Zustand stoßen das Neuladen an (#972, #981).
                    synchronized(recipientLock) {
                        merchantLogoCache.clear()
                        invalidateMerchantLogoLocked()
                        _state.update {
                            if (it.vaultState == VaultState.Own) {
                                it.copy(
                                    data = snapshot,
                                    notice = notice,
                                    noticeDomain = null,
                                    merchantLogo = null,
                                    merchantSettingsRevision = it.merchantSettingsRevision + 1,
                                )
                            } else it
                        }
                    }
                    pruneSelection()
                    reloadOfflineAccountIds(vault)
                    loadKnownRecipients(vault)
                    loadDepotHistory(); loadWealthHistory()
                    if (_state.value.analyticsCashflow.isNotEmpty() && _state.value.vaultState == VaultState.Own) {
                        reloadAnalytics(_state.value.analyticsMonths)
                    }
                    reloadFlowTotals()
                    reloadSplitShownCents()
                    reloadCategorySuggestions()
                    pendingFileImportBytes = null
                    _fileImport.value = FileImportUiState()
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (!isCurrent(vault)) return@withLock
                    if (committed) fileImportStale(e)
                    else _fileImport.update { it.copy(importing = false, error = errorText("Import", e)) }
                }
            }
        }
    }

    /**
     * Der Kern hat den Import bereits übernommen und nur das Neuladen scheitert. Ein zweiter
     * Versuch würde die Buchungen erneut anlegen (bei `targetAccountId == null` sogar ein neues
     * Archivkonto); der Import wird deshalb geschlossen und die Liste als veraltet gemeldet.
     */
    private fun fileImportStale(e: Exception) {
        pendingFileImportBytes = null
        _fileImport.value = FileImportUiState()
        _state.update {
            if (it.vaultState == VaultState.Own) it.copy(error = staleText("Import", e)) else it
        }
    }

    @MainThread
    fun dismissFileImport() {
        if (_fileImport.value.importing) return
        fileImportJob?.cancel()
        fileImportJob = null
        pendingFileImportBytes = null
        _fileImport.value = FileImportUiState()
    }

    private fun readBoundedFile(file: File, maxBytes: Long): ByteArray =
        file.inputStream().use { input ->
            val out = ByteArrayOutputStream()
            val buf = ByteArray(16 * 1024)
            var total = 0L
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                total += n
                if (total > maxBytes) {
                    throw IllegalArgumentException("Die Datei ist zu groß (maximal 25 MB).")
                }
                out.write(buf, 0, n)
            }
            out.toByteArray()
        }

    private fun readBoundedBytes(app: Context, uri: Uri, maxBytes: Long): ByteArray {
        app.contentResolver.openInputStream(uri)?.use { input ->
            val out = ByteArrayOutputStream()
            val buf = ByteArray(16 * 1024)
            var total = 0L
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                total += n
                if (total > maxBytes) {
                    throw IllegalArgumentException("Die Datei ist zu groß (maximal 25 MB).")
                }
                out.write(buf, 0, n)
            }
            return out.toByteArray()
        } ?: error("Quelldatei lässt sich nicht öffnen")
    }

    private fun beginBackup(): Boolean {
        if (_backup.value.busy) {
            _backup.update { it.copy(problem = "Es läuft bereits ein Sicherungsvorgang.") }
            return false
        }
        _backup.value = BackupUiState(busy = true)
        return true
    }

    private fun finishBackup(problem: String? = null) {
        _backup.update { it.copy(busy = false, problem = problem ?: it.problem, restoreFileName = null, restoreQuestion = null) }
    }

    private fun reportInterruptedPicker(uri: Uri?) {
        if (uri != null && !_backup.value.busy) {
            finishBackup("Der Sicherungsvorgang wurde unterbrochen. Bitte starte ihn erneut.")
        }
    }

    private fun runBackup(failure: String, work: suspend () -> String?): Job = viewModelScope.launch {
        performBackup(failure, work)
    }

    /** Runs backup work in the caller's coroutine so joining the caller's Job sees the result. */
    private suspend fun performBackup(failure: String, work: suspend () -> String?): String? {
        var problem: String? = null
        try {
            problem = work()
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            problem = "$failure (${e.javaClass.simpleName}: ${e.message})."
        } finally {
            // An open question keeps the restore going, no other backup may start meanwhile.
            if (pendingRestore == null && pendingLegacyRah10Restore == null) finishBackup(problem)
        }
        return problem
    }

    private fun restoreDisplayName(app: Context, uri: Uri): String {
        val queried = runCatching {
            app.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0) else null
            }
        }.getOrNull()
        return queried ?: uri.lastPathSegment ?: "Sicherung"
    }

    /**
     * Closes the handle without touching the state: a close that fails cannot be shown anywhere
     * (the screen it belonged to is already gone) and must not keep the lock from happening.
     */
    private fun closeOwnVault() {
        synchronized(recipientLock) {
            val vault = ownVault
            ownVault = null
            fileImportJob?.cancel()
            fileImportJob = null
            pendingFileImportBytes = null
            _fileImport.value = FileImportUiState()
            // Eine Zwischenkopie eines fremden Tresors gehört nicht auf ein gesperrtes Gerät.
            ++mergeStageGen
            mergeStageJob?.cancel()
            mergeStageJob = null
            mergeJob?.cancel()
            mergeJob = null
            discardActiveMergeStage()
            pendingMergeFile?.delete()
            pendingMergeFile = null
            awaitingMergeDocument = false
            _merge.value = MergeUiState()
            // Die Empfänger gehören zum geschlossenen Tresor (#2401) - nicht in den nächsten zeigen.
            // Dasselbe für wiederkehrende Zahlungen: ein anderer Tresor darf keine Serien erben.
            ++merchantHistoryGen
            ++depotHistoryGen
            invalidateMerchantLogoLocked()
            // Das Logo gehört zur Sitzung des Tresors, nicht in den nächsten.
            merchantLogoCache.clear()
            resetVaultManagement()
            synchronized(recurringPendingLock) {
                recurringPendingToken = null
                recurringPendingTarget = null
            }
            _state.update {
                it.copy(
                    knownRecipients = emptyList(),
                    merchantHistory = null,
                    depotHistory = emptyList(),
                    wealthHistory = emptyList(),
                    wealthHistoryOther = emptyList(),
                    wealthHistoryLoading = false,
                    wealthHistoryError = null,
                    depotHistoryDays = null,
                    merchantLogo = null,
                    recurring = emptyList(),
                    recoveryKey = null,
                    recurringError = null,
                    recurringPending = false,
                    recurringEpoch = it.recurringEpoch + 1,
                )
            }
            // Beim Sperren/Schließen die Vorschau-Dateien löschen; entschlüsselte Belege dürfen nicht
            // außerhalb des Tresors liegen bleiben (gleiche Regel wie im Apple-Client).
            clearPreviewFilesLocked()
            if (vault != null) closeQuietly(vault)
        }
    }

    private fun closeQuietly(vault: OwnVault) {
        try {
            vault.close()
        } catch (_: Exception) {
            // Deliberately dropped: see above.
        }
    }

    /** The activity is gone for good; the session handle must not outlive it. */
    override fun onCleared() {
        cleared = true
        autoSyncStop()
        pendingExportPassword = null
        pendingExportVault = null
        pendingCollectionExport = null
        pendingRestoreFile?.delete()
        pendingRestoreFile = null
        pendingLegacyRah10Restore?.first?.delete()
        pendingLegacyRah10Restore = null
        pendingRestore?.file?.delete()
        pendingRestore = null
        pendingMergeFile?.delete()
        pendingMergeFile = null
        synchronized(recipientLock) { discardActiveMergeStage() }
        retireTransfer()
        retireSync()
        closeOwnVault()
        super.onCleared()
    }

    fun clearError() = _state.update { it.copy(error = null) }
    fun setNotice(text: String) = _state.update { it.copy(notice = text, noticeDomain = null) }
    fun clearNotice() = _state.update { it.copy(notice = null, noticeDomain = null) }

    // ---- Selection / search / filters ----

    fun togglePrivacy() {
        ++collectionExportGeneration
        val next = !_state.value.privacyMode
        // Ein noch nicht angezeigter Hinweis könnte Buchungsdetails enthalten: beim Einschalten
        // des Datenschutzmodus darf er nicht nachträglich im Snackbar erscheinen.
        _state.update { it.copy(privacyMode = next, notice = if (next) null else it.notice) }
        // Datenschutzmodus an: bereits entschlüsselte Vorschauen verlassen den Cache.
        if (next) synchronized(recipientLock) { clearPreviewFilesLocked() }
        if (next) {
            // A payment waiting for TAN must not finish at the bank while privacy mode is on.
            val wasPaying = _state.value.transferBusy || activeTransfer != null
            val interrupted = retireTransferInOpenVault()
            _state.update {
                it.copy(
                    transferBusy = false, transferChallenge = null, transferPayee = null,
                    error = interrupted
                        ?: if (wasPaying) "Im Datenschutzmodus lassen sich keine Zahlungen senden." else it.error,
                )
            }
        }
    }

    fun setSearch(text: String) {
        val state = _state.value
        val derived = SearchQueryParser.analyze(text, state.data.categories).categoryId
        val applied = state.searchAppliedCategoryId
        val userCategory = applied == null &&
            (state.filter.categoryId != null || state.filter.uncategorizedOnly)
        val nextCategory = when {
            userCategory -> state.filter.categoryId
            else -> derived
        }
        val nextApplied = if (!userCategory && nextCategory != null && nextCategory == derived) derived else null
        _state.update { s ->
            s.copy(
                search = text,
                filter = if (nextCategory != s.filter.categoryId) s.filter.copy(categoryId = nextCategory) else s.filter,
                searchAppliedCategoryId = nextApplied,
                selectedBookingIds = emptySet(),
            )
        }
        refreshSelectionKpi()
        if (nextCategory != state.filter.categoryId) {
            reloadFlowTotals()
            reloadSplitShownCents()
        }
    }

    fun setRecoveryKey(key: String?) = _state.update { it.copy(recoveryKey = key) }

    /** Wie iOS: selection_flow hängt an Konten und Zeitraum, nicht an der lokalen Suche. */
    fun setFilter(filter: BookingFilter) {
        _state.update { s ->
            val categoryChanged = filter.categoryId != s.filter.categoryId ||
                filter.uncategorizedOnly != s.filter.uncategorizedOnly
            s.copy(
                filter = filter,
                searchAppliedCategoryId = if (categoryChanged) null else s.searchAppliedCategoryId,
                selectedBookingIds = emptySet(),
            )
        }
        refreshSelectionKpi()
        reloadFlowTotals()
        reloadSplitShownCents()
    }

    fun resetFilter() {
        _state.update { it.copy(filter = BookingFilter(), search = "", searchAppliedCategoryId = null, selectedBookingIds = emptySet()) }
        refreshSelectionKpi()
        reloadFlowTotals()
        reloadSplitShownCents()
    }

    fun selectAll() {
        _state.update { it.copy(scope = Scope.All, selectedBookingIds = emptySet()) }
        refreshSelectionKpi()
        reloadFlowTotals()
        reloadSplitShownCents()
        loadDepotHistory(); loadWealthHistory()
    }

    fun selectGroup(groupId: String) {
        _state.update { it.copy(scope = Scope.Group(groupId), selectedBookingIds = emptySet()) }
        refreshSelectionKpi()
        reloadFlowTotals()
        reloadSplitShownCents()
        loadDepotHistory(); loadWealthHistory()
    }

    fun selectAccount(accountId: String) {
        _state.update { it.copy(scope = Scope.OneAccount(accountId), selectedBookingIds = emptySet()) }
        refreshSelectionKpi()
        reloadFlowTotals()
        reloadSplitShownCents()
        loadDepotHistory(); loadWealthHistory()
    }

    /** Long-Press/erkannter Tap: die Buchung kommt zur Auswahl hinzu oder fällt heraus. */
    fun toggleBookingSelection(id: String) {
        _state.update { s ->
            val next = if (id in s.selectedBookingIds) s.selectedBookingIds - id else s.selectedBookingIds + id
            s.copy(selectedBookingIds = next)
        }
        refreshSelectionKpi()
    }

    /** Auswahl auf genau diese Buchung setzen (iOS `selectBooking`). */
    fun selectBooking(id: String) {
        _state.update { it.copy(selectedBookingIds = setOf(id)) }
        refreshSelectionKpi()
    }

    fun clearSelection() {
        _state.update { it.copy(selectedBookingIds = emptySet()) }
        refreshSelectionKpi()
    }

    /**
     * Fragt die KPI-Anteile genau für die aktuelle Auswahl an: nur numerische Kern-Ids im
     * eigenen Tresor, sortiert und dedupliziert; in Demo/Lock oder bei einer Nicht-Kern-Id
     * wird der Kern nicht gefragt und der Zustand geleert.
     */
    private fun refreshSelectionKpi() {
        val s = _state.value
        val wanted = s.selectedBookingIds
        val numeric = wanted.map { it.toLongOrNull() }
        val ids = if (s.vaultState == VaultState.Own && wanted.isNotEmpty() && numeric.all { it != null }) {
            numeric.filterNotNull().toSortedSet().toList()
        } else {
            emptyList()
        }
        loadSelectionKpi(ids)
    }

    /** Verschwundene Buchungen fallen aus Auswahl und KPI-Shares; nach Reloads/Edits. */
    private fun pruneSelection() {
        val s = _state.value
        if (s.selectedBookingIds.isEmpty()) return
        val alive = s.data.bookings.mapTo(HashSet()) { it.id }
        val kept = s.selectedBookingIds.filterTo(LinkedHashSet()) { it in alive }
        if (kept != s.selectedBookingIds) {
            _state.update { it.copy(selectedBookingIds = kept) }
        }
        refreshSelectionKpi()
    }

    /**
     * Die Einordnung der Ansicht kommt aus dem Kern: Umbuchungen zwischen eigenen Konten sind
     * keine Einnahme+Ausgabe, Erstattungen senken die Ausgaben (Kategorierolle). Der Aufruf
     * läuft auf dem IO-Dispatcher und wird verworfen, wenn Filter, Tresor oder Generation
     * gewechselt haben —iOS hält die Flow einer Ansicht ebenfalls an deren Kontext.
     */
    fun reloadFlowTotals() {
        // Monatskopf und Top-Kategorien hängen an denselben Hook-Punkten wie die Panel-Summen:
        // Tresorübernahme, Filter-/Kontoauswahl und Buchungsänderungen (Write/Import) müssen alle
        // die Kernwerte nachziehen, damit kein veralteter Monatskopf neben neuen Zeilen steht.
        reloadStreamTotals()
        val vault = ownVault
        val state = _state.value
        val own = vault != null && state.vaultState == VaultState.Own
        // Generation und Null-Reset in einem Schritt: eine alte Antwort darf zwischen
        // Filterwechsel und neuem Lauf keine veralteten Summen publizieren.
        val gen = synchronized(recipientLock) {
            ++flowTotalsGen
            _state.update { it.copy(flowTotals = null, flowTotalsLoading = own) }
            flowTotalsGen
        }
        if (!own || vault == null) return
        val ids = state.scopedAccountIds.map(::coreId)
        // Eine leere Auswahl heißt im Kern „alle Konten" (#337) — für eine leere Gruppe
        // dürfen wir also nicht die Summe des ganzen Tresors anzeigen.
        if (ids.isEmpty()) {
            synchronized(recipientLock) {
                val current = gen == flowTotalsGen &&
                    _state.value.vaultState == VaultState.Own && ownVault === vault
                if (current) _state.update {
                    it.copy(flowTotals = FlowTotals(0L, 0L), flowTotalsLoading = false)
                }
            }
            return
        }
        val from = state.filter.from?.toString()
        val to = state.filter.to?.toString()
        viewModelScope.launch(ioDispatcher) {
            val flow = try {
                vault.selectionFlow(ids, from, to)
            } catch (e: Exception) {
                // Kein Fehlerbanner: die Ansicht sagt, dass die Summen fehlen; ein
                // abgebrochener/alternativer Handle darf keine alten Werte publizieren.
                null
            }
            synchronized(recipientLock) {
                val current = gen == flowTotalsGen &&
                    _state.value.vaultState == VaultState.Own && ownVault === vault
                if (current) _state.update { it.copy(flowTotals = flow, flowTotalsLoading = false) }
            }
        }
    }

    /**
     * Monatskopf und Top-Kategorien der Buchungsansicht aus dem Kern (#3148), wie die
     * Auswertungsseite: `cashflow_by_period` für die Monatssummen und
     * `list_categories_filtered_amount` für die Kategoriebeträge. Der Kern berücksichtigt
     * Splitteile, Umbuchungen zwischen eigenen Konten und Kategorierollen. Eine fehlgeschlagene
     * Kernabfrage lässt [AppUiState.streamCoreTotals] auf `null` statt Ersatzsummen zu zeigen.
     */
    fun reloadStreamTotals() {
        val vault = ownVault
        val state = _state.value
        val own = vault != null && state.vaultState == VaultState.Own
        val gen = synchronized(recipientLock) {
            ++streamTotalsGen
            _state.update { it.copy(streamCoreTotals = null, streamCoreTotalsLoading = own) }
            streamTotalsGen
        }
        if (!own || vault == null) return
        val ids = state.scopedAccountIds.map(::coreId)
        // Eine leere Auswahl heißt im Kern „alle Konten“; für eine leere Gruppe gilt 0.
        if (ids.isEmpty()) {
            synchronized(recipientLock) {
                val current = gen == streamTotalsGen &&
                    _state.value.vaultState == VaultState.Own && ownVault === vault
                if (current) _state.update {
                    it.copy(
                        streamCoreTotals = StreamCoreTotals(emptyMap(), emptyList()),
                        streamCoreTotalsLoading = false,
                    )
                }
            }
            return
        }
        val filter = state.filter
        // `cashflow_by_period` liefert nur die letzten `count` Monate bis zum laufenden Monat
        // (Kern begrenzt count auf 1..60); ältere Monate bleiben ohne Kernantwort.
        val earliest = filterBookings(state.copy(search = ""))
            .minOfOrNull { YearMonth.from(it.bookingDate) }
        val count = (earliest?.let { ChronoUnit.MONTHS.between(it, YearMonth.now()).toInt() + 1 } ?: 1)
            .coerceIn(1, 60)
        streamTotalsLoad?.cancel()
        streamTotalsLoad = viewModelScope.launch(ioDispatcher) {
            val outcome = try {
                val cashflow = vault.cashflowByPeriod(
                    granularity = CorePeriodGranularity.MONTH,
                    count = count,
                    accountIds = ids,
                    respectInTotal = false,
                )
                // `untaggedOnly` ist ein Tag-Filter und darf nie für `filter.uncategorizedOnly`
                // (fehlende Kategorie) benutzt werden (#4102 review): der Tag-Filter bleibt
                // unabhängig über `tagIds` erhalten.
                val tagIds = filter.tagId?.let { listOf(coreId(it)) } ?: emptyList()
                // „Ohne Kategorie“ nur ohne ausgewählte Kategorie abfragen; bei gewählter
                // Kategorie würde das Aggregat sonst unabhängig von `coreStreamCategories`
                // fremde unkategorisierte Beträge anhängen (# CodeRabbit #4102 review).
                // Der unabhängige Tag-Filter bleibt über `tagIds` erhalten.
                val includeUncategorized = filter.direction != Direction.Income && filter.categoryId == null
                val uncategorized = if (includeUncategorized) {
                    abs(vault.uncategorizedFilteredAmount(
                        dateFrom = filter.from?.toString(),
                        dateTo = filter.to?.toString(),
                        accountIds = ids,
                        checked = null,
                        direction = CoreBookingDirection.EXPENSE,
                        amountMinCents = filter.minCents,
                        amountMaxCents = filter.maxCents,
                        tagIds = tagIds,
                        untaggedOnly = false,
                    ))
                } else 0L
                val categories = when {
                    filter.direction == Direction.Income -> mutableListOf()
                    // Bei „ohne Kategorie“ gehören keine kategorisierten Zeilen in die
                    // Top-Kategorien; nur der unkategorisierte Betrag aus dem Kern wird gezeigt.
                    filter.uncategorizedOnly -> mutableListOf()
                    else -> coreStreamCategories(
                        vault.listCategoriesFilteredAmount(
                            dateFrom = filter.from?.toString(),
                            dateTo = filter.to?.toString(),
                            accountIds = ids,
                            checked = null,
                            direction = CoreBookingDirection.EXPENSE,
                            amountMinCents = filter.minCents,
                            amountMaxCents = filter.maxCents,
                            tagIds = tagIds,
                            untaggedOnly = false,
                        ),
                        filter,
                    )
                }
                if (includeUncategorized && uncategorized > 0) {
                    // „Ohne Kategorie“ aus dem unterstützten Kern-Aggregat mit denselben
                    // Filtern wie die Auswertungsseite (#3189, #4102 review), nicht als
                    // Differenz zum Cashflow und nicht über eine nie gelieferte ID-0-Zeile.
                    categories += CategoryAmount(
                        id = "", name = "Ohne Kategorie", colorHex = 0xFF607D8B,
                        monthlyBudgetCents = null, amountCents = uncategorized,
                    )
                }
                Result.success(
                    StreamCoreTotals(
                        monthlyFlows = cashflow.mapNotNull { row ->
                            runCatching { YearMonth.parse(row.key) }.getOrNull()
                                ?.let { it to FlowTotals(row.incomeCents, row.expenseCents) }
                        }.toMap(),
                        topCategories = categories,
                    ),
                )
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(e)
            }
            synchronized(recipientLock) {
                if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                    gen != streamTotalsGen
                ) {
                    return@launch
                }
                _state.update {
                    it.copy(
                        streamCoreTotals = outcome.getOrNull(),
                        streamCoreTotalsLoading = false,
                    )
                }
            }
        }
    }

    /** Filtert die Kern-Kategoriezeilen nur nach den für `list_categories_filtered_amount` nicht
     * unterstützten App-Filtern; Beträge und Rollen bleiben unverändert vom Kern. */
    private fun coreStreamCategories(rows: List<CoreCategory>, filter: BookingFilter): MutableList<CategoryAmount> {
        val categoryId = filter.categoryId?.toLongOrNull()
        return rows.asSequence()
            // Neutral-Rolle ist im Kern eine Umbuchung (FlowKind::Transfer) und keine Ausgabe.
            .filter { it.effectiveRole != CoreCategoryRole.NEUTRAL }
            .filter { categoryId == null || it.id == categoryId }
            .map(::categoryAmount)
            .filter { it.amountCents > 0 }
            .toMutableList()
    }

    // ---- Dokumente lesen (Block 4.1a) ----

    /**
     * Liest nur das Abzeichen (`unseen_document_count`) im eigenen Tresor — für den Einstieg in
     * „Mehr“. Läuft auf [ioDispatcher] und prüft Handle und Modus unter [recipientLock]; ein
     * Fehler lässt das Abzeichen bei 0, statt den Start mit einer Meldung zu stören.
     */
    fun loadDocumentBadge() {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            synchronized(recipientLock) { ++documentsGen }
            _state.update { it.copy(unseenDocuments = 0) }
            return
        }
        // Dieselbe Generation wie die Dokumentliste: ein älterer Abzeichen-Read darf den Zähler
        // nicht zurücksetzen, nachdem `loadDocuments` (z. B. nach „gelesen“) ihn neuer publiziert hat.
        val gen = synchronized(recipientLock) { documentsGen }
        viewModelScope.launch(ioDispatcher) {
            val count = try {
                vault.unseenDocumentCount()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                return@launch
            }
            synchronized(recipientLock) {
                if (
                    cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                    documentsGen != gen
                ) {
                    return@launch
                }
                _state.update { it.copy(unseenDocuments = count) }
            }
        }
    }

    /**
     * 4.1a: Lädt Dokumentliste, Ungelesen-Zahl und die Konto-Ids aus dem Kern
     * (`list_all_documents`, `unseen_document_count`, `document_account_ids`). Der Filter geht
     * unverändert an den Kern; die App rechnet nur den Scope (Belege/Postbox) lokal. Nur im
     * eigenen Tresor und auf [ioDispatcher], das Ergebnis wird unter [recipientLock] gegen Handle,
     * Modus und Generation geprüft. [silent] wird für Hintergrund-Refreshes (Bank-Abruf) genutzt:
     * dabei bleibt die angezeigte Liste samt Ladezustand unangetastet.
     */
    fun loadDocuments(filter: DocumentFilter = DocumentFilter(), silent: Boolean = false) {
        val vault = ownVault
        val own = vault != null && _state.value.vaultState == VaultState.Own
        val gen = synchronized(recipientLock) {
            documentFilter = filter
            ++documentsGen
            _state.update {
                it.copy(
                    documentsLoading = own && !silent,
                    documentsError = null,
                    // Ein Hintergrund-Refresh nach einem Bank-Abruf darf die sichtbare Liste nicht
                    // kurz leeren oder das Ladezeichen aufblenden.
                    documents = if (!own) emptyList() else if (silent) it.documents else emptyList(),
                    // Ein fehlgeschlagener Filter-Reload im selben eigenen Tresor darf das
                    // Ungelesen-Abzeichen nicht löschen; der Erfolgspfad ersetzt den Zähler,
                    // ein Tresor- oder Moduswechsel setzt ihn zurück.
                    unseenDocuments = if (own) it.unseenDocuments else 0,
                    documentAccountIds = if (!own) emptyList() else if (silent) it.documentAccountIds else emptyList(),
                    // `documentConnectionAccountIds` und ihr Verbindungsnachweis bleiben bis zum
                    // nächsten Erfolg stehen; bei Fehler oder verspäteter Antwort darf der Screen
                    // nicht mit leeren/veralteten Ids validieren (#3602 follow-up).
                )
            }
            documentsGen
        }
        if (!own || vault == null) return
        // Ein älterer Load darf nicht weiter gegen denselben Kern-Handle laufen, nachdem ein
        // neuer Filter (z. B. bei jeder Suchtaste) angefordert wurde.
        documentsLoad?.cancel()
        documentsLoad = viewModelScope.launch(ioDispatcher) {
            val outcome = try {
                val docs = vault.listAllDocuments(filter)
                val unseen = vault.unseenDocumentCount()
                val accountIds = vault.documentAccountIds()
                val connectionIds = filter.connectionId?.let { vault.documentConnectionAccountIds(it) }
                    ?: emptyList()
                Result.success(DocumentsRead(docs, unseen, accountIds, connectionIds))
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(e)
            }
            synchronized(recipientLock) {
                if (
                    cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                    documentsGen != gen
                ) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { read ->
                        _state.update {
                            it.copy(
                                documents = read.documents,
                                unseenDocuments = read.unseen,
                                documentsLoading = false,
                                documentsError = null,
                                documentAccountIds = read.accountIds,
                                documentConnectionAccountIds = read.connectionIds,
                                documentConnectionAccountIdsFor = filter.connectionId,
                                documentsLoadedGen = gen,
                            )
                        }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(
                                documentsLoading = false,
                                documentsError = errorText("Dokumente", e),
                            )
                        }
                    },
                )
            }
        }
    }

    /** 4.1a: Markiert Dokumente über den Kern gelesen/ungelesen; danach wird neu gelesen. */
    fun markDocumentsSeen(docIds: List<Long>, seen: Boolean) {
        if (docIds.isEmpty()) return
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) return
        queueWriteWithAfter(
            what = if (seen) "Dokument als gelesen markieren" else "Dokument als ungelesen markieren",
            write = { v -> v.markDocumentsSeen(docIds, seen) },
            after = { loadDocuments(documentFilter) },
        )
    }

    /** 4.1a: Markiert alle ungelesenen Dokumente gelesen (`mark_all_documents_seen`), ohne Optimismus. */
    fun markAllDocumentsSeen() {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) return
        queueWriteWithAfter(
            what = "Alle Dokumente als gelesen markieren",
            write = { v -> v.markAllDocumentsSeen(null) },
            after = { loadDocuments(documentFilter) },
        )
    }

    // ---- Dokumente zuordnen und ablegen (Block 4.1b) ----

    /**
     * Führt einen Dokument-Schreibzugriff aus und liest die Liste mit demselben Filter neu.
     * Nichts wird optimistisch geändert; der Kern ist die Wahrheit. Auch nach einem Fehler wird
     * neu gelesen, weil ein Mehrfachzugriff schon vorher geschriebene Dokumente haben kann.
     */
    private fun queueDocumentWrite(
        what: String,
        reloadOnFailedWrite: Boolean = false,
        write: (OwnVault) -> Unit,
    ) {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) return
        lastWrite = viewModelScope.launch {
            // Ein Batch kann teilweise geschrieben haben, bevor er den ersten Fehler wirft:
            // dann muss der Kern-Snapshot trotzdem neu gelesen werden (Buchungs-/Konto-Abzeichen),
            // während die ursprüngliche Fehlermeldung erhalten bleibt.
            runWrite(what, vault, reloadOnFailedWrite = reloadOnFailedWrite, write = write)
            loadDocuments(documentFilter)
        }
    }

    /**
     * Mehrere Dokumente einzeln ändern: ein Fehler hält die übrigen nicht auf, der erste wird
     * danach gemeldet (wie iOS `changeDocuments`). Der Reload folgt in [queueDocumentWrite].
     */
    private fun queueDocumentBatch(what: String, docIds: List<Long>, change: (OwnVault, Long) -> Unit) {
        if (docIds.isEmpty()) return
        queueDocumentWrite(what, reloadOnFailedWrite = true) { v ->
            var failure: Throwable? = null
            for (id in docIds) {
                try {
                    change(v, id)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (failure == null) failure = e
                }
            }
            failure?.let { throw it }
        }
    }

    /** 4.1b: Hängt einen Beleg an eine Buchung (`attach_document_to_booking`), danach neu lesen. */
    fun attachDocumentToBooking(bookingId: Long, fileName: String, bytes: ByteArray) {
        queueDocumentWrite("Beleg an Buchung anhängen") { v ->
            v.attachDocumentToBooking(bookingId, fileName, bytes)
        }
    }

    /** 4.1b: Legt ein Dokument ohne Buchung an einem Konto ab (`attach_document_to_account`). */
    fun attachDocumentToAccount(
        accountId: Long,
        title: String,
        fileName: String,
        bytes: ByteArray,
        docType: String,
    ) {
        queueDocumentWrite("Dokument am Konto ablegen") { v ->
            v.attachDocumentToAccount(accountId, title, fileName, bytes, docType)
        }
    }

    /** 4.1b: Verknüpft ein Dokument mit einer Buchung oder hebt die Zuordnung auf. */
    fun linkDocument(docId: Long, bookingId: Long?) {
        queueDocumentWrite(if (bookingId == null) "Zuordnung aufheben" else "Dokument zuordnen") { v ->
            v.linkDocument(docId, bookingId)
        }
    }

    /** 4.1b: Ordnet mehrere Dokumente einer Buchung zu. */
    fun linkDocuments(docIds: List<Long>, bookingId: Long) {
        queueDocumentBatch("Dokumente zuordnen", docIds) { v, id -> v.linkDocument(id, bookingId) }
    }

    /** 4.1b: Hebt die Buchungszuordnung mehrerer Dokumente auf. */
    fun unlinkDocuments(docIds: List<Long>) {
        queueDocumentBatch("Zuordnung aufheben", docIds) { v, id -> v.linkDocument(id, null) }
    }

    /** 4.1b: Ordnet ein Dokument einem Konto zu oder nimmt die Konto-Zuordnung weg. */
    fun setDocumentAccount(docId: Long, accountId: Long?) {
        queueDocumentWrite(if (accountId == null) "Konto-Zuordnung aufheben" else "Dokument einem Konto zuordnen") { v ->
            v.setDocumentAccount(docId, accountId)
        }
    }

    /** 4.1b: Ordnet mehrere Dokumente einem Konto zu (`null` = ohne Konto). */
    fun setDocumentsAccount(docIds: List<Long>, accountId: Long?) {
        queueDocumentBatch(
            if (accountId == null) "Konto-Zuordnung aufheben" else "Dokumente einem Konto zuordnen",
            docIds,
        ) { v, id -> v.setDocumentAccount(id, accountId) }
    }

    /** 4.1b: Löscht ein gespeichertes Dokument (`delete_document`). */
    fun deleteDocument(docId: Long) {
        queueDocumentWrite("Dokument löschen") { v ->
            v.deleteDocument(docId)
            synchronized(recipientLock) { clearPreviewFilesForDocumentsLocked(setOf(docId)) }
        }
    }

    /** 4.1b: Löscht mehrere Dokumente; ein Fehler hält die übrigen nicht auf. */
    fun deleteDocuments(docIds: List<Long>) {
        queueDocumentBatch("Dokumente löschen", docIds) { v, id ->
            v.deleteDocument(id)
            synchronized(recipientLock) { clearPreviewFilesForDocumentsLocked(setOf(id)) }
        }
    }

    /**
     * 4.1b: Legt eine über SAF gewählte Datei ab. Die Bytes liegen bereits im Zwischenspeicher
     * (`cacheDir`), werden hier im IO-Thread gelesen und an den Kern gereicht. Der Kern ordnet
     * die Datei automatisch zu — im gewählten Konto (`documentFilter.accountId` bzw. [accountId]),
     * sonst über alle Konten; ohne Treffer bleibt sie in „Belege & Postbox“. Danach wird neu
     * gelesen, der Zwischenspeicher gelöscht und die Kern-Zusammenfassung als Hinweis gezeigt.
     */
    fun importDocument(fileName: String, stagedPath: String, accountId: Long? = null) {
        val staged = File(stagedPath)
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            runCatching { staged.delete() }
            _state.update { it.copy(notice = "Belege können nur im eigenen Tresor abgelegt werden.") }
            return
        }
        validateFileImportSize(staged.length())?.let { message ->
            runCatching { staged.delete() }
            _state.update { it.copy(notice = message) }
            return
        }
        val targetAccount = accountId ?: documentFilter.accountId
        lastWrite = viewModelScope.launch {
            var summary: String? = null
            val outcome = runWrite("Beleg ablegen", vault) { v ->
                val bytes = readBoundedFile(staged, MAX_FILE_IMPORT_BYTES)
                summary = v.autoMatchDocumentForAccount(fileName, bytes, null, targetAccount)
            }
            withContext(Dispatchers.IO) { runCatching { staged.delete() } }
            if (outcome == WriteOutcome.Written || outcome == WriteOutcome.WrittenStaleSnapshot) {
                // Die Kern-Zusammenfassung nennt Händler, Betrag und Datum; im Datenschutzmodus
                // darf sie nicht über den Snackbar der Root-Vorschau erscheinen (#3669 review).
                // Und nach einem Tresorwechsel während des Imports gehört sie nicht in den
                // neuen Kontext (gleiche Prüfung wie loadDocuments/openDocument).
                val currentVault = synchronized(recipientLock) {
                    !cleared && ownVault === vault && _state.value.vaultState == VaultState.Own
                }
                if (currentVault) {
                    val message = if (_state.value.privacyMode) {
                        "Beleg abgelegt."
                    } else {
                        summary?.let { "Beleg zugeordnet: $it" }
                            ?: if (targetAccount != null) {
                                "Kein passender Umsatz gefunden – beim Konto abgelegt"
                            } else {
                                "Kein passender Umsatz gefunden – in „Belege & Postbox“ abgelegt"
                            }
                    }
                    _state.update { it.copy(notice = message) }
                }
            }
            loadDocuments(documentFilter)
        }
    }

    /**
     * 4.1a: Schreibt die Bytes eines gespeicherten Dokuments im IO-Thread in `cacheDir/documents`
     * und öffnet die Datei über [FileProvider] mit `ACTION_VIEW`. Die Bytes bleiben in der
     * IO-Koroutine und werden nie im UI-Zustand gehalten; Link-Belege (negative Id, keine Bytes)
     * werden nicht geöffnet. Nach erfolgreichem Öffnen wird das Dokument als gelesen markiert.
     */
    @MainThread
    fun openDocument(app: Context, doc: DocumentInfo): Job? {
        if (!doc.canPreview) {
            _state.update {
                it.copy(
                    notice = if (doc.isLinkReceipt) {
                        "Link-Belege haben keine gespeicherte Datei zum Öffnen."
                    } else {
                        "Dieses Dokument hat keine gespeicherte Datei."
                    },
                )
            }
            return null
        }
        val state = _state.value
        if (state.privacyMode || state.backgroundLocked) {
            _state.update { it.copy(notice = "Belege werden im Datenschutzmodus nicht geöffnet.") }
            return null
        }
        val vault = ownVault
        if (vault == null || state.vaultState != VaultState.Own) return null
        // Generation beim Start: eine Bereinigung während des Schreibens (z. B. Datenschutzmodus
        // an und wieder aus) macht diesen Lauf ungültig, auch wenn der Zustand danach wieder passt.
        val genAtStart = synchronized(recipientLock) { previewGen }
        val job = viewModelScope.launch {
            var produced: File? = null
            val stored = try {
                withContext(ioDispatcher) {
                    // Vorschauen dürfen nicht größer sein als ein Import; sonst lädt der Kern
                    // eine beliebig große Bankdatei vollständig in den Heap (#3669 review).
                    if (doc.sizeBytes > MAX_FILE_IMPORT_BYTES) {
                        throw IllegalArgumentException("Die Datei ist zu groß (maximal 25 MB).")
                    }
                    val bytes = vault.getDocumentBytes(doc.id)
                    if (bytes.isEmpty()) return@withContext null
                    val dir = File(app.cacheDir, "documents").apply { mkdirs() }
                    synchronized(recipientLock) {
                        attachedCacheDir = app.cacheDir
                        previewDir = dir
                    }
                    // Id und laufbezogene UUID im Namen: gleichnamige Belege und parallele
                    // Vorschau-Jobs überschreiben sich nicht gegenseitig.
                    val uuid = java.util.UUID.randomUUID().toString()
                    val target = File(dir, previewDocumentFileName(doc.id, doc.fileName, doc.mimeType, uuid))
                    writePreviewFile(target) { it.writeBytes(bytes) }
                    // Erst nach erfolgreichem Schreiben als erzeugt merken; ein Fehlerpfad im
                    // Helfer löscht die angefangene Datei selbst.
                    produced = target
                    target
                }
            } catch (e: CancellationException) {
                // Auch ein Abbruch nach blockierendem writeBytes darf keine Datei zurücklassen.
                produced?.let { runCatching { it.delete() } }
                throw e
            } catch (e: Exception) {
                produced?.let { runCatching { it.delete() } }
                synchronized(recipientLock) {
                    val current = _state.value
                    if (
                        previewWriteAccepted(
                            cleared = cleared,
                            ownVaultMatches = ownVault === vault,
                            ownVaultOpen = current.vaultState == VaultState.Own,
                            privacyMode = current.privacyMode,
                            backgroundLocked = current.backgroundLocked,
                            previewGenAtStart = genAtStart,
                            previewGen = previewGen,
                        )
                    ) {
                        _state.update { it.copy(notice = errorText("Dokument öffnen", e)) }
                    }
                }
                return@launch
            }
            if (stored == null) {
                _state.update { it.copy(notice = "Dieses Dokument hat keine gespeicherte Datei.") }
                return@launch
            }
            // Ein blockierendes writeBytes endet auch nach Abbruch: erst nach dem Schreiben prüfen,
            // ob der Tresor noch offen und entsperrt, nicht im Datenschutzmodus und seit dem Start
            // nicht bereinigt wurde. Sonst die Datei wieder löschen, statt sie als Vorschau liegen
            // zu lassen.
            val accepted = synchronized(recipientLock) {
                val current = _state.value
                if (
                    !previewWriteAccepted(
                        cleared = cleared,
                        ownVaultMatches = ownVault === vault,
                        ownVaultOpen = current.vaultState == VaultState.Own,
                        privacyMode = current.privacyMode,
                        backgroundLocked = current.backgroundLocked,
                        previewGenAtStart = genAtStart,
                        previewGen = previewGen,
                    )
                ) {
                    false
                } else {
                    previewInUse[stored] = System.currentTimeMillis()
                    rememberPreviewFileLocked(stored)
                    persistPreviewLeasesLocked()
                    true
                }
            }
            if (!accepted) {
                runCatching { stored.delete() }
                if (_state.value.privacyMode) {
                    _state.update { it.copy(notice = "Belege werden im Datenschutzmodus nicht geöffnet.") }
                }
                return@launch
            }
            try {
                val uri = FileProvider.getUriForFile(app, "${app.packageName}.fileprovider", stored)
                val intent = Intent(Intent.ACTION_VIEW).apply {
                    setDataAndType(uri, doc.mimeType.ifBlank { "application/octet-stream" })
                    addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
                }
                app.startActivity(intent)
            } catch (e: Exception) {
                forgetPreviewFile(stored)
                _state.update { it.copy(notice = "Keine App zum Öffnen dieses Dokuments gefunden.") }
                return@launch
            }
            if (!doc.seen) markDocumentsSeen(listOf(doc.id), true)
        }
        documentPreviewLoad = job
        return job
    }

    /**
     * 4.1: Export stored documents into a folder tree chosen through SAF. The core writes the
     * year/document structure into a private cache directory; the cache is then copied into the
     * chosen tree and deleted. Links/references are skipped by the core because they have no file.
     */
    fun exportDocuments(app: Context, treeUri: Uri, docIds: List<Long>, subfolder: String): Job? {
        val state = _state.value
        if (state.vaultState != VaultState.Own) return null
        val vault = ownVault ?: return null
        if (state.privacyMode || state.backgroundLocked) {
            _state.update { it.copy(notice = "Belege werden im Datenschutzmodus nicht exportiert.") }
            return null
        }
        val label = subfolder.trim()
        val job = viewModelScope.launch {
            val dir = File(app.cacheDir, "document-export").let { root ->
                File(root, java.util.UUID.randomUUID().toString()).apply { mkdirs() }
            }
            try {
                val exported = withContext(ioDispatcher) {
                    val current = _state.value
                    if (
                        ownVault !== vault || current.vaultState != VaultState.Own ||
                        current.privacyMode || current.backgroundLocked
                    ) {
                        throw IllegalStateException("Export nicht mehr erlaubt.")
                    }
                    val count = vault.exportDocuments(dir.absolutePath, docIds, label)
                    val copied = copyDocumentTree(app.contentResolver, treeUri, dir)
                    if (copied.toLong() != count) {
                        throw IOException("Export unvollständig: $copied von $count Dateien kopiert.")
                    }
                    count
                }
                val target = if (label.isEmpty()) "" else " nach „$label“"
                _state.update { it.copy(notice = "$exported Belege$target exportiert.") }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                val current = _state.value
                if (ownVault === vault && current.vaultState == VaultState.Own) {
                    _state.update { it.copy(notice = errorText("Belege exportieren", e)) }
                }
            } finally {
                runCatching { dir.deleteRecursively() }
                dir.parentFile?.let { parent ->
                    if (parent.list().isNullOrEmpty()) runCatching { parent.delete() }
                }
            }
        }
        lastWrite = job
        return job
    }

    /** Merkt eine Vorschau; über [MAX_RETAINED_PREVIEWS] hinaus fliegt die älteste freie Datei. */
    private fun rememberPreviewFileLocked(file: File) {
        previewFiles.remove(file)
        previewFiles.add(file)
        trimPreviewFilesLocked()
    }

    /**
     * Verdichtet [previewFiles] auf [MAX_RETAINED_PREVIEWS], ohne eine Datei zu löschen, die ein
     * Viewer noch nutzt ([previewInUse]). Sind mehr Dateien in Nutzung, bleiben sie bis zur
     * Freigabe liegen; die nächste Verdichtung räumt sie dann ab.
     */
    private fun trimPreviewFilesLocked() {
        // Freigaben verfallen auch ohne Hintergrund-/Vordergrundwechsel (etwa in einer
        // durchgehenden Sitzung). Abgelaufene zuerst lösen, sonst blieben ihre Dateien für immer
        // als „in Nutzung“ geschützt und überschritten die 8-Dateien-/1-Stunden-Grenze.
        val now = System.currentTimeMillis()
        val active = previewLeasesAfterForeground(previewInUse, now)
        if (active.size != previewInUse.size) {
            previewInUse.clear()
            previewInUse.putAll(active)
            persistPreviewLeasesLocked()
        }
        val victims = previewEvictionVictims(previewFiles, previewInUse.keys, MAX_RETAINED_PREVIEWS)
        for (victim in victims) {
            previewFiles.remove(victim)
            runCatching { victim.delete() }
        }
    }

    /** Die Vorschau wurde nicht angezeigt: Datei und Merk-Eintrag entfernen. */
    private fun forgetPreviewFile(file: File) {
        synchronized(recipientLock) {
            previewFiles.remove(file)
            previewInUse.remove(file)
            runCatching { file.delete() }
            persistPreviewLeasesLocked()
        }
    }

    /**
     * Löscht alle entschlüsselten Vorschauen (Sperren, Tresorwechsel, Demo, onCleared) samt Resten
     * eines früheren Laufs im Cache-Ordner. Nur unter [recipientLock] aufrufen.
     */
    private fun clearPreviewFilesLocked() {
        ++previewGen
        val tracked = previewFiles.toList()
        previewFiles.clear()
        previewInUse.clear()
        attachedCacheDir?.let { runCatching { File(it, PREVIEW_LEASE_FILE).delete() } }
        tracked.forEach { runCatching { it.delete() } }
        // Ohne je geöffnete Vorschau ist [previewDir] nach einem Prozessneustart noch leer; der
        // zuletzt gemeldete `cacheDir` nennt denselben Ordner trotzdem.
        val dir = previewDir ?: attachedCacheDir?.let { File(it, "documents") }
        dir?.listFiles()?.forEach { runCatching { it.delete() } }
        clearStagedImportFilesLocked()
    }

    /**
     * Löscht zwischengespeicherte SAF-Belegimporte (`beleg-*.import`) im Cache-Wurzelordner.
     * Sie enthalten den Klartext eines gewählten Belegs und dürfen wie Vorschauen beim Sperren,
     * Datenschutzmodus, Demo oder Prozessstart nicht liegen bleiben. Nur unter [recipientLock].
     */
    private fun clearStagedImportFilesLocked() {
        val cacheDir = attachedCacheDir ?: previewDir?.parentFile ?: return
        cacheDir.listFiles()?.forEach { file ->
            if (
                file.isFile &&
                file.name.startsWith(STAGED_IMPORT_PREFIX) &&
                file.name.endsWith(STAGED_IMPORT_SUFFIX)
            ) {
                runCatching { file.delete() }
            }
        }
    }

    /**
     * Löscht entschlüsselte Vorschauen gelöschter Dokumente samt Freigaben, ohne Vorschauen
     * anderer Dokumente zu beschädigen. Dateinamen beginnen mit `"<docId>-"` (auch Altnamen ohne
     * UUID). Nur unter [recipientLock] aufrufen.
     */
    private fun clearPreviewFilesForDocumentsLocked(docIds: Set<Long>) {
        if (docIds.isEmpty()) return
        ++previewGen
        val prefixes = docIds.map { "$it-" }
        fun belongs(file: File): Boolean = prefixes.any { file.name.startsWith(it) }
        val removedTracked = previewFiles.filter { belongs(it) }
        previewFiles.removeAll { belongs(it) }
        removedTracked.forEach { runCatching { it.delete() } }
        val removedInUse = previewInUse.keys.filter { belongs(it) }
        removedInUse.forEach { previewInUse.remove(it) }
        if (removedInUse.isNotEmpty()) persistPreviewLeasesLocked()
        val dir = previewDir ?: attachedCacheDir?.let { File(it, "documents") }
        dir?.listFiles()?.forEach { file ->
            if (belongs(file)) runCatching { file.delete() }
        }
    }

    /**
     * Merkt den Cache-Ordner der App, damit Reste eines früheren Prozesses auch ohne vorherige
     * Vorschau beim Sperren oder Start entfernt werden. Ist bereits ein eigener Tresor offen,
     * bleibt der Cache unangetastet (dort können entschlüsselte Vorschauen liegen).
     */
    fun attachCacheDir(cacheDir: File) {
        synchronized(recipientLock) {
            attachedCacheDir = cacheDir
            if (previewDir == null) previewDir = File(cacheDir, "documents")
            val state = _state.value
            if (state.vaultState != VaultState.Own) {
                // Nach einem Prozessneustart im Sperrzustand dürfen keine entschlüsselten
                // Vorschauen liegen bleiben — auch nicht mit Freigabe eines früheren Viewers,
                // dessen Prozess mit dem Neustart bereits tot ist.
                clearPreviewFilesLocked()
            } else {
                // Freigaben eines früheren Prozesses überleben den Neustart: nur so bleibt eine
                // Datei, die ein danach gestarteter Viewer noch liest, vor der Bereinigung geschützt.
                restorePreviewLeasesLocked(cacheDir)
            }
        }
    }

    /** Schreibt die aktiven Freigaben (nur Dateiname und Zeitpunkt) für den nächsten Prozess. */
    private fun persistPreviewLeasesLocked() {
        val cacheDir = attachedCacheDir ?: return
        val sidecar = File(cacheDir, PREVIEW_LEASE_FILE)
        if (previewInUse.isEmpty()) {
            runCatching { sidecar.delete() }
            return
        }
        val text = previewInUse.entries.joinToString("\n") { (file, at) -> "${file.name}\t$at" }
        val tmp = File(cacheDir, "$PREVIEW_LEASE_FILE.tmp")
        runCatching {
            tmp.writeText(text)
            if (!tmp.renameTo(sidecar)) {
                tmp.delete()
                sidecar.writeText(text)
            }
        }
    }

    /**
     * Liest die Freigaben eines früheren Prozesses. Abgelaufene oder nicht mehr vorhandene Dateien
     * werden verworfen; aktive rücken wieder in [previewFiles] ein, damit sie nach Ablauf der Frist
     * bei der nächsten Verdichtung gelöscht werden können.
     */
    private fun restorePreviewLeasesLocked(cacheDir: File) {
        val dir = previewDir ?: File(cacheDir, "documents").also { previewDir = it }
        val sidecar = File(cacheDir, PREVIEW_LEASE_FILE)
        val raw = runCatching { sidecar.readText() }.getOrNull() ?: return
        val now = System.currentTimeMillis()
        val restored = decodePreviewLeases(raw)
            .mapNotNull { (name, sharedAt) ->
                val file = File(dir, name)
                if (
                    file.name == name && file.isFile &&
                    previewLeaseActive(sharedAt, now, PREVIEW_LEASE_TTL_MS)
                ) {
                    file to sharedAt
                } else {
                    null
                }
            }
            .sortedBy { it.second }
        for ((file, sharedAt) in restored) {
            previewInUse[file] = sharedAt
            previewFiles.add(file)
        }
        if (restored.isEmpty()) runCatching { sidecar.delete() } else persistPreviewLeasesLocked()
    }

    /**
     * Liest `shown_cents` für die kategorie-/tag-gefilterte Kernliste (#3148). Nur diese Abfrage
     * lässt den Kern Teile einer Splitbuchung eingrenzen (`narrows_parts`); der ungefilterte
     * Snapshot trägt den Wert nicht. Ohne Kategorie/Tag bleibt der Zustand `null` (die Liste zeigt
     * die ehrliche Teilezahl). Späte Antworten werden an Generation, Tresor und Modus verworfen.
     */
    fun reloadSplitShownCents() {
        val vault = ownVault
        val state = _state.value
        val own = vault != null && state.vaultState == VaultState.Own
        val filter = state.filter
        val active = own && (filter.categoryId != null || filter.tagId != null)
        // Generation und Null-Reset in einem Schritt: eine alte Antwort darf zwischen
        // Filterwechsel und neuem Lauf keine Beträge des alten Filters veröffentlichen.
        val gen = synchronized(recipientLock) {
            ++splitShownGen
            _state.update { it.copy(splitShownCents = null) }
            splitShownGen
        }
        if (!active || vault == null) return
        val accounts = state.scopedAccountIds.mapNotNull(String::toLongOrNull)
        // Eine leere Auswahl heißt im Kern „alle Konten" — für eine leere Gruppe also nicht fragen.
        if (accounts.isEmpty()) return
        val categoryId = filter.categoryId?.toLongOrNull()
        val tagId = filter.tagId?.toLongOrNull()
        splitShownLoad = viewModelScope.launch(ioDispatcher) {
            val cents = try {
                vault.splitShownCents(accounts, categoryId, tagId)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                // Kein Fehlerbanner: die Anzeige fällt auf die Zählung der Teile zurück.
                null
            }
            synchronized(recipientLock) {
                val current = !cleared && gen == splitShownGen &&
                    _state.value.vaultState == VaultState.Own && ownVault === vault
                if (current) {
                    _state.update {
                        it.copy(splitShownCents = cents?.mapKeys { (id, _) -> id.toString() })
                    }
                }
            }
        }
    }

    /** Setzt das Zeitfenster der Depotkarte; `null` = Karte nicht sichtbar (kein Kern-Abruf). */
    fun setDepotHistoryDays(days: Int?) {
        var changed = false
        synchronized(recipientLock) {
            if (_state.value.depotHistoryDays != days) {
                changed = true
                ++depotHistoryGen
                _state.update {
                    it.copy(
                        depotHistoryDays = days, depotHistory = emptyList(),
                        depotHistoryScopeKey = null,
                    )
                }
            }
        }
        if (changed && days != null) {
            loadDepotHistory(); loadWealthHistory()
        }
    }

    /**
     * #3927: total wealth history from the core (`Vault::wealth_history`) for the visible
     * window, using every counted account bucket and all tangible asset items.
     */
    fun loadWealthHistory() {
        var gen = 0
        var current: OwnVault? = null
        val state = synchronized(recipientLock) {
            val s = _state.value
            val own = ownVault != null && s.vaultState == VaultState.Own
            gen = ++wealthHistoryGen
            current = ownVault.takeIf { own }
            s
        }
        val days = state.depotHistoryDays
        if (current == null || days == null) {
            _state.update {
                it.copy(
                    wealthHistory = emptyList(), wealthHistoryOther = emptyList(),
                    wealthHistoryLoading = false, wealthHistoryError = null,
                )
            }
            return
        }
        val cashKinds = setOf(
            AccountKind.Giro, AccountKind.Savings, AccountKind.TimeDeposit,
            AccountKind.BuildingSavings, AccountKind.Wallet, AccountKind.Cash, AccountKind.Order,
        )
        // History keeps archived accounts until their archive cutoff; inHistory encodes the
        // user/group switch without inTotal's archived exclusion.
        val historyEligible = state.data.accounts.filterNot { it.hidden || !it.inHistory }
        // The core filters both series by currency; pass every eligible account so USD (or other)
        // accounts survive in wealthHistoryOtherCurrencies and EUR accounts when EUR is primary.
        val tangibleAccountIds = state.data.assets.map { it.accountId }.filter { it.isNotBlank() }.toSet()
        val plain = historyEligible.filter { it.id !in tangibleAccountIds }
        val cashIds = plain.filter { it.kind in cashKinds }.mapNotNull { it.id.toLongOrNull() }
        val depotIds = plain.filter { it.kind == AccountKind.Depot }.mapNotNull { it.id.toLongOrNull() }
        val liabilityIds = plain
            .filter { it.kind == AccountKind.CreditCard || it.kind == AccountKind.Loan }
            .mapNotNull { it.id.toLongOrNull() }
        val itemAccountIds = historyEligible
            .filter { it.currency.ifBlank { "EUR" } == "EUR" }
            .map { it.id }
            .toSet()
        val itemIds = state.data.assets
            .filter { it.accountId.isBlank() || it.accountId in itemAccountIds }
            .mapNotNull { it.id.toLongOrNull() }
        _state.update { it.copy(wealthHistoryLoading = true, wealthHistoryError = null) }
        val owner = current ?: return
        viewModelScope.launch(ioDispatcher) {
            val mainOutcome = runCatching {
                owner.wealthHistory(cashIds, depotIds, itemIds, liabilityIds, days.coerceAtLeast(0))
            }
            val otherOutcome = runCatching {
                owner.wealthHistoryOtherCurrencies(cashIds, depotIds, itemIds, liabilityIds, days.coerceAtLeast(0))
            }
            synchronized(recipientLock) {
                if (cleared || gen != wealthHistoryGen || ownVault !== owner ||
                    _state.value.vaultState != VaultState.Own
                ) {
                    return@launch
                }
                mainOutcome.fold(
                    onSuccess = { rows ->
                        // A failure of the foreign-currency query must not be swallowed: the
                        // EUR series stays, but the error is surfaced. A genuine empty
                        // success remains successful (no error).
                        val otherError = otherOutcome.exceptionOrNull()?.let {
                            errorText("Gesamtverlauf (Fremdwährungen)", it)
                        }
                        _state.update {
                            it.copy(
                                wealthHistory = rows,
                                wealthHistoryOther = otherOutcome.getOrElse { emptyList() },
                                wealthHistoryLoading = false,
                                wealthHistoryError = otherError,
                            )
                        }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(
                                wealthHistory = emptyList(),
                                wealthHistoryOther = emptyList(),
                                wealthHistoryLoading = false,
                                wealthHistoryError = errorText("Gesamtverlauf", e),
                            )
                        }
                    },
                )
            }
        }
    }

    /** 4.7: loads all crypto positions from the core's crypto accounts. */
    fun loadCryptoPositions() {
        val vault = ownVault?.takeIf { _state.value.vaultState == VaultState.Own }
        val gen = synchronized(recipientLock) {
            ++cryptoPositionsGen
            cryptoPositionsGen
        }
        if (vault == null) {
            _state.update { it.copy(cryptoPositions = emptyList(), cryptoLoading = false, cryptoError = null) }
            return
        }
        _state.update { it.copy(cryptoLoading = true, cryptoError = null) }
        lastWrite = viewModelScope.launch(ioDispatcher) {
            val outcome = runCatching {
                vault.listCryptoAccountIds().flatMap { vault.listCryptoPositions(it) }
            }
            synchronized(recipientLock) {
                if (cleared || gen != cryptoPositionsGen || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                ) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { rows ->
                        _state.update { it.copy(cryptoPositions = rows, cryptoLoading = false) }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(
                                cryptoPositions = emptyList(),
                                cryptoLoading = false,
                                cryptoError = errorText("Krypto-Positionen", e),
                            )
                        }
                    },
                )
            }
        }
    }

    /** 4.7: creates or updates a crypto position, creating a crypto account if needed. */
    fun saveCryptoPosition(
        initial: CryptoPositionRow?,
        symbol: String,
        quantity: Double,
        purchasePriceEur: Double?,
    ) {
        val cleanSymbol = symbol.trim().uppercase()
        if (cleanSymbol.isEmpty() || quantity <= 0.0) {
            _state.update { it.copy(error = "Krypto-Position braucht Symbol und Menge größer 0.") }
            return
        }
        writeThrough(
            "Krypto-Position speichern",
            { it },
            onResult = { if (it) loadCryptoPositions() },
        ) { v ->
            val accountId = initial?.accountId?.toLongOrNull()
                ?: v.listCryptoAccountIds().firstOrNull()
                ?: v.createCryptoAccount("Krypto")
            v.saveCryptoPosition(accountId, initial?.symbol, cleanSymbol, quantity, purchasePriceEur)
        }
    }

    /** 4.7: deletes one crypto position from its crypto account. */
    fun deleteCryptoPosition(position: CryptoPositionRow) {
        val accountId = position.accountId.toLongOrNull() ?: return
        writeThrough(
            "Krypto-Position löschen",
            { it },
            onResult = { if (it) loadCryptoPositions() },
        ) { v -> v.deleteCryptoPosition(accountId, position.symbol) }
    }

    /** 4.7: refreshes crypto prices and reloads the positions afterwards. */
    fun refreshCryptoPrices() {
        val vault = ownVault?.takeIf { _state.value.vaultState == VaultState.Own } ?: return
        val gen = synchronized(recipientLock) {
            val g = ++cryptoRefreshGen
            _state.update { it.copy(cryptoRefreshing = true) }
            g
        }
        lastWrite = viewModelScope.launch(ioDispatcher) {
            val outcome = runCatching { vault.refreshCryptoPrices() }
            val refreshed = if (outcome.isSuccess) runCatching { vault.snapshot() }.getOrNull() else null
            synchronized(recipientLock) {
                if (refreshed != null && ownVault === vault) {
                    ownSnapshot = refreshed
                }
                if (cleared || gen != cryptoRefreshGen || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                ) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { result ->
                        val notice = when {
                            result.error != null -> "Krypto-Kurse: ${result.error}"
                            result.unknown.isNotEmpty() -> {
                                val unknown = result.unknown.joinToString(", ")
                                "${result.updated} Krypto-Kurse aktualisiert; unbekannt: $unknown"
                            }
                            else -> "${result.updated} Krypto-Kurse aktualisiert."
                        }
                        _state.update {
                            it.copy(
                                cryptoRefreshing = false,
                                notice = notice,
                                data = refreshed ?: it.data,
                            )
                        }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(
                                cryptoRefreshing = false,
                                notice = errorText("Krypto-Kurse", e),
                            )
                        }
                    },
                )
            }
            if (!cleared && ownVault === vault && _state.value.vaultState == VaultState.Own) {
                loadCryptoPositions()
            }
        }
    }

    /** 4.7: loads the value history of one tangible asset for the history dialog. */
    fun openAssetItemHistory(asset: TangibleAsset) {
        val id = asset.id.toLongOrNull()
        if (id == null) {
            _state.update { it.copy(notice = "Sachwertverlauf gibt es nur für Werte aus dem Kern.") }
            return
        }
        val vault = ownVault?.takeIf { _state.value.vaultState == VaultState.Own } ?: return
        val gen = synchronized(recipientLock) {
            ++assetHistoryGen
            assetHistoryGen
        }
        _state.update {
            it.copy(
                assetHistoryItemId = asset.id,
                assetHistoryName = asset.name,
                assetHistoryPoints = emptyList(),
                assetHistoryLoading = true,
                assetHistoryError = null,
            )
        }
        assetHistoryJob = viewModelScope.launch(ioDispatcher) {
            val outcome = runCatching { vault.assetItemHistory(id) }
            synchronized(recipientLock) {
                if (cleared || gen != assetHistoryGen || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                ) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { points ->
                        _state.update { it.copy(assetHistoryPoints = points, assetHistoryLoading = false) }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(
                                assetHistoryPoints = emptyList(),
                                assetHistoryLoading = false,
                                assetHistoryError = errorText("Sachwertverlauf", e),
                            )
                        }
                    },
                )
            }
        }
    }

    /** Closes the tangible-asset history dialog and drops late results. */
    fun closeAssetItemHistory() {
        synchronized(recipientLock) { ++assetHistoryGen }
        _state.update {
            it.copy(
                assetHistoryItemId = null,
                assetHistoryName = "",
                assetHistoryPoints = emptyList(),
                assetHistoryLoading = false,
                assetHistoryError = null,
            )
        }
    }

    /** 4.7: changes the savings-plan lookback and reloads the selected depot detail. */
    fun setDepotSavingsMonths(months: Int) {
        val bounded = months.coerceIn(1, 60)
        _state.update { it.copy(depotSavingsMonths = bounded) }
        setDepotDetailsAccount(_state.value.depotDetailsAccountId)
    }

    /** 4.7: loads activities, value positions and savings plans of one selected depot. */
    fun setDepotDetailsAccount(accountId: String?) {
        val gen = synchronized(recipientLock) {
            ++depotDetailsGen
            depotDetailsGen
        }
        if (accountId == null) {
            _state.update {
                it.copy(
                    depotDetailsAccountId = null,
                    depotSecurityTransactions = emptyList(),
                    depotValuePositions = emptyList(),
                    depotSavingsPlans = emptyList(),
                    depotDetailsLoading = false,
                    depotDetailsError = null,
                )
            }
            return
        }
        val id = accountId.toLongOrNull()
        val vault = ownVault?.takeIf {
            _state.value.vaultState == VaultState.Own && id != null
        }
        _state.update {
            it.copy(
                depotDetailsAccountId = accountId,
                depotSecurityTransactions = emptyList(),
                depotValuePositions = emptyList(),
                depotSavingsPlans = emptyList(),
                depotDetailsLoading = vault != null,
                depotDetailsError = null,
            )
        }
        if (vault == null || id == null) return
        lastWrite = viewModelScope.launch(ioDispatcher) {
            val outcome = runCatching {
                val txs = vault.listSecurityTransactions(id)
                val positions = vault.depotValuePositions(id)
                val plans = vault.depotSavingsPlans(id, _state.value.depotSavingsMonths, 0)
                Triple(txs, positions, plans)
            }
            synchronized(recipientLock) {
                if (cleared || gen != depotDetailsGen || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                ) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { (txs, positions, plans) ->
                        _state.update {
                            it.copy(
                                depotSecurityTransactions = txs,
                                depotValuePositions = positions,
                                depotSavingsPlans = plans,
                                depotDetailsLoading = false,
                            )
                        }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(
                                depotSecurityTransactions = emptyList(),
                                depotValuePositions = emptyList(),
                                depotSavingsPlans = emptyList(),
                                depotDetailsLoading = false,
                                depotDetailsError = errorText("Depot-Details", e),
                            )
                        }
                    },
                )
            }
        }
    }

    /** 4.7: loads the core classification and override key for one holding. */
    fun openHoldingClassification(holding: Holding) {
        val vault = ownVault?.takeIf { _state.value.vaultState == VaultState.Own } ?: return
        val accountId = holding.accountId.toLongOrNull() ?: return
        val gen = synchronized(recipientLock) {
            ++classificationGen
            classificationUnsure = ClassificationFields()
            classificationGen
        }
        _state.update {
            it.copy(
                classificationHoldingId = holding.id,
                classificationAccountId = accountId,
                classificationKey = null,
                classificationAssetClass = "",
                classificationAssetClassSource = "",
                classificationInstrument = "",
                classificationInstrumentSource = "",
                classificationLoading = true,
                classificationError = null,
            )
        }
        lastWrite = viewModelScope.launch(ioDispatcher) {
            val outcome = runCatching { vault.classifiedAssets(accountId) }
            synchronized(recipientLock) {
                if (cleared || gen != classificationGen || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                ) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { rows ->
                        val row = matchHoldingClassification(rows, holding)
                        if (row?.securityKey == null) {
                            _state.update {
                                it.copy(
                                    classificationHoldingId = null,
                                    classificationLoading = false,
                                    notice = "Für diese Position ist keine Klassifikation verfügbar.",
                                )
                            }
                        } else {
                            _state.update {
                                it.copy(
                                    classificationKey = row.securityKey,
                                    classificationAssetClass = row.assetClass,
                                    classificationAssetClassSource = row.assetClassSource,
                                    classificationInstrument = row.instrument,
                                    classificationInstrumentSource = row.instrumentSource,
                                    classificationLoading = false,
                                )
                            }
                        }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(
                                classificationHoldingId = null,
                                classificationLoading = false,
                                notice = errorText("Klassifikation", e),
                            )
                        }
                    },
                )
            }
        }
    }

    /**
     * 4.7: saves the chosen overrides (`null` = automatic) and closes the dialog. Only changed fields
     * are written: each write gets a new time stamp, so an untouched one would replace a newer
     * choice of another device at the next merge.
     */
    fun saveHoldingClassification(assetClass: String?, instrument: String?) {
        val key = _state.value.classificationKey ?: return
        val (assetChanged, instrumentChanged) = synchronized(recipientLock) {
            val shown = _state.value
            ClassificationFields(
                classificationUnsure.assetClass || assetClass != shown.classificationAssetClassOverride,
                classificationUnsure.instrument || instrument != shown.classificationInstrumentOverride,
            )
        }
        if (!assetChanged && !instrumentChanged) {
            closeHoldingClassification()
            return
        }
        val accountId = _state.value.classificationAccountId
        val vault = ownVault
        var save = 0
        val gen = synchronized(recipientLock) {
            save = ++classificationSaves
            classificationUnsure = ClassificationFields(assetChanged, instrumentChanged)
            classificationGen
        }
        writeThrough(
            "Klassifikation speichern",
            { it },
            onResult = { success ->
                synchronized(recipientLock) {
                    if (classificationGen == gen) {
                        // a later save still has to decide: its choice must not vanish with the dialog
                        if (success && classificationSaves != save) return@synchronized
                        if (success) {
                            _state.update {
                                it.copy(
                                    classificationHoldingId = null,
                                    classificationAccountId = null,
                                    classificationKey = null,
                                    classificationError = null,
                                )
                            }
                        } else {
                            val message = _state.value.error ?: "Klassifikation konnte nicht gespeichert werden."
                            _state.update { it.copy(classificationError = message) }
                            // Beide Overrides sind eigene Kern-Transaktionen. Nach einem Teil-Erfolg
                            // die tatsächlich gespeicherten Werte nachladen, damit der Dialog nicht
                            // weiter einen veralteten „Kern“-Stand beschriftet; der Entwurf im
                            // Dialog bleibt unverändert (gleicher classificationKey).
                            if (accountId != null && vault != null) {
                                lastWrite = viewModelScope.launch(ioDispatcher) {
                                    val rows = runCatching { vault.classifiedAssets(accountId) }.getOrNull()
                                    val row = rows?.firstOrNull { it.securityKey == key } ?: return@launch
                                    synchronized(recipientLock) {
                                        if (classificationGen == gen && ownVault === vault &&
                                            _state.value.classificationKey == key && classificationSaves == save
                                        ) {
                                            classificationUnsure = ClassificationFields()
                                            _state.update {
                                                it.copy(
                                                    classificationAssetClass = row.assetClass,
                                                    classificationAssetClassSource = row.assetClassSource,
                                                    classificationInstrument = row.instrument,
                                                    classificationInstrumentSource = row.instrumentSource,
                                                )
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            },
        ) { v ->
            if (assetChanged) v.setAssetClassOverride(key, assetClass)
            if (instrumentChanged) v.setInstrumentOverride(key, instrument)
        }
    }

    /** Closes the classification dialog without writing. */
    fun closeHoldingClassification() {
        synchronized(recipientLock) { ++classificationGen }
        _state.update {
            it.copy(
                classificationHoldingId = null,
                classificationKey = null,
                classificationAssetClass = "",
                classificationAssetClassSource = "",
                classificationInstrument = "",
                classificationInstrumentSource = "",
                classificationLoading = false,
                classificationError = null,
            )
        }
    }

    /**
     * #3927: echter Depotwertverlauf aus dem Kern (`Vault::depot_value_history_aggregate`).
     * Nur für das sichtbare Zeitfenster der Depotkarte; ohne ausdrücklichen Konto-Scope zählt
     * der Kern alle Depots des Gesamtstands (inklusive Archiv-Abschneidung), bei einem
     * Gruppen-Scope die Konten dieser Gruppe und bei einem Konto nur dieses. Ein Scope ohne
     * auflösbare Depot-Konten löscht die Kurve statt auf alle Depots zurückzufallen. Handle,
     * Modus, Generation und Veröffentlichung laufen gemeinsam unter [recipientLock], damit ein
     * Tresorwechsel zwischen Prüfung und Update keine Kurve des vorherigen Tresors stehen lässt.
     */
    fun loadDepotHistory() {
        var gen = 0
        var current: OwnVault? = null
        val state = synchronized(recipientLock) {
            val s = _state.value
            val own = ownVault != null && s.vaultState == VaultState.Own
            gen = ++depotHistoryGen
            current = ownVault.takeIf { own }
            s
        }
        if (current == null) {
            _state.update { it.copy(depotHistory = emptyList(), depotHistoryScopeKey = null) }
            return
        }
        val days = state.depotHistoryDays
        if (days == null) {
            _state.update { it.copy(depotHistory = emptyList(), depotHistoryScopeKey = null) }
            return
        }
        val scopeIds = state.scopedAccountIds
        val accountIds = when (val scope = state.scope) {
            Scope.All -> emptyList()
            is Scope.Group -> scopeIds.mapNotNull(String::toLongOrNull)
            is Scope.OneAccount -> listOfNotNull(scope.accountId.toLongOrNull())
        }
        if (state.scope != Scope.All && (accountIds.size != scopeIds.size || accountIds.isEmpty())) {
            _state.update { it.copy(depotHistory = emptyList(), depotHistoryScopeKey = null) }
            return
        }
        val currency = depotHistoryCurrency(state.data, state.scope)
        val scopeKey = when (val sc = state.scope) {
            Scope.All -> "all"
            is Scope.Group -> "group:${sc.groupId}"
            is Scope.OneAccount -> "account:${sc.accountId}"
        }
        if (state.depotHistoryScopeKey != scopeKey) {
            _state.update {
                it.copy(
                    depotHistory = emptyList(), depotHistoryScopeKey = scopeKey,
                    depotHistoryCurrency = currency,
                )
            }
        }
        val owner = current ?: return
        viewModelScope.launch(ioDispatcher) {
            val outcome = runCatching { owner.depotValueHistory(accountIds, days.coerceAtLeast(0)) }
            synchronized(recipientLock) {
                if (cleared || gen != depotHistoryGen || ownVault !== owner ||
                    _state.value.vaultState != VaultState.Own
                ) {
                    return@synchronized
                }
                outcome.fold(
                    onSuccess = { rows -> _state.update { it.copy(depotHistory = rows, depotHistoryScopeKey = scopeKey, depotHistoryCurrency = currency) } },
                    onFailure = { e -> _state.update { it.copy(depotHistory = emptyList(), depotHistoryScopeKey = null, error = errorText("Depotverlauf", e)) } },
                )
            }
        }
    }

    /**
     * 4.7: user-initiated refresh of missing metal/asset prices. Only automatic items contact the
     * API; the core keeps the last known prices on network errors. A change reloads the snapshot.
     */
    private fun sameAssetPriceHandle(vault: OwnVault, gen: Int): Boolean =
        gen == assetPriceRefreshGen && ownVault === vault

    private fun sameAssetPriceOwner(vault: OwnVault, gen: Int): Boolean =
        sameAssetPriceHandle(vault, gen) && _state.value.vaultState == VaultState.Own

    fun refreshAssetPrices(force: Boolean = true) {
        val current = _state.value
        if (current.vaultState != VaultState.Own) {
            _state.update { it.copy(notice = "Metallkurse lassen sich nur im eigenen Tresor aktualisieren.") }
            return
        }
        if (current.assetPriceRefreshing) return
        val vault = ownVault ?: return
        val gen = synchronized(recipientLock) {
            val g = ++assetPriceRefreshGen
            _state.update { it.copy(assetPriceRefreshing = true) }
            g
        }
        lastWrite = viewModelScope.launch {
            try {
                val result = withContext(ioDispatcher) { vault.refreshAssetPrices(force) }
                val outcome = if (sameAssetPriceHandle(vault, gen) && result.requested) {
                    runWrite("Metallkurse aktualisieren", vault) {}
                } else null
                if (outcome == WriteOutcome.Dropped) return@launch
                if (!sameAssetPriceOwner(vault, gen)) return@launch
                val message = when {
                    result.error != null -> "Metallkurse konnten nicht geladen werden: ${result.error}"
                    result.requested && outcome == WriteOutcome.Written -> "Metallkurse aktualisiert"
                    result.requested -> null
                    else -> "Keine automatischen Metallkurse vorhanden."
                }
                if (message != null) _state.update { it.copy(notice = message) }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (ownVault === vault) {
                    writeLock.withLock {
                        if (ownVault !== vault) return@withLock
                        val refreshed = withContext(ioDispatcher) {
                            runCatching { vault.snapshot() }.getOrNull()
                        }
                        synchronized(recipientLock) {
                            if (refreshed != null && !cleared && ownVault === vault) ownSnapshot = refreshed
                            if (!cleared && ownVault === vault && _state.value.vaultState == VaultState.Own) {
                                _state.update {
                                    it.copy(
                                        notice = errorText("Metallkurse aktualisieren", e),
                                        data = refreshed ?: it.data,
                                    )
                                }
                            }
                        }
                    }
                }
            } finally {
                if (gen == assetPriceRefreshGen) {
                    _state.update { it.copy(assetPriceRefreshing = false) }
                }
            }
        }
    }

    /**
     * 4.8a: Lädt die Händler-Historie der offenen Buchung aus dem Kern (`merchant_history`).
     * Der Aufruf läuft nur im eigenen Tresor und auf [ioDispatcher]; das Ergebnis wird unter
     * [recipientLock] gegen Handle, Modus und Generation geprüft — eine Antwort eines anderen
     * Tresors oder einer inzwischen geöffneten Buchung wird verworfen. Ein Kernfehler erscheint in
     * [AppUiState.merchantHistory] (sichtbar, nicht als leere Karte).
     */
    fun loadMerchantHistory(booking: Booking) {
        val merchantKey = booking.merchantKey
        val accountId = booking.accountId.toLongOrNull()
        // Handle und Modus gemeinsam unter `recipientLock` lesen (#924): dazwischen darf kein
        // Adoptieren/Sperren liegen, sonst könnte der Auftrag mit einem schon geschlossenen
        // Handle starten und der Zustand an der neuen Buchung hängen bleiben.
        var gen = 0
        val vault: OwnVault? = synchronized(recipientLock) {
            val current = ownVault
            val own = current != null && _state.value.vaultState == VaultState.Own
            gen = ++merchantHistoryGen
            val entry = MerchantHistoryState(
                bookingId = booking.id,
                merchantKey = merchantKey,
                loading = own && merchantKey.isNotBlank() && accountId != null,
                error = if (own && merchantKey.isNotBlank() && accountId == null) {
                    "Händler-Historie: Konto der Buchung nicht lesbar (${booking.accountId})."
                } else {
                    null
                },
            )
            _state.update { it.copy(merchantHistory = entry) }
            if (own) current else null
        }
        if (vault == null || merchantKey.isBlank() || accountId == null) return
        merchantHistoryLoad = viewModelScope.launch(ioDispatcher) {
            val outcome = try {
                Result.success(vault.merchantHistory(merchantKey, accountId))
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(e)
            }
            synchronized(recipientLock) {
                if (
                    cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                    merchantHistoryGen != gen
                ) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { history ->
                        _state.update {
                            it.copy(
                                merchantHistory = MerchantHistoryState(
                                    bookingId = booking.id,
                                    merchantKey = merchantKey,
                                    history = history,
                                ),
                            )
                        }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(
                                merchantHistory = MerchantHistoryState(
                                    bookingId = booking.id,
                                    merchantKey = merchantKey,
                                    error = errorText("Händler-Historie", e),
                                ),
                            )
                        }
                    },
                )
            }
        }
    }
    /** 4.8a: Leert die Händler-Historie beim Schließen des Details; späte Antworten verfallen. */
    fun clearMerchantHistory() {
        synchronized(recipientLock) {
            ++merchantHistoryGen
            _state.update { it.copy(merchantHistory = null) }
        }
    }

    /**
     * 4.8b: verwirft laufende Logo-Abrufe und lässt späte Antworten verfallen. Nur unter
     * [recipientLock] aufrufen, weil [merchantLogoInFlight] und [merchantLogoGen] dann atomar
     * mit dem Tresorwechsel/Moduswechsel gelten (#924, #942).
     */
    private fun invalidateMerchantLogoLocked(): Int {
        merchantLogoInFlight.clear()
        merchantLogoLoad?.cancel()
        merchantLogoLoad = null
        return ++merchantLogoGen
    }

    /**
     * 4.8b: Lädt das Logo einer Händler-Domain aus `fetch_logo` (Tier 2) oder dem Sitzungs-Cache.
     * Läuft nur im eigenen Tresor und auf [ioDispatcher]; Ergebnis und Fehler werden unter
     * [recipientLock] gegen Handle, Modus und Generation geprüft. `null` vom Kern (Online-Logos
     * aus, kein Favicon, frisches Negativ) ist kein Fehler; nur ein Kernfehler steht sichtbar in
     * [MerchantLogoState.error].
     */
    fun loadMerchantLogo(domain: String) {
        val clean = domain.trim()
        if (clean.isEmpty()) {
            synchronized(recipientLock) {
                invalidateMerchantLogoLocked()
                _state.update { it.copy(merchantLogo = null) }
            }
            return
        }
        var fetchVault: OwnVault? = null
        var gen = 0
        synchronized(recipientLock) {
            // Handle und Modus atomar unter `recipientLock` lesen (#924): sonst kann ein Wechsel
            // zwischen Lesen und Sperre den Abruf am alten/geschlossenen Handle starten und den
            // Ladezustand an der neuen Buchung hängen lassen.
            val current = ownVault
            val own = current != null && _state.value.vaultState == VaultState.Own
            if (!own || current == null) {
                invalidateMerchantLogoLocked()
                _state.update { it.copy(merchantLogo = null) }
                return
            }
            val cached = merchantLogoCache[clean]
            if (cached != null) {
                invalidateMerchantLogoLocked()
                _state.update {
                    it.copy(merchantLogo = MerchantLogoState(domain = clean, bytes = cached))
                }
                return
            }
            // Derselbe Domain-Abruf läuft schon unter der aktuellen Generation: beitreten,
            // statt ein zweites `fetchLogo` zu starten (#942).
            if (merchantLogoInFlight[clean] == merchantLogoGen) {
                _state.update {
                    if (it.merchantLogo?.domain == clean && it.merchantLogo.loading) it
                    else it.copy(merchantLogo = MerchantLogoState(domain = clean, loading = true))
                }
                return
            }
            gen = invalidateMerchantLogoLocked()
            merchantLogoInFlight[clean] = gen
            fetchVault = current
            _state.update {
                it.copy(merchantLogo = MerchantLogoState(domain = clean, loading = true))
            }
        }
        val vault = fetchVault ?: return
        val job = viewModelScope.launch(ioDispatcher) {
            var outcome: Result<ByteArray?>? = null
            try {
                // Zwischen Sperre und Coroutinenstart kann gesperrt oder umgeschaltet worden
                // sein; dann wird der Kern gar nicht erst mit dem alten/geschlossenen Handle
                // gefragt (#924).
                val current = synchronized(recipientLock) {
                    if (
                        cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                        merchantLogoGen != gen
                    ) {
                        null
                    } else {
                        vault
                    }
                }
                if (current != null) {
                    outcome = try {
                        Result.success(current.fetchLogo(clean))
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        Result.failure(e)
                    }
                }
                val result = outcome ?: return@launch
                synchronized(recipientLock) {
                    // In-Flight-Eintrag atomar mit Cache und Zustand entfernen (#1028): sonst
                    // startet ein Aufruf zwischen `finally` und Ergebnispfad einen zweiten
                    // `fetchLogo` und dieses Ergebnis verfällt.
                    if (merchantLogoInFlight[clean] == gen) merchantLogoInFlight.remove(clean)
                    if (
                        cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                        merchantLogoGen != gen
                    ) {
                        return@launch
                    }
                    result.fold(
                        onSuccess = { bytes ->
                            if (bytes != null) merchantLogoCache[clean] = bytes
                            _state.update {
                                it.copy(merchantLogo = MerchantLogoState(domain = clean, bytes = bytes))
                            }
                        },
                        onFailure = { e ->
                            _state.update {
                                it.copy(
                                    merchantLogo = MerchantLogoState(
                                        domain = clean,
                                        error = errorText("Logo laden", e),
                                    ),
                                )
                            }
                        },
                    )
                }
            } finally {
                // Egal ob Erfolg, Fehler oder Abbruch: dieser laufende Auftrag ist beendet (#942).
                // Auf dem Ergebnis-/Fehlerpfad wurde der Eintrag schon oben atomar entfernt (#1028).
                synchronized(recipientLock) {
                    if (merchantLogoInFlight[clean] == gen) merchantLogoInFlight.remove(clean)
                }
            }
        }
        synchronized(recipientLock) {
            // Die Referenz nur halten, solange die Generation noch gilt (#1030): sonst kann
            // eine Invalidierung zwischen Start und Zuweisung den alten Job treffen und diese
            // Zuweisung einen neueren überschreiben.
            if (
                cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                merchantLogoGen != gen
            ) {
                job.cancel()
            } else {
                merchantLogoLoad = job
            }
        }
    }

    /** 4.8b: Leert das Logo der offenen Buchung beim Schließen; späte Antworten verfallen. */
    fun clearMerchantLogo() {
        synchronized(recipientLock) {
            invalidateMerchantLogoLocked()
            _state.update { it.copy(merchantLogo = null) }
        }
    }

    /**
     * 4.8b: Setzt (`domain`) oder entfernt (`null`) die manuelle Logo-Domain eines Händlers über
     * den Kern (`set_merchant_domain`, iOS `storeMerchantDomain`). Der Snapshot wird danach neu
     * gelesen, damit jede Buchung des Händlers die neue Domain zeigt; der Logo-Cache der Sitzung
     * verfällt, und [AppUiState.merchantSettingsRevision] stößt das Neuladen des offenen Details an.
     * Ein Kernfehler erscheint als [AppUiState.error]; im Demo-Modus gibt es keinen Kern und die
     * Änderung bleibt lokal wie bei [writeThrough].
     */
    fun setMerchantDomain(merchantKey: String, domain: String?) {
        val key = merchantKey.trim()
        if (key.isEmpty()) {
            _state.update {
                it.copy(error = "Händler-Domain speichern fehlgeschlagen: Händlerschlüssel fehlt.")
            }
            return
        }
        val clean = domain?.trim()?.takeIf { it.isNotEmpty() }
        // Demo-vs-Kern atomar unter `recipientLock` entscheiden (#1015): sonst kann ein
        // gleichzeitiger Lock/Adopt zwischen Lesen und Zweig den Demo-Pfad für einen zuvor
        // eigenen Tresor wählen oder den Kern-Pfad für ein gerade geschlossenes Handle.
        val vault = synchronized(recipientLock) {
            val current = ownVault
            if (current != null && _state.value.vaultState == VaultState.Own) current else null
        }
        if (vault == null) {
            editData { d ->
                d.copy(
                    bookings = d.bookings.map { b ->
                        if (b.merchantKey == key) {
                            b.copy(
                                merchantDomain = clean ?: "",
                                merchantDomainSource = if (clean != null) "override" else "",
                            )
                        } else {
                            b
                        }
                    },
                )
            }
            synchronized(recipientLock) {
                invalidateMerchantLogoLocked()
                _state.update {
                    it.copy(
                        merchantLogo = null,
                        merchantSettingsRevision = it.merchantSettingsRevision + 1,
                        notice = when {
                            clean == null -> "Domain-Zuordnung entfernt"
                            it.privacyMode -> "Domain gespeichert"
                            else -> "Domain für $key: $clean"
                        },
                        noticeDomain = if (clean == null) null else clean,
                    )
                }
            }
            return
        }
        var stored: String? = null
        queueWriteWithAfter(
            "Händler-Domain speichern",
            reloadOnFailedWrite = true,
            write = { v -> stored = v.setMerchantDomain(key, clean) },
        ) { outcome ->
            // Der Erfolgspfad des Schreibers hat Cache, laufende Abrufe, das Logo und die
            // Revision bereits invalidiert (#1002). Eine zweite Invalidierung hier würde einen
            // schon gestarteten Abruf der neuen Domain abbrechen und die Revision doppelt
            // erhöhen (#1032) — nur wenn der Snapshot nach dem Schreiben nicht gelesen werden
            // konnte, wird die Invalidierung hier nachgeholt.
            val staleSnapshot = outcome == WriteOutcome.WrittenStaleSnapshot
            synchronized(recipientLock) {
                if (staleSnapshot) {
                    merchantLogoCache.clear()
                    invalidateMerchantLogoLocked()
                }
                _state.update {
                    it.copy(
                        merchantLogo = if (staleSnapshot) null else it.merchantLogo,
                        merchantSettingsRevision = if (staleSnapshot) {
                            it.merchantSettingsRevision + 1
                        } else {
                            it.merchantSettingsRevision
                        },
                        notice = when {
                            stored == null -> "Domain-Zuordnung entfernt"
                            it.privacyMode -> "Domain gespeichert"
                            else -> "Domain für $key: $stored – Logo wird geladen"
                        },
                        noticeDomain = stored,
                    )
                }
            }
        }
    }

    /**
     * Kategorie-Vorschläge aus der Buchungshistorie über den Kern (`suggest_categories`, #664).
     * Läuft im Hintergrund auf [ioDispatcher]; späte Antworten werden bei Tresor-, Modus- oder
     * Generationswechsel verworfen. In der Demo gibt es keinen nativen Tresor — dort läuft der
     * einfache Demo-Fallback.
     */
    fun reloadCategorySuggestions() {
        val vault = ownVault
        val state = _state.value
        val gen = synchronized(recipientLock) {
            ++categorySuggestionsGen
            categorySuggestionsGen
        }
        if (vault == null || state.vaultState != VaultState.Own) {
            if (state.vaultState == VaultState.Demo) {
                val fallback = computeDemoCategorySuggestions(state.data.bookings)
                synchronized(recipientLock) {
                    if (gen == categorySuggestionsGen && _state.value.vaultState == VaultState.Demo) {
                        _state.update { it.copy(categorySuggestions = fallback) }
                    }
                }
            }
            return
        }
        val ids = state.data.bookings
            .filter { it.categoryId == null && it.splits.isEmpty() }
            .mapNotNull { it.id.toLongOrNull() }
        if (ids.isEmpty()) {
            synchronized(recipientLock) {
                val current = gen == categorySuggestionsGen &&
                    _state.value.vaultState == VaultState.Own && ownVault === vault
                if (current) _state.update { it.copy(categorySuggestions = emptyMap()) }
            }
            return
        }
        categorySuggestionsLoad = viewModelScope.launch(ioDispatcher) {
            val found = try {
                vault.suggestCategories(ids).associateBy { it.bookingId }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (_: Exception) {
                emptyMap()
            }
            synchronized(recipientLock) {
                val current = gen == categorySuggestionsGen &&
                    _state.value.vaultState == VaultState.Own && ownVault === vault
                if (current) _state.update { it.copy(categorySuggestions = found) }
            }
        }
    }

    /**
     * KPI-Anteile einer ausdrücklich genannten Buchungsauswahl über den Kern (`booking_kpi_shares`),
     * getrennt je Währung und nach Kategorierolle klassifiziert. Eine leere Auswahl leerte den
     * Zustand, ohne den Kern zu fragen; eine späte Antwort wird verworfen, wenn Tresor, Modus oder
     * Generation gewechselt haben. Die Kontextwechsel leeren die Auswahl und rufen das neu auf.
     */
    fun loadSelectionKpi(ids: List<Long>) {
        val vault = ownVault
        val own = vault != null && _state.value.vaultState == VaultState.Own
        val gen = synchronized(recipientLock) {
            ++selectionKpiGen
            _state.update { it.copy(selectionKpi = null) }
            selectionKpiGen
        }
        val wanted = ids.distinct()
        if (wanted.isEmpty() || !own || vault == null) return
        selectionKpiLoad = viewModelScope.launch(ioDispatcher) {
            val outcome = try {
                Result.success(vault.bookingKpiShares(wanted))
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(e)
            }
            synchronized(recipientLock) {
                if (
                    cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                    selectionKpiGen != gen
                ) {
                    return@launch
                }
                outcome.fold(
                    onSuccess = { rows ->
                        // Der Kern liefert nur die angefragten Ids; eine zu weite Antwort
                        // (alte shares nach dem Prunen) darf keine gelöschte Auswahl wieder
                        // in die Summenleiste bringen.
                        val shares = rows.filter { it.bookingId in wanted }.associateBy { it.bookingId }
                        _state.update {
                            it.copy(
                                selectionKpi = SelectionKpi(
                                    shares = shares,
                                    complete = wanted.all { id -> shares.containsKey(id) },
                                ),
                            )
                        }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(selectionKpi = null, error = errorText("KPI", e))
                        }
                    },
                )
            }
        }
    }

    // ---- Editing (categories, tags, notes, rules) ----

    private fun reconcileSearchCategory(s: AppUiState): AppUiState {
        val applied = s.searchAppliedCategoryId ?: return s
        if (s.data.categories.any { it.id == applied }) return s
        return s.copy(
            filter = if (s.filter.categoryId == applied) s.filter.copy(categoryId = null) else s.filter,
            searchAppliedCategoryId = null,
        )
    }

    private fun editData(f: (VaultSnapshot) -> VaultSnapshot) {
        _state.update { s ->
            val next = f(s.data)
            if (s.vaultState == VaultState.Own) ownSnapshot = next
            reconcileSearchCategory(s.copy(data = next))
        }
        pruneSelection()
    }

    private fun editBooking(id: String, f: (Booking) -> Booking) =
        editData { d -> d.copy(bookings = d.bookings.map { if (it.id == id) f(it) else it }) }

    /**
     * Writes through the core and reloads the snapshot afterwards: the core is the truth, and the
     * reload is what the reference client does after every edit (`AppModel+Editing.swift`,
     * `reloadAll`). Nothing is applied optimistically — a failed write leaves the visible data
     * exactly as the vault stores it and reports the message, so the UI never shows a value the
     * vault does not have (#1430).
     *
     * A demo snapshot has no handle; [local] then stays the only truth, as before.
     */
    private fun writeThrough(
        what: String,
        local: (VaultSnapshot) -> VaultSnapshot,
        reloadOnFailedWrite: Boolean = false,
        onResult: ((Boolean) -> Unit)? = null,
        write: (OwnVault) -> Unit,
    ) {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            editData(local)
            onResult?.invoke(false)
            return
        }
        queueWrite(what, reloadOnFailedWrite = reloadOnFailedWrite, onResult = onResult, write = write)
    }

    /** Queues one core write plus its reload; the next one waits for it. */
    private fun queueWrite(
        what: String,
        reloadOnFailedWrite: Boolean = false,
        onResult: ((Boolean) -> Unit)? = null,
        write: (OwnVault) -> Unit,
    ) {
        val vault = ownVault
        if (vault == null) {
            onResult?.invoke(false)
            return
        }
        lastWrite = viewModelScope.launch {
            val outcome = runWrite(what, vault, reloadOnFailedWrite = reloadOnFailedWrite, write = write)
            val success = outcome == WriteOutcome.Written || outcome == WriteOutcome.WrittenStaleSnapshot
            onResult?.invoke(success && isCurrent(vault))
        }
    }

    /** Wie [queueWrite], aber mit einem gezielten Reload nach einem erfolgreichen Schreibzugriff. */
    private fun queueWriteWithAfter(
        what: String,
        write: (OwnVault) -> Unit,
        reloadOnFailedWrite: Boolean = false,
        after: (WriteOutcome) -> Unit,
    ) {
        val vault = ownVault ?: return
        lastWrite = viewModelScope.launch {
            val outcome = runWrite(
                what,
                vault,
                reloadOnFailedWrite = reloadOnFailedWrite,
                write = write,
            )
            // Der Kern kann geschrieben haben, während das Snapshot-Lesen scheitert: die
            // Serienliste hat ihren eigenen Lesepfad und darf dann trotzdem neu geladen werden.
            if (outcome == WriteOutcome.Written || outcome == WriteOutcome.WrittenStaleSnapshot) after(outcome)
        }
    }

    /**
     * Runs [write] on the IO thread and replaces the snapshot with what the core reports
     * afterwards. The handle is pinned for the duration: if another vault was adopted meanwhile
     * (import after an unlock) or the app locked, the result belongs to nobody and is dropped —
     * the same `pinVault`/`isCurrent` shape the Apple client uses.
     */
    private suspend fun runWrite(
        what: String,
        vault: OwnVault,
        reloadOnFailedWrite: Boolean = false,
        blockInPrivacy: Boolean = false,
        write: (OwnVault) -> Unit,
    ): WriteOutcome =
        writeLock.withLock {
            if (blockInPrivacy && _state.value.privacyMode) {
                _state.update { it.copy(error = "Im Datenschutzmodus lassen sich keine Zahlungen ändern.") }
                return@withLock WriteOutcome.Failed
            }
            // Same rule as runBankWrite: the reload behind a write keeps an undismissed error
            // (#2862 review) — only a newer error or the close button removes it.
            _state.update { it.copy(saving = true) }
            try {
                // The write and the reload are separate steps (#2311 review): the core can commit and
                // the snapshot still fail, and telling the user "failed" then invites a second write.
                var committed = false
                val outcome: Result<VaultSnapshot> = withContext(Dispatchers.IO) {
                    try {
                        write(vault)
                        committed = true
                        Result.success(vault.snapshot())
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        Result.failure(e)
                    }
                }
                // A lock or a second adoption happened meanwhile: this snapshot belongs to nobody.
                if (cleared || ownVault !== vault) return@withLock WriteOutcome.Dropped
                outcome.fold(
                    onSuccess = { snapshot ->
                        ownSnapshot = snapshot
                        // Ein voller Snapshot-Reload kann Einstellungen wie die Online-Logos
                        // mitgebracht haben; die Sitzungs-Abkürzung darf sie nicht umgehen (#940).
                        // Deshalb volle Invalidierung: laufenden Abruf abbrechen, Cache leeren,
                        // gezeigtes Logo leeren und die Revision erhöhen, damit ein spätes Ergebnis
                        // die Generation nicht mehr besteht und ein offenes Detail neu fragt (#1002).
                        synchronized(recipientLock) {
                            merchantLogoCache.clear()
                            invalidateMerchantLogoLocked()
                            // The demo may have replaced the screen while the write ran (`showDemo`):
                            // own data must not land under the demo banner.
                            _state.update {
                                if (it.vaultState == VaultState.Own) {
                                    reconcileSearchCategory(
                                        it.copy(
                                            data = snapshot,
                                            merchantLogo = null,
                                            merchantSettingsRevision = it.merchantSettingsRevision + 1,
                                        ),
                                    )
                                } else it
                            }
                        }
                        pruneSelection()
                        // Die Auswertung liest aus dem Kern (3.4): nach einem Write ist sie alt und
                        // muss neu geladen werden (# CodeRabbit #3189 review).
                        if (_state.value.analyticsCashflow.isNotEmpty() && _state.value.vaultState == VaultState.Own) {
                            reloadAnalytics(_state.value.analyticsMonths)
                        }
                        reloadFlowTotals()
                        reloadSplitShownCents()
                        reloadCategorySuggestions()
                        loadDepotHistory(); loadWealthHistory()
                        WriteOutcome.Written
                    },
                    onFailure = { e ->
                        if (committed) {
                            // The vault may know of a collection that these mandates do not show.
                            ++mandatesOutdated
                            _state.update { it.copy(error = staleText(what, e), collectionLocksLoaded = false) }
                            WriteOutcome.WrittenStaleSnapshot
                        } else {
                            // Ein späterer Setter kann scheitern, nachdem ein früherer schon
                            // geschrieben hat (#3584 review): beim Konto-Speichern den Kern
                            // trotzdem neu lesen, aber die ursprüngliche Fehlermeldung behalten.
                            // Für alle anderen Writes bleibt ein fehlgeschlagener Write ohne
                            // Reload — sonst verschwindet der lokale Stand entgegen #1430.
                            if (reloadOnFailedWrite) {
                                val refreshed = withContext(Dispatchers.IO) {
                                    runCatching { vault.snapshot() }.getOrNull()
                                }
                                if (refreshed != null && !cleared && ownVault === vault) {
                                    ownSnapshot = refreshed
                                    // Auch der Reload nach einem fehlgeschlagenen Write ersetzt den
                                    // ganzen Snapshot: volle Logo-Invalidierung wie auf dem
                                    // Erfolgspfad, sonst überlebt ein altes Logo bzw. ein laufender
                                    // Abruf die neue Einstellung (#1002).
                                    synchronized(recipientLock) {
                                        merchantLogoCache.clear()
                                        invalidateMerchantLogoLocked()
                                        _state.update { st ->
                                            if (st.vaultState == VaultState.Own) {
                                                st.copy(
                                                    data = refreshed,
                                                    error = errorText(what, e),
                                                    merchantLogo = null,
                                                    merchantSettingsRevision =
                                                        st.merchantSettingsRevision + 1,
                                                )
                                            } else st.copy(error = errorText(what, e))
                                        }
                                    }
                                    // Ein teilweise erfolgreicher Batch hat den Kern bereits
                                    // geändert: die Monatskopf-/Top-Kategorien-Summen müssen
                                    // mit dem neuen Snapshot nachziehen, ohne den ursprünglichen
                                    // Schreibfehler zu überschreiben (#4102 review).
                                    reloadStreamTotals()
                                    loadDepotHistory(); loadWealthHistory()
                                } else {
                                    _state.update { it.copy(error = errorText(what, e)) }
                                }
                            } else {
                                _state.update { it.copy(error = errorText(what, e)) }
                            }
                            WriteOutcome.Failed
                        }
                    },
                )
            } finally {
                // The flag is cleared while the lock is still held, so the next write's `true` cannot
                // be overwritten by this one — and a cancelled write does not leave it stuck on.
                if (!cleared) _state.update { it.copy(saving = false) }
            }
        }

    /** What became of one core write, so a caller can tell "saved, list stale" from "not saved". */
    private enum class WriteOutcome {
        /** Written and reloaded: `data` is the core's current state. */
        Written,

        /** The core committed, only the reload failed: the visible list is stale. */
        WrittenStaleSnapshot,

        /** Written, but the vault was locked or replaced meanwhile — dropped on purpose. */
        Dropped,

        /** The write itself failed; the reason is in `state.error`. */
        Failed,
    }

    /** Core ids are numeric; a demo id here would write to the wrong row, so it fails loudly. */
    private fun coreId(id: String): Long =
        id.toLongOrNull() ?: throw IllegalStateException("„$id“ ist keine Kern-Id")

    private fun errorText(what: String, e: Throwable): String =
        "$what fehlgeschlagen: " + (e.message?.takeIf { it.isNotBlank() } ?: e.javaClass.simpleName)

    /** The write landed, only the reload did not — a retry would write a second time. */
    private fun staleText(what: String, e: Throwable): String =
        "$what: gespeichert, aber die Liste ist veraltet — " +
            (e.message?.takeIf { it.isNotBlank() } ?: e.javaClass.simpleName)

    fun setCategory(bookingId: String, categoryId: String?) {
        // Eine Splitbuchung hat keine eigene Kategorie: der Kern entfernt die Teile und setzt
        // die Kategorie atomar (#3148). Die UI fragt vorher nach, hier wird nur der richtige
        // Kernpfad gewählt — niemals `setTransactionCategory` auf eine Splitbuchung.
        // Die Entscheidung fällt im queued Write unter writeLock: eine noch laufende
        // Split-Speicherung kann sonst nach diesem Aufruf im Kern ankommen (#3471 review).
        writeThrough(
            "Kategorie speichern",
            local = { d ->
                d.copy(
                    bookings = d.bookings.map {
                        if (it.id == bookingId) {
                            it.copy(
                                categoryId = categoryId, categoryByRule = false,
                                splits = emptyList(),
                            )
                        } else it
                    },
                )
            },
        ) { v ->
            val coreCategoryId = categoryId?.let(::coreId)
            val splitNow = v.listTransactionSplits(coreId(bookingId)).isNotEmpty()
            if (splitNow) v.replaceSplitWithCategory(coreId(bookingId), coreCategoryId)
            else v.setTransactionCategory(coreId(bookingId), coreCategoryId)
        }
        if (categoryId != null) {
            _state.update { it.copy(categorySuggestions = it.categorySuggestions - bookingId) }
        } else if (_state.value.vaultState == VaultState.Demo) {
            reloadCategorySuggestions()
        }
    }

    /**
     * Batch-Kategorisierung in einem `writeLock`-Durchlauf und genau einem Reload (wie iOS
     * `AppModel+Editing.swift`). Splitbuchungen werden dabei nie still überschrieben; die Auswahl
     * wird erst nach Abschluss des Schreibvorgangs um die tatsächlich geschriebenen IDs bereinigt,
     * sodass fehlgeschlagene oder übersprungene Splitbuchungen für einen erneuten Versuch markiert
     * bleiben.
     */
    fun setCategoryForBookings(bookingIds: List<String>, categoryId: String?) {
        val uniqueIds = bookingIds.distinct()
        if (uniqueIds.isEmpty()) return
        val idSet = uniqueIds.toSet()
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            var writtenIds: Set<String> = emptySet()
            editData { d ->
                val (updated, written) = applyBatchCategoryToSnapshot(d, idSet, categoryId)
                writtenIds = written
                updated
            }
            if (writtenIds.isNotEmpty()) {
                _state.update { s ->
                    val (remainingSelected, updatedSuggestions) = applyBatchCategoryOutcome(
                        s.selectedBookingIds,
                        s.categorySuggestions,
                        writtenIds,
                        categoryId,
                    )
                    s.copy(
                        selectedBookingIds = remainingSelected,
                        categorySuggestions = updatedSuggestions,
                    )
                }
                refreshSelectionKpi()
            }
            if (categoryId == null && _state.value.vaultState == VaultState.Demo) {
                reloadCategorySuggestions()
            }
            return
        }
        lastWrite = viewModelScope.launch {
            val writtenIds = LinkedHashSet<String>()
            val outcome = runWrite("Kategorie speichern", vault, reloadOnFailedWrite = true) { v ->
                val coreCategoryId = categoryId?.let(::coreId)
                writeBatchCategoriesCollecting(
                    uniqueIds = uniqueIds,
                    writtenIds = writtenIds,
                    isSplit = { id -> v.listTransactionSplits(coreId(id)).isNotEmpty() },
                    writeOne = { id -> v.setTransactionCategory(coreId(id), coreCategoryId) },
                )
            }
            // Ein teilweise fehlgeschlagener Batch hat den Kern bereits für die erfolgreichen Ids
            // geändert; der Failure-Zweig von runWrite lädt den Snapshot, aber nicht die
            // Kategorieauswertung neu (# CodeRabbit #3680 review). Der Fehlertext bleibt erhalten.
            if (outcome == WriteOutcome.Failed) {
                reloadAnalytics(_state.value.analyticsMonths)
            }
            if (outcome != WriteOutcome.Dropped && writtenIds.isNotEmpty()) {
                _state.update { s ->
                    val (remainingSelected, updatedSuggestions) = applyBatchCategoryOutcome(
                        s.selectedBookingIds,
                        s.categorySuggestions,
                        writtenIds,
                        categoryId,
                    )
                    s.copy(
                        selectedBookingIds = remainingSelected,
                        categorySuggestions = updatedSuggestions,
                    )
                }
                refreshSelectionKpi()
            }
            // Beim Entfernen einer Kategorie: `Written` lädt die Vorschläge bereits in runWrite,
            // aber Failed/WrittenStaleSnapshot lassen den Kernbestand ungeladen (wie der
            // Demo-Zweig ihn nach dem Entfernen neu berechnet).
            if (categoryId == null && outcome != WriteOutcome.Written) {
                reloadCategorySuggestions()
            }
        }
    }

    fun setCategoryBudget(categoryId: String, budgetCents: Long?) {
        writeThrough(
            "Monatsbudget speichern",
            local = { d ->
                d.copy(
                    categories = d.categories.map {
                        if (it.id == categoryId) it.copy(monthlyBudgetCents = budgetCents) else it
                    },
                )
            },
        ) { v -> v.setCategoryBudget(coreId(categoryId), budgetCents) }
        // Erst nach dem Commit neu lesen, sonst publiziert der Read den alten Budgetstand
        // (# CodeRabbit #3189 review).
        lastWrite?.let { w ->
            viewModelScope.launch { w.join(); reloadAnalytics(_state.value.analyticsMonths) }
        }
    }

    /** 4.2 Konten pflegen: nur geänderte Stammdaten zum Kern schreiben, danach Snapshot neu lesen. */
    fun saveAccountDetails(
        account: Account,
        name: String,
        owner: String,
        iban: String,
        includeInTotal: Boolean,
    ) {
        val changes = accountDetailChanges(account, name, owner, iban, includeInTotal)
        val ibanChange = changes.iban
        // Vor allen Settern prüfen: ein ungültiger IBAN darf kein teilweise geschriebenes Konto
        // hinterlassen (#3584 review). Der Kern bleibt die Instanz, die ablehnt.
        if (ibanChange != null && ibanChange.isNotBlank() && !isValidIban(ibanChange)) {
            _state.update { it.copy(error = "Die IBAN ist ungültig.") }
            return
        }
        writeThrough(
            "Kontodaten speichern",
            local = { d ->
                d.copy(
                    accounts = d.accounts.map { a ->
                        if (a.id != account.id) a else a.copy(
                            name = changes.name ?: a.name,
                            holder = changes.owner ?: a.holder,
                            iban = (changes.iban ?: (a.iban ?: "")).ifBlank { null },
                            includeInTotal = changes.includeInTotal ?: a.includeInTotal,
                            effectiveInTotal = changes.includeInTotal ?: a.includeInTotal,
                        )
                    },
                )
            },
            reloadOnFailedWrite = true,
        ) { v ->
            val id = coreId(account.id)
            changes.name?.let { v.renameAccount(id, it) }
            changes.owner?.let { v.setAccountOwner(id, it) }
            changes.iban?.let { v.setAccountIban(id, it) }
            changes.includeInTotal?.let { v.setAccountIncludeInTotal(id, it) }
        }
    }

    /** 4.2, zweite Hälfte: Notiz, Farbe, Kontoart und Archiv — Archiv zuletzt wie in iOS. */
    fun saveAccountMoreDetails(
        account: Account,
        note: String,
        colorHex: Long?,
        archived: Boolean,
        kind: AccountKind,
    ) {
        val changes = accountMoreChanges(account, note, colorHex, archived, kind)
        writeThrough(
            "Kontodaten speichern",
            local = { d ->
                d.copy(
                    accounts = d.accounts.map { a ->
                        if (a.id != account.id) a else a.copy(
                            note = changes.note ?: a.note,
                            colorHex = changes.colorHex?.removePrefix("#")?.toLongOrNull(16)
                                ?.let { 0xFF000000L or it }
                                ?: if (changes.resetColor) 0xFF607D8B else a.colorHex,
                            archived = changes.archived ?: a.archived,
                            effectiveInTotal = !(changes.archived ?: a.archived) && a.includeInTotal,
                            kind = changes.kind ?: a.kind,
                        )
                    },
                )
            },
        ) { v ->
            val id = coreId(account.id)
            changes.note?.let { v.setAccountNote(id, it) }
            changes.colorHex?.let { v.setAccountColor(id, it) }
            if (changes.resetColor) v.setAccountColor(id, null)
            changes.kind?.let { v.setAccountKind(id, VaultSnapshotMapper.coreAccountKind(it)) }
            changes.archived?.let { v.setAccountArchived(id, it) }
        }
    }

    /** Ein Sheet, ein Schreibvorgang: alle geänderten Felder in einem queued Write. */
    fun saveAccountAll(account: Account, draft: AccountEditDraft) {
        // Vergleichsbasis ist der aktuelle Kernstand, nicht das beim Öffnen des Sheets
        // eingefrorene Konto: nach einem teilweise gelungenen Write hat `reloadOnFailedWrite`
        // einzelne Felder bereits übernommen, während der Entwurf im Sheet erhalten bleibt.
        // Sonst ließe ein erneuter Save den geänderten Setter aus und schlösse das Sheet mit
        // veraltetem Kernstand (#3670 review).
        val current = _state.value.data.accounts.firstOrNull { it.id == account.id } ?: account
        // Nur Felder schreiben, die der Nutzer im Sheet tatsächlich bearbeitet hat: ein während
        // des offenen Sheets nachgeladener Inhaber (Bank-Sync) darf durch einen unveränderten
        // Entwurf nicht gelöscht werden. Unberührte Felder vergleichen gegen `current`, damit ein
        // erneuter Save nach einem teilweise gelungenen Write die offenen Felder erkennt
        // (#3670 review).
        val (basic, more, openingChanged) = accountSavePlan(current, draft)
        val ibanChange = basic.iban
        if (ibanChange != null && ibanChange.isNotBlank() && !isValidIban(ibanChange)) {
            _state.update { it.copy(error = "Die IBAN ist ungültig.") }
            return
        }
        writeThrough(
            "Kontodaten speichern",
            local = { d ->
                d.copy(
                    accounts = d.accounts.map { a ->
                        if (a.id != account.id) a else a.copy(
                            name = basic.name ?: a.name,
                            holder = basic.owner ?: a.holder,
                            iban = (basic.iban ?: (a.iban ?: "")).ifBlank { null },
                            includeInTotal = basic.includeInTotal ?: a.includeInTotal,
                            effectiveInTotal = !(more.archived ?: a.archived) &&
                                (basic.includeInTotal ?: a.includeInTotal),
                            note = more.note ?: a.note,
                            colorHex = more.colorHex?.removePrefix("#")?.toLongOrNull(16)
                                ?.let { 0xFF000000L or it }
                                ?: if (more.resetColor) 0xFF607D8B else a.colorHex,
                            archived = more.archived ?: a.archived,
                            kind = more.kind ?: a.kind,
                            openingBalanceCents = if (openingChanged) draft.openingCents else a.openingBalanceCents,
                        )
                    },
                )
            },
            // Ein späterer Setter kann scheitern, nachdem ein früherer schon geschrieben hat;
            // dann muss der neu gelesene Kernstand den alten Snapshot ersetzen (wie bei
            // saveAccountDetails).
            reloadOnFailedWrite = true,
        ) { v ->
            val id = coreId(account.id)
            basic.name?.let { v.renameAccount(id, it) }
            basic.owner?.let { v.setAccountOwner(id, it) }
            basic.iban?.let { v.setAccountIban(id, it) }
            basic.includeInTotal?.let { v.setAccountIncludeInTotal(id, it) }
            more.note?.let { v.setAccountNote(id, it) }
            more.colorHex?.let { v.setAccountColor(id, it) }
            if (more.resetColor) v.setAccountColor(id, null)
            more.kind?.let { v.setAccountKind(id, VaultSnapshotMapper.coreAccountKind(it)) }
            if (openingChanged) {
                v.setAccountOpeningBalance(
                    id,
                    draft.openingCents,
                    if (draft.openingCents == null) "" else current.openingBalanceDate,
                )
            }
            // Archivieren fällt in iOS zuletzt: es lädt danach alles neu.
            more.archived?.let { v.setAccountArchived(id, it) }
        }
    }

    /** 4.2: Saldokorrektur ist eine echte Buchung — nur für Offline-Konten, mit sichtbarem Ergebnis. */
    fun correctOfflineBalance(account: Account, targetCents: Long) {
        writeThrough(
            "Saldo korrigieren",
            local = { d -> d.also { setNotice("Im Demo-Modus gibt es keine Korrekturbuchung.") } },
        ) { v ->
            val id = coreId(account.id)
            val bookingId = v.correctOfflineBalance(id, targetCents)
            setNotice(
                if (bookingId == null) "Der Saldo stimmt bereits." else "Korrekturbuchung angelegt.",
            )
        }
    }

    /**
     * 4.5b: Konten, die manuelle Buchungen annehmen (iOS `offlineAccounts`): Offline laut Kern und
     * nicht archiviert. Ohne diese Liste blendet die Oberfläche „Neue Buchung“ und den Editor aus.
     */
    fun manualBookingAccounts(): List<Account> =
        manualBookingAccounts(_state.value.data, _state.value.offlineAccountIds)

    /** 4.5b: Gibt es ein Offline-Konto, das eine neue Buchung annehmen kann (iOS `canAddManualBooking`)? */
    fun canAddManualBooking(): Boolean =
        _state.value.vaultState == VaultState.Own && manualBookingAccounts().isNotEmpty()

    /** 4.5b: Ob [booking] bearbeitet oder gelöscht werden darf (iOS `isManuallyEditable`). */
    fun isManuallyEditable(booking: Booking): Boolean =
        _state.value.vaultState == VaultState.Own &&
            canEditManualBooking(booking, _state.value.data, _state.value.offlineAccountIds)

    /**
     * 4.5b: Legt eine manuelle Buchung an (`bookingId == null`) oder ändert sie. Der Kern schreibt
     * und liefert den neuen Snapshot; nichts wird optimistisch angezeigt. [amountCents] ist bereits
     * mit Vorzeichen in Cent (negativ = Ausgabe).
     */
    fun saveManualBooking(
        accountId: String,
        bookingId: String?,
        bookingDate: String,
        amountCents: Long,
        counterparty: String,
        purpose: String,
        categoryId: String?,
        note: String,
    ) {
        writeThrough(
            "Buchung speichern",
            local = { d -> d },
        ) { v ->
            val setup = CoreManualBookingSetup(
                bookingDate = bookingDate.trim(),
                amountCents = amountCents,
                counterparty = counterparty,
                purpose = purpose,
                categoryId = categoryId?.let(::coreId),
                note = note,
            )
            v.saveManualBooking(coreId(accountId), bookingId?.let(::coreId), setup)
        }
    }

    /**
     * Begins one offline account creation attempt. The token invalidates callbacks of earlier
     * submissions and lets the current composition observe the completion in [offlineAccountCreation].
     */
    @MainThread
    fun beginOfflineAccountCreation(): Int? {
        if (_offlineAccountSubmitting.value) return null
        _offlineAccountCreation.value = null
        _offlineAccountSubmitting.value = true
        return ++offlineAccountSubmitToken
    }

    /** Publishes the result only for the still-current submission; failures stay in [AppUiState.error]. */
    @MainThread
    fun finishOfflineAccountCreation(token: Int, success: Boolean) {
        if (token == offlineAccountSubmitToken) {
            _offlineAccountCreation.value = OfflineAccountCreation(token, success)
        }
    }

    /** Invalidates a pending submission when the sheet is dismissed, locked or the vault changes. */
    @MainThread
    fun cancelOfflineAccountCreation() {
        ++offlineAccountSubmitToken
        _offlineAccountCreation.value = null
        _offlineAccountSubmitting.value = false
    }

    /** Marks a delivered completion as consumed so it cannot re-trigger in the same composition. */
    @MainThread
    fun consumeOfflineAccountCreation(token: Int) {
        if (_offlineAccountCreation.value?.token == token) {
            _offlineAccountCreation.value = null
            _offlineAccountSubmitting.value = false
        }
    }

    /**
     * Legt ein neues Offline-Konto im eigenen Tresor an (`create_offline_account` bzw.
     * `create_offline_loan` für Darlehen, optional `set_account_note`; gespiegelt an iOS
     * `OfflineAccountsUI.swift`: nur im eigenen Tresor, nicht in der Demo).
     */
    fun createOfflineAccount(
        name: String,
        coreKind: String,
        currency: String,
        openingCents: Long,
        note: String = "",
        loanOriginalCents: Long? = null,
        onResult: (Boolean) -> Unit = {},
    ) {
        if (_state.value.vaultState != VaultState.Own) {
            onResult(false)
            return
        }
        val cleanName = name.trim()
        if (cleanName.isEmpty()) {
            onResult(false)
            return
        }
        val cleanCurrency = currency.trim().uppercase(java.util.Locale.ROOT).ifEmpty { "EUR" }
        val cleanNote = note.trim()
        writeThrough(
            "Offline-Konto anlegen",
            local = { it },
            reloadOnFailedWrite = true,
            onResult = onResult,
        ) { v ->
            val id = if (coreKind == "LOAN") {
                val original = loanOriginalCents
                    ?: throw IllegalArgumentException("Ursprünglicher Kreditbetrag fehlt")
                v.createOfflineLoan(cleanName, cleanCurrency, original, openingCents)
            } else {
                v.createOfflineAccount(cleanName, coreKind, cleanCurrency, openingCents)
            }
            try {
                if (cleanNote.isNotEmpty()) {
                    runCatching { v.setAccountNote(id, cleanNote) }
                        .onFailure { e ->
                            _state.update { it.copy(error = errorText("Notiz speichern", e)) }
                        }
                }
            } finally {
                reloadOfflineAccountIds(v)
            }
        }
    }

    /** 4.5b: Löscht eine Buchung eines Offline-Kontos (`delete_manual_booking`); der Kern rechnet neu. */
    fun deleteManualBooking(bookingId: String) {
        writeThrough(
            "Buchung löschen",
            local = { d -> d },
        ) { v -> v.deleteManualBooking(coreId(bookingId)) }
    }

    /**
     * The tag set is replaced as a whole in the core, so it is computed inside the write — under
     * the lock, after the previous write's reload. Two quick taps therefore both count; reading the
     * still-displayed state would let the second write drop the first tag.
     */
    fun toggleTag(bookingId: String, tagId: String) = writeThrough(
        "Tag speichern",
        local = { d ->
            d.copy(bookings = d.bookings.map { if (it.id == bookingId) it.copy(tagIds = flipped(it.tagIds, tagId)) else it })
        },
    ) { v -> v.setBookingTags(coreId(bookingId), flipped(storedTags(bookingId), tagId).map(::coreId)) }

    /** Same reason as [toggleTag]: the flip has to see what the vault holds, not what is drawn. */
    fun toggleBookingChecked(id: String) = writeThrough(
        "Häkchen speichern",
        local = { d -> d.copy(bookings = d.bookings.map { if (it.id == id) it.copy(checked = !it.checked) else it }) },
    ) { v -> v.setTransactionChecked(coreId(id), !storedChecked(id)) }

    private fun flipped(tags: Set<String>, tagId: String): Set<String> =
        if (tagId in tags) tags - tagId else tags + tagId

    private fun storedTags(bookingId: String): Set<String> =
        _state.value.data.bookings.firstOrNull { it.id == bookingId }?.tagIds ?: emptySet()

    private fun storedChecked(id: String): Boolean =
        _state.value.data.bookings.firstOrNull { it.id == id }?.checked ?: true

    /**
     * 4.5a, iOS `markAllChecked` (AppModel+Editing.swift): markiert die sichtbaren ungeprüften
     * Buchungen als gelesen. Der Kern schreibt genau die übergebenen Ids (`set_checked_for_ids`) und
     * liest danach den Snapshot neu — kein optimistischer Wert. Die Rücknahme merkt sich dieselben
     * Ids in [AppUiState.undoCheckedIds].
     */
    fun markAllChecked(ids: List<String>) {
        if (ids.isEmpty()) return
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            // Demo: kein Kern-Handle, derselbe lokale Fallback wie bei [writeThrough].
            editData { d ->
                d.copy(bookings = d.bookings.map { if (it.id in ids) it.copy(checked = true) else it })
            }
            _state.update { it.copy(undoCheckedIds = ids) }
            return
        }
        val coreIds = ids.mapNotNull { it.toLongOrNull() }
        if (coreIds.isEmpty()) return
        queueWriteWithAfter(
            "Alle als gelesen",
            write = { v -> v.setCheckedForIds(coreIds, true) },
            after = { _ -> _state.update { it.copy(undoCheckedIds = ids) } },
        )
    }

    /** 4.5a, Rücknahme von [markAllChecked]: genau die damals geänderten Ids wieder ungeprüft. */
    fun undoMarkAllChecked() {
        val ids = _state.value.undoCheckedIds
        if (ids.isEmpty()) return
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            editData { d ->
                d.copy(bookings = d.bookings.map { if (it.id in ids) it.copy(checked = false) else it })
            }
            _state.update { it.copy(undoCheckedIds = emptyList()) }
            return
        }
        val coreIds = ids.mapNotNull { it.toLongOrNull() }
        if (coreIds.isEmpty()) return
        queueWriteWithAfter(
            "Alle als gelesen zurücknehmen",
            write = { v -> v.setCheckedForIds(coreIds, false) },
            after = { _ -> _state.update { it.copy(undoCheckedIds = emptyList()) } },
        )
    }

    /** Die Undo-Snackbar wurde weggewischt oder ersetzt — nichts mehr zurückzunehmen. */
    fun clearUndoChecked() = _state.update { it.copy(undoCheckedIds = emptyList()) }

    /**
     * Books a SEPA transfer as an outgoing booking and reduces the account balance (Demo/Own).
     *
     * Demo and Own have no bank to answer, so the app names the cause itself: a recipient IBAN that
     * belongs to one of the loaded accounts is an own-account transfer, every other recipient stays
     * a plain transfer without a banner (#2211).
     */
    fun submitTransfer(draft: SepaTransferDraft) {
        val date = draft.executionDate ?: java.time.LocalDate.now()
        val amount = -kotlin.math.abs(draft.amountCents)
        editData { d ->
            val ownAccount = ownAccountFor(draft.iban, d.accounts, excludeAccountId = draft.accountId)
            val booking = Booking(
                id = "b_tr_${System.nanoTime()}", accountId = draft.accountId, bookingDate = date,
                amountCents = amount, counterparty = draft.recipient, merchantName = draft.recipient, purpose = draft.purpose,
                isTransfer = true,
                transferCause = if (ownAccount != null) TransferCause.OwnAccount else null,
                transferReason = draft.purpose, counterpartyIban = draft.iban,
            )
            d.copy(
                bookings = (d.bookings + booking).sortedByDescending { it.bookingDate },
                accounts = d.accounts.map { if (it.id == draft.accountId) it.copy(balanceCents = it.balanceCents + amount) else it },
            )
        }
    }

    // ---------------------------------------------------------------------------------------
    // SEPA-Überweisung über den Kern (#1430). Der Kern führt die Zustandsmaschine
    // (`begin_transfer` → `start` → `submit_code`/`poll`/`confirm_payee`), prüft die Eingaben
    // selbst und bucht am Ende; die App zeigt nur die Schritte und lädt neu.
    // ---------------------------------------------------------------------------------------

    private var activeTransfer: TransferRun? = null

    /** True while the open run belongs to `beginStandingOrder` (same TAN rail, other wording). */
    private var activeTransferIsStanding = false
    /** Which payment flow owns [activeTransfer]; decides the ending text and the reload. */
    private enum class ActiveTransferKind { Single, Batch, Debit }

    private var activeTransferKind = ActiveTransferKind.Single

    /** One collection run: remaining files, the items they were built from and the PIN in memory only. */
    private class PendingDebitRun(
        val accountId: Long,
        val items: List<CollectionItem>,
        val due: String,
        var remaining: List<DebitFile>,
        val total: Int,
        val batchBooking: Boolean,
        val b2bConfirmed: Boolean,
        val pin: String,
        var saveFailed: Boolean = false,
    )

    private var debitRun: PendingDebitRun? = null

    /** Invalidates collection reads/builds when the sheet closes, the account or the vault changes. */
    private var collectionGen = 0

    /** Der letzte Datei-Build; die Tests warten darauf wie auf [lastTransfer]. */
    var lastCollectionBuild: Job? = null

    /** The items the current files were built from (what `submitCollection` sends). */
    private var builtCollection: Pair<List<CollectionItem>, String>? = null

    /**
     * Counts up on every start, on a lock and on teardown. A late answer of an older run therefore
     * finds no open run and writes nothing into the fresh state (#2311 review).
     */
    private var transferGeneration = 0

    /** Counts up on every template read/write and vault change; older template answers are dropped. */
    private var templateGeneration = 0
    /**
     * Uncertain debit markers survive a lock/unlock of the same vault; the fresh handle handed back
     * by unlock is not the same instance, so keep the markers for the next adoption only (cleared
     * when demo or another vault is adopted).
     */
    private var uncertainMarksAfterLock = false

    /**
     * [mandatesOutdated] counts up when the vault may know more about the mandates than the screen;
     * an unclear collection would then be preselected again. Until a read that began afterwards has
     * succeeded ([mandatesRead]), [reloadSettings] does not release the collection.
     */
    private var mandatesOutdated = 0
    private var mandatesRead = 0
    /** The collection given up in the open vault; its bank call may still run ([rereadMandates] waits). */
    private var interruptedDebit: Job? = null

    /**
     * Zählt pro Konto hoch, sobald eine neue Unsicher-Sperre entsteht. Eine Bestätigung, die vor
     * der Sperre begonnen hat, darf die neuere Sperre nicht mehr entfernen (#4529 review).
     */
    private val uncertainLockGenerations = mutableMapOf<String, Int>()

    private fun noteUncertainLock(accountId: String) {
        synchronized(recipientLock) {
            uncertainLockGenerations[accountId] = (uncertainLockGenerations[accountId] ?: 0) + 1
        }
    }

    private fun uncertainLockGeneration(accountId: String): Int =
        synchronized(recipientLock) { uncertainLockGenerations[accountId] ?: 0 }

    /** Der laufende Überweisungslauf; die Tests warten darauf wie auf [lastWrite]. */
    var lastTransfer: Job? = null

    /** Der letzte Vorlagen-Lesevorgang; Tests warten darauf wie auf [lastWrite]. */
    var lastTemplates: Job? = null

    /**
     * Loads the saved transfer templates (`Vault::list_transfer_templates`) for the open form.
     * Results from an older generation or a replaced/locked vault are dropped; the list belongs
     * to the vault that was asked, never to the next one.
     */
    fun loadTransferTemplates() {
        val vault = ownVault
        val generation = ++templateGeneration
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(transferTemplates = emptyList()) }
            return
        }
        lastTemplates = viewModelScope.launch {
            // The read shares the write lock: a template write committed on IO must not be
            // overtaken by a list that was read just before it and lands afterwards.
            val outcome = writeLock.withLock {
                // Waiting behind another core write can span a lock or vault replacement. Do not
                // touch the old handle or let a stale read through (mirrors templateWrite).
                if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own) {
                    return@withLock Result.success(emptyList<TransferTemplate>())
                }
                try {
                    Result.success(withContext(Dispatchers.IO) { vault.listTransferTemplates() })
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Result.failure(e)
                }
            }
            if (generation != templateGeneration || cleared || ownVault !== vault ||
                _state.value.vaultState != VaultState.Own
            ) {
                return@launch
            }
            outcome.fold(
                onSuccess = { rows -> _state.update { it.copy(transferTemplates = rows) } },
                onFailure = { e -> _state.update { it.copy(error = errorText("Vorlagen lesen", e)) } },
            )
        }
    }

    /**
     * Saves a template (`Vault::save_transfer_template`) and reloads the list from the vault.
     * Uses [lastWrite] and [writeLock] like every other core write, and refuses to write while
     * privacy mode hides the data — the core's message is shown on failure.
     */
    fun saveTransferTemplate(template: TransferTemplate) {
        if (_state.value.privacyMode) {
            _state.update { it.copy(error = "Im Datenschutzmodus lassen sich keine Vorlagen speichern.") }
            return
        }
        templateWrite("Vorlage speichern") { v -> v.saveTransferTemplate(template) }
    }

    /** Deletes a template (`Vault::delete_transfer_template`) and reloads the list. */
    fun deleteTransferTemplate(id: Long) {
        if (_state.value.privacyMode) {
            _state.update { it.copy(error = "Im Datenschutzmodus lassen sich keine Vorlagen löschen.") }
            return
        }
        templateWrite("Vorlage löschen") { v -> v.deleteTransferTemplate(id) }
    }

    /**
     * One template write plus list reload under [writeLock]. The vault-identity and generation
     * checks after the IO work mirror [runWrite]: a lock or vault switch drops the result.
     */
    private fun templateWrite(
        what: String,
        write: (OwnVault) -> Unit,
    ) {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(error = "Überweisungsvorlagen gibt es nur im eigenen Tresor.") }
            return
        }
        val generation = ++templateGeneration
        lastWrite = viewModelScope.launch {
            writeLock.withLock {
                // The write may have waited behind another core write while the vault was locked
                // or replaced. It must not paint into the current state or touch the old handle;
                // returning before setting `saving` also keeps that flag from sticking when the
                // identity check later skips the finally reset.
                if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own) {
                    return@withLock
                }
                // Privacy mode may have been switched on while this write waited behind another
                // core write; template writes must stay blocked in masked mode.
                if (_state.value.privacyMode) {
                    _state.update { it.copy(error = "Im Datenschutzmodus lassen sich keine Vorlagen ändern.") }
                    return@withLock
                }
                // A retry must not keep showing the previous attempt's failure: clear the stale
                // error as the write starts (mirrors the transfer state reset), so a successful
                // save cannot still read as failed in the sheet or templates dialog.
                _state.update { it.copy(saving = true, error = null) }
                try {
                    // Write and reload are separate steps (mirrors runWrite): once the core has
                    // committed, a failed reload must not read as a failed save/delete, and a retry
                    // of the write would duplicate the template.
                    var committed = false
                    val outcome: Result<List<TransferTemplate>> = withContext(Dispatchers.IO) {
                        try {
                            write(vault)
                            committed = true
                            Result.success(vault.listTransferTemplates())
                        } catch (e: kotlinx.coroutines.CancellationException) {
                            throw e
                        } catch (e: Exception) {
                            Result.failure(e)
                        }
                    }
                    if (generation == templateGeneration && !cleared && ownVault === vault &&
                        _state.value.vaultState == VaultState.Own
                    ) {
                        outcome.fold(
                            onSuccess = { rows -> _state.update { it.copy(transferTemplates = rows) } },
                            onFailure = { e ->
                                if (committed) {
                                    _state.update { it.copy(error = staleText(what, e)) }
                                    loadTransferTemplates()
                                } else {
                                    _state.update { it.copy(error = errorText(what, e)) }
                                }
                            },
                        )
                    }
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (generation == templateGeneration && !cleared && ownVault === vault &&
                        _state.value.vaultState == VaultState.Own
                    ) {
                        _state.update { it.copy(error = errorText(what, e)) }
                    }
                } finally {
                    if (!cleared) _state.update { it.copy(saving = false) }
                }
            }
        }
    }

    /**
     * Starts a standing order (`Vault::begin_standing_order`). It runs through the same TAN rail
     * as [startTransfer]; only the success/cancel/unknown wording differs. The vault must be open
     * (no demo bank), and the core validates the order (FinTS only, date, rhythm, IBAN).
     */
    fun startStandingOrder(draft: StandingOrderDraft, pin: String = "") {
        if (_state.value.privacyMode) {
            _state.update { it.copy(error = "Im Datenschutzmodus lassen sich keine Daueraufträge anlegen.") }
            return
        }
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(error = "Daueraufträge lassen sich nur im eigenen Tresor anlegen.") }
            return
        }
        if (_state.value.transferBusy || activeTransfer != null) {
            _state.update { it.copy(error = "Es läuft bereits eine Überweisung.") }
            return
        }
        val accountId = draft.accountId.toLongOrNull()
        if (accountId == null) {
            _state.update { it.copy(error = "Dieser Dauerauftrag braucht ein Konto aus dem Tresor.") }
            return
        }
        val bic = draft.bic.trim().uppercase(java.util.Locale.ROOT).ifEmpty { null }
        val request = StandingOrderRequest(
            accountId = accountId,
            action = StandingOrderAction.CREATE,
            orderRowId = null,
            recipientName = draft.recipient.trim(),
            recipientIban = draft.iban.filter { !it.isWhitespace() }.uppercase(java.util.Locale.ROOT),
            recipientBic = bic,
            amountCents = draft.amountCents,
            purpose = draft.purpose.trim(),
            firstDate = draft.firstDate.toString(),
            lastDate = draft.lastDate?.toString(),
            timeUnit = draft.unit,
            interval = draft.interval,
            execDay = draft.execDay,
        )
        _state.update {
            it.copy(
                transferBusy = true,
                error = null,
                transferDone = null,
                transferChallenge = null,
                transferPayee = null,
                transferInstantDeclined = null,
                transferUnknown = null,
                transferSentNotBooked = null,
                transferIsStanding = true,
                transferDoneIsStanding = false,
            )
        }
        val generation = ++transferGeneration
        lastTransfer = viewModelScope.launch {
            var pendingRun: TransferRun? = null
            try {
                if (generation != transferGeneration || cleared || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                ) {
                    return@launch
                }
                val run = withContext(Dispatchers.IO) {
                    vault.beginStandingOrder(request, pin, demo = false).also { pendingRun = it }
                }
                // A slow bank session can outlive an auto-lock or vault replacement: close the
                // run and drop it before it becomes active or triggers a bank dialogue/TAN for a
                // vault this app no longer owns.
                if (generation != transferGeneration || cleared || ownVault !== vault ||
                    _state.value.vaultState != VaultState.Own
                ) {
                    pendingRun = null
                    runCatching { run.close() }
                    return@launch
                }
                pendingRun = null
                activeTransfer = run
                activeTransferIsStanding = true
                _state.update { it.copy(transferCancelNotice = null) }
                driveTransfer(run, withContext(Dispatchers.IO) { run.start() }, vault, generation)
            } catch (e: kotlinx.coroutines.CancellationException) {
                // A lock cancels this job while the core may already have created the session.
                pendingRun?.let { runCatching { it.close() } }
                throw e
            } catch (e: Exception) {
                if (generation == transferGeneration) failTransfer(e, generation)
            }
        }
    }

    /**
     * Starts a transfer. Without a vault (demo) the booking is only marked locally, as before — the
     * demo has no core and therefore no bank. The core validates the request itself; its message is
     * what the user sees when something is wrong with IBAN, amount or purpose.
     */
    fun startTransfer(draft: SepaTransferDraft, pin: String = "") {
        if (_state.value.privacyMode) {
            _state.update { it.copy(error = "Im Datenschutzmodus lassen sich keine Überweisungen senden.") }
            return
        }
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            submitTransfer(draft)
            _state.update {
                it.copy(
                    transferIsStanding = false,
                    transferDone = "Demo-Tresor: Überweisung nur vorgemerkt — es wurde nichts gesendet.",
                    transferDoneSeq = it.transferDoneSeq + 1,
                    transferDoneIsStanding = false,
                    transferDoneKind = TransferDoneKind.SingleSuccess,
                )
            }
            return
        }
        // `transferBusy` alone is too little (#2311 review): after an unconfirmed cancel, or while a
        // code or the name check waits for the user, the run is open without the app being busy. A
        // second start would replace its handle and leave the bank's order unreachable.
        if (_state.value.transferBusy || activeTransfer != null) {
            _state.update { it.copy(error = "Es läuft bereits eine Überweisung.") }
            return
        }
        val accountId = draft.accountId.toLongOrNull()
        if (accountId == null) {
            _state.update { it.copy(error = "Diese Überweisung braucht ein Konto aus dem Tresor.") }
            return
        }
        val request = TransferRequest(
            accountId = accountId,
            recipientName = draft.recipient.trim(),
            recipientIban = draft.iban.filter { !it.isWhitespace() },
            // The BIC is optional since IBAN-only SEPA; the core derives it when the bank can.
            recipientBic = null,
            amountCents = draft.amountCents,
            purpose = draft.purpose.trim(),
            instant = draft.instant,
            executionDate = draft.executionDate?.toString(),
        )
        _state.update {
            it.copy(
                transferBusy = true,
                error = null,
                transferDone = null,
                transferDoneIsStanding = false,
                transferDoneKind = null,
                transferChallenge = null,
                transferPayee = null,
                transferInstantDeclined = null,
                transferUnknown = null,
                transferSentNotBooked = null,
                transferIsStanding = false,
            )
        }
        val generation = ++transferGeneration
        activeTransferKind = ActiveTransferKind.Single
        lastTransfer = viewModelScope.launch {
            var pendingRun: TransferRun? = null
            try {
                if (paymentStale(vault, generation)) {
                    abortStaleStart(vault, generation, "Überweisung")
                    return@launch
                }
                val run = withContext(Dispatchers.IO) {
                    vault.beginTransfer(request, pin, demo = false).also { pendingRun = it }
                }
                if (paymentStale(vault, generation)) {
                    pendingRun = null
                    runCatching { run.close() }
                    abortStaleStart(vault, generation, "Überweisung")
                    return@launch
                }
                pendingRun = null
                activeTransfer = run
                // The earlier "cancel not confirmed" notice only ends when this run really began: a
                // refused start leaves it standing (#2311 review).
                _state.update { it.copy(transferCancelNotice = null) }
                // UniFFI bridge calls block their Kotlin caller while they poll the Rust future,
                // and that future drives TLS: rustls-platform-verifier's Kotlin half fetches CRLs
                // over HTTP inside verifyCertificateChain. On the main thread this throws
                // NetworkOnMainThreadException — reproduced on the emulator with any bank whose
                // certificate chain has CRL distribution points (e.g. Hamburger Sparkasse,
                // banking-hh7.s-fints-pt-hh.de), while DKB's chain needs no CRL fetch and worked.
                // Only the bridge call leaves the main thread: state updates, identity checks and
                // reload publication below stay on Main so they cannot race vault adoption.
                driveTransfer(run, withContext(Dispatchers.IO) { run.start() }, vault, generation)
            } catch (e: kotlinx.coroutines.CancellationException) {
                pendingRun?.let { runCatching { it.close() } }
                throw e
            } catch (e: Exception) {
                if (generation == transferGeneration) failTransfer(e, generation)
            }
        }
    }

    /** The TAN (or the pasted redirect result) the user typed. */
    fun submitTransferCode(code: String) {
        val run = activeTransfer ?: return
        if (code.isBlank()) return
        _state.update { it.copy(transferBusy = true, error = null) }
        val generation = transferGeneration
        lastTransfer = viewModelScope.launch {
            try {
                driveTransfer(run, bankStep(run) { it.submitCode(code) }, ownVault, generation)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                if (generation == transferGeneration) failTransfer(e, generation)
            }
        }
    }

    /** Name check said "no match": send anyway (the bank then asks for the approval). */
    fun confirmTransferPayee() {
        val run = activeTransfer ?: return
        _state.update { it.copy(transferBusy = true, transferPayee = null) }
        val generation = transferGeneration
        lastTransfer = viewModelScope.launch {
            try {
                driveTransfer(run, bankStep(run) { it.confirmPayee() }, ownVault, generation)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                if (generation == transferGeneration) failTransfer(e, generation)
            }
        }
    }

    /**
     * Cancels the running transfer. Only a confirmed cancellation means nothing was sent; every other
     * answer only says "retry" — the core re-checks with the bank before it would resend anything.
     */
    fun cancelTransfer() {
        val run = activeTransfer ?: return
        val kind = activeTransferKind
        _state.update { it.copy(transferBusy = true) }
        val generation = transferGeneration
        lastTransfer = viewModelScope.launch {
            try {
                when (val outcome = bankStep(run) { it.cancel() }) {
                    is TransferCancel.Cancelled -> {
                        val standing = activeTransferIsStanding || _state.value.transferIsStanding
                        if (kind == ActiveTransferKind.Debit) {
                            abortDebitRun(ownVault, generation)
                        } else {
                            closeTransfer()
                            activeTransferKind = ActiveTransferKind.Single
                            _state.update {
                                it.copy(
                                    transferBusy = false,
                                    transferChallenge = null,
                                    transferPayee = null,
                                    transferCancelNotice = null,
                                    transferIsStanding = false,
                                    // A cancelled batch is done: the sheet starts fresh next time.
                                    batchDraft = if (kind == ActiveTransferKind.Batch) null else it.batchDraft,
                                    transferDone = when {
                                        kind == ActiveTransferKind.Batch -> "Sammelüberweisung abgebrochen — es wurde nichts gesendet."
                                        standing -> "Dauerauftrag abgebrochen — es wurde nichts gesendet."
                                        else -> "Überweisung abgebrochen — es wurde nichts gesendet."
                                    },
                                    transferDoneSeq = it.transferDoneSeq + 1,
                                    transferDoneIsStanding = standing,
                                    transferDoneKind = null,
                                )
                            }
                        }
                    }
                    else -> when {
                        kind == ActiveTransferKind.Debit -> {
                            // An unconfirmed cancellation of a collection may still have been approved
                            // at the bank: retire the run, drop the files, reload the mandates.
                            debitApprovalUnclear(outcome, ownVault, generation)
                        }
                        outcome is TransferCancel.Unknown && _state.value.transferPayee != null -> {
                            // Only FinTS checks the name. With the approval already open in the bank's app
                            // the order may be out, and asking again tells no more (#4464).
                            endUnclearOrder(outcome.reason, "", ownVault)
                        }
                        else -> _state.update {
                            it.copy(transferBusy = false, transferCancelNotice = outcome, transferChallenge = null)
                        }
                    }
                }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                if (generation == transferGeneration) failTransfer(e, generation)
            }
        }
    }

    /** Closes the sheet without touching a running session (the transfer keeps its own state). */
    fun dismissTransfer() = _state.update {
        it.copy(
            transferChallenge = null,
            transferPayee = null,
            transferInstantDeclined = null,
            transferCancelNotice = null,
            transferUnknown = null,
            transferSentNotBooked = null,
            transferDone = null,
            transferDoneIsStanding = false,
            transferIsStanding = false,
            transferDoneKind = null,
        )
    }

    /**
     * Walks the core's state machine until it reaches something the user has to see. Polling steps
     * (push approval, longer downloads) wait for the bank instead of asking the user to do anything.
     */
    private suspend fun driveTransfer(
        initialRun: TransferRun,
        first: TransferStep,
        vault: OwnVault?,
        generation: Int,
    ) {
        var run = initialRun
        var step = first
        while (true) {
            // The vault was locked or the ViewModel torn down meanwhile: this run belongs to nobody
            // any more and must not paint its steps into the fresh state (#2311 review).
            if (generation != transferGeneration) return
            when (val current = step) {
                is TransferStep.NeedsChallenge -> {
                    _state.update { it.copy(transferChallenge = current.challenge, transferPayee = null) }
                    if (current.challenge.kind != ChallengeKind.PUSH && current.challenge.kind != ChallengeKind.PROGRESS) {
                        _state.update { it.copy(transferBusy = false) }
                        return
                    }
                    step = pollUntilAnswered(run, current.challenge, generation) ?: return
                }
                is TransferStep.StillWaiting ->
                    step = pollUntilAnswered(run, current.challenge, generation) ?: return
                is TransferStep.NeedsPayeeConfirmation -> {
                    _state.update {
                        it.copy(transferBusy = false, transferChallenge = null, transferPayee = current.check)
                    }
                    return
                }
                is TransferStep.Finished -> when (activeTransferKind) {
                    ActiveTransferKind.Debit -> {
                        val next = finishDebitGroup(current.outcome, vault, generation) ?: return
                        run = next.first
                        step = next.second
                    }
                    ActiveTransferKind.Batch -> {
                        finishBatchTransfer(current.outcome, vault)
                        return
                    }
                    ActiveTransferKind.Single -> {
                        finishTransfer(current.outcome, vault)
                        return
                    }
                }
                is TransferStep.InstantDeclined -> {
                    if (activeTransferKind == ActiveTransferKind.Debit) {
                        // Nothing was sent for this file either: clear the run and its progress.
                        abortDebitRun(vault, generation)
                        return
                    }
                    // Nothing was sent: the draft stays, the form can offer a normal transfer.
                    closeTransfer()
                    _state.update {
                        it.copy(
                            transferBusy = false,
                            transferChallenge = null,
                            transferInstantDeclined = current.reason,
                            transferIsStanding = false,
                        )
                    }
                    return
                }
                is TransferStep.OutcomeUnknown -> {
                    if (activeTransferKind == ActiveTransferKind.Debit) {
                        debitOutcomeUnknown(current.reason, current.endToEndId, vault)
                    } else {
                        endUnclearOrder(current.reason, current.endToEndId, vault)
                    }
                    return
                }
            }
        }
    }

    /** The bank may have the order: ends the run, and nothing of it stays to be sent again. */
    private suspend fun endUnclearOrder(reason: String, endToEndId: String, vault: OwnVault?) {
        val standing = activeTransferIsStanding || _state.value.transferIsStanding
        // A batch the bank may have accepted must not keep its rows in memory: a
        // reopened sheet plus a fresh begin would create new end-to-end ids and could
        // send the same payments again. Failures that confirm nothing was sent keep it.
        val wasBatch = activeTransferKind == ActiveTransferKind.Batch
        closeTransfer()
        activeTransferKind = ActiveTransferKind.Single
        _state.update {
            it.copy(
                transferBusy = false,
                transferChallenge = null,
                transferPayee = null,
                transferUnknown = TransferUnknown(reason, endToEndId),
                transferIsStanding = standing,
                batchDraft = if (wasBatch) null else it.batchDraft,
            )
        }
        // The core stored a booking marked "Status unklar" unless that write failed too.
        if (vault != null) runWrite(if (standing) "Dauerauftrag laden" else "Überweisung laden", vault) { }
    }

    /** Waits the interval the bank asked for, then polls until the answer is not "still waiting". */
    private suspend fun pollUntilAnswered(
        run: TransferRun,
        challenge: TransferChallenge,
        generation: Int,
    ): TransferStep? {
        val interval = challenge.pollIntervalSeconds.coerceIn(1, 30) * 1_000L
        val expiresAt = challenge.expiresInSeconds?.let { System.currentTimeMillis() + it * 1_000L }
        while (true) {
            delay(interval)
            // A newer run (or a retired one) owns the state now: this old answer must stay out,
            // even when the poll was already in flight while the run was retired.
            if (generation != transferGeneration) return null
            // Ask before looking at the clock (#2311 review): the core's last poll is where an
            // approval becomes Finished, InstantDeclined or OutcomeUnknown. Expiring before it would
            // tell the user to start again although the bank may have taken the order.
            val step = bankStep(run) { it.poll() }
            if (generation != transferGeneration) return null
            if (step !is TransferStep.StillWaiting) return step
            if (expiresAt != null && System.currentTimeMillis() > expiresAt) {
                // Not a success and not a failure of the app: the bank stopped waiting.
                // A submitted collection may still have been taken: let the core remember its
                // mandates as unclear (as it does for a cancellation during an open approval),
                // and never offer the same files again.
                if (activeTransferKind == ActiveTransferKind.Debit) {
                    // Evaluate the answer: expiring a login approval asks the core to cancel a
                    // session that never submitted an order, so `Cancelled` means nothing was sent.
                    val cancellation = withTimeoutOrNull(2_000) {
                        runCatching { bankStep(run) { it.cancel() } }.getOrNull()
                    }
                    throw DebitApprovalExpired(cancellation)
                }
                val what = if (_state.value.transferIsStanding) "den Dauerauftrag" else "die Überweisung"
                throw IllegalStateException("Die Freigabe ist abgelaufen. Bitte $what neu starten.")
            }
            _state.update { it.copy(transferChallenge = step.challenge) }
        }
    }

    private suspend fun finishTransfer(outcome: TransferOutcome, vault: OwnVault?) {
        val standing = activeTransferIsStanding || _state.value.transferIsStanding
        closeTransfer()
        activeTransferKind = ActiveTransferKind.Single
        val booked = outcome.recordError == null
        _state.update {
            it.copy(
                transferBusy = false,
                transferChallenge = null,
                transferPayee = null,
                transferCancelNotice = null,
                transferIsStanding = false,
                // A booked transfer gets the success line; an unbooked one must not look like it.
                transferDone = when {
                    !booked -> null
                    standing -> "Dauerauftrag angelegt"
                    outcome.instant -> "Echtzeitüberweisung freigegeben und vorgemerkt"
                    else -> "Überweisung freigegeben und vorgemerkt"
                },
                transferDoneSeq = it.transferDoneSeq + (if (booked) 1 else 0),
                transferDoneIsStanding = standing && booked,
                transferDoneKind = if (booked) TransferDoneKind.SingleSuccess else null,
                // The order went out but storing it failed: no booking exists, and it must not be sent
                // again — the core says so in `record_error`. Own field, because the reload below
                // clears `error` (#2311 review).
                transferSentNotBooked = outcome.recordError?.let { reason -> "Gesendet, aber nicht gebucht: $reason" },
            )
        }
        if (vault != null) {
            runWrite(if (standing) "Dauerauftrag laden" else "Überweisung laden", vault) { }
        }
    }

    private suspend fun failTransfer(e: Throwable, generation: Int) {
        val standing = activeTransferIsStanding || _state.value.transferIsStanding
        when (activeTransferKind) {
            ActiveTransferKind.Debit -> failDebitRun(e, ownVault, generation)
            ActiveTransferKind.Batch -> {
                closeTransfer()
                activeTransferKind = ActiveTransferKind.Single
                _state.update {
                    it.copy(
                        transferBusy = false, transferChallenge = null, transferPayee = null,
                        error = errorText("Sammelüberweisung", e),
                    )
                }
            }
            ActiveTransferKind.Single -> {
                closeTransfer()
                _state.update {
                    it.copy(
                        transferBusy = false,
                        transferChallenge = null,
                        transferPayee = null,
                        transferIsStanding = false,
                        error = errorText(if (standing) "Dauerauftrag" else "Überweisung", e),
                    )
                }
            }
        }
    }

    private fun closeTransfer() {
        runCatching { activeTransfer?.close() }
        activeTransfer = null
        activeTransferIsStanding = false
    }

    /**
     * Gives up the running session without asking the bank anything: a lock or a dead ViewModel must
     * not report a cancellation it never received (#2311 review). The generation bump makes every
     * late answer of that run write nothing, and the cancelled job stops the polling loop.
     */
    private fun retireTransfer() {
        transferGeneration++
        lastTransfer?.cancel()
        lastTransfer = null
        debitRun = null
        activeTransferKind = ActiveTransferKind.Single
        synchronized(recipientLock) {
            builtCollection = null
            collectionGen++
        }
        closeTransfer()
    }

    // ---------------------------------------------------------------------------------------
    // Sammelüberweisung (#240) und Lastschrifteinzug (#143) — shared TAN rail, core validates.
    // ---------------------------------------------------------------------------------------

    /** Bank steps of a payment that have not answered yet, one entry per call. */
    private val openBankSteps = java.util.concurrent.CopyOnWriteArrayList<TransferRun>()

    private suspend fun <T> bankStep(run: TransferRun, step: suspend (TransferRun) -> T): T {
        openBankSteps += run
        try {
            return withContext(Dispatchers.IO) { step(run) }
        } finally {
            openBankSteps -= run
        }
    }

    /**
     * [retireTransfer] while the vault stays open. A collection that may be at the bank locks its
     * account at once, and the mandates are read again when the session has ended: only then does
     * the core know that the collection is unclear. Returns what to tell the user, without account
     * names or amounts (privacy mode); null when nothing of a collection was sent.
     */
    private fun retireTransferInOpenVault(): String? {
        val vault = ownVault
        val run = debitRun
        val session = activeTransfer
        val job = lastTransfer
        val before = _state.value
        val done = before.debitProgress?.done ?: 0
        val total = before.debitProgress?.total ?: 0
        // As in the core: an order waiting for a TAN that is typed here is not executed without it.
        val kind = before.transferChallenge?.kind
        val waitsForCode = before.transferPayee == null && kind != null &&
            kind != ChallengeKind.PUSH && kind != ChallengeKind.PROGRESS
        val unclear = session != null &&
            (session in openBankSteps || (session.awaitsOrderApproval() && !waitsForCode))
        retireTransfer()
        if (vault == null || run == null || (!unclear && done == 0)) return null
        val accountId = run.accountId.toString()
        val lock = unclear || run.saveFailed
        ++mandatesOutdated
        synchronized(recipientLock) {
            if (lock) noteUncertainLock(accountId)
            _state.update {
                it.copy(
                    collectionLocksLoaded = false,
                    collectionUncertainAccountIds =
                        if (lock) it.collectionUncertainAccountIds + accountId else it.collectionUncertainAccountIds,
                )
            }
        }
        interruptedDebit = job
        if (lock) viewModelScope.launch { updatePersistedUncertain(vault, accountId, add = true) }
        reloadSettings(vault)
        if (!unclear) {
            return "Lastschriften teilweise eingereicht ($done von $total) — die weiteren Dateien wurden nicht gesendet."
        }
        return debitApprovalNotice(
            expired = false, outcome = null, done = done, total = total,
            refusalMessage = "Der laufende Einzug wurde unterbrochen, sein Ausgang ist unklar. " +
                "Bitte im Online-Banking prüfen und nicht erneut einreichen.",
        )
    }

    /** A session may only begin/continue while the same vault is open and privacy mode is off. */
    private fun paymentStale(vault: OwnVault, generation: Int): Boolean =
        generation != transferGeneration || cleared || ownVault !== vault ||
            _state.value.vaultState != VaultState.Own || _state.value.privacyMode

    private fun paymentMessage(e: Throwable, fallback: String): String =
        e.message?.takeIf { it.isNotBlank() } ?: fallback

    private fun collectionLocksPendingMessage(): String =
        "Die gespeicherten Einzugssperren werden noch geladen. Bitte kurz warten."

    private fun collectionUncertainMessage(): String =
        "Der vorige Einzug ist beim Abgleich mit der Bank noch ungeklärt. Bitte im Online-Banking " +
            "prüfen und erst danach neu vorbereiten."

    private fun collectionReconcilingMessage(): String =
        "Der letzte Einzug wird noch mit dem Tresor abgeglichen. Bitte gleich erneut versuchen."

    /**
     * The error line of the collection sheet once the persisted locks have loaded or a result has
     * been reconciled: the stale "still loading"/"still reconciling" placeholder gives way to the
     * selected account's current state — or to nothing. Any other message stays untouched.
     */
    private fun collectionErrorAfterLocksLoaded(s: AppUiState): String? {
        val accountId = s.collectionAccountId ?: return null
        val current = when {
            accountId in s.collectionReconcilingAccountIds -> collectionReconcilingMessage()
            accountId in s.collectionUncertainAccountIds -> collectionUncertainMessage()
            else -> null
        }
        val placeholders = listOf(collectionLocksPendingMessage(), collectionReconcilingMessage())
        return if (s.collectionError in placeholders) current else s.collectionError
    }

    /** Blocks new builds/submissions until the just-finished run has published its result. */
    private fun beginCollectionReconciliation(accountId: String?) {
        if (accountId == null) return
        synchronized(recipientLock) {
            _state.update {
                it.copy(collectionReconcilingAccountIds = it.collectionReconcilingAccountIds + accountId)
            }
        }
    }

    private fun endCollectionReconciliation(vault: OwnVault, accountId: String?) {
        if (accountId == null) return
        synchronized(recipientLock) {
            if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own) return
            _state.update {
                val ended = it.copy(collectionReconcilingAccountIds = it.collectionReconcilingAccountIds - accountId)
                if (ended.collectionAccountId == null || !ended.collectionLocksLoaded) ended
                else ended.copy(collectionError = collectionErrorAfterLocksLoaded(ended))
            }
        }
    }

    /**
     * Keeps the batch sheet's draft in ViewModel memory only. It is deliberately never written to
     * saved state, so payment data cannot outlive the process in the plaintext bundle.
     */
    fun updateBatchDraft(draft: BatchTransferDraft) = _state.update { it.copy(batchDraft = draft) }

    /** Drops the batch draft when the user dismisses the sheet without submitting. */
    fun clearBatchDraft() = _state.update { it.copy(batchDraft = null) }

    /** Starts the batch transfer drafted in the sheet (`begin_batch_transfer`). */
    fun startBatchTransfer(draft: BatchTransferDraft, pin: String = "") {
        // Remember the typed draft for a refused/declined start in memory (never in saved state).
        _state.update { it.copy(batchDraft = draft) }
        val request = draft.toRequest()
        if (request == null) {
            _state.update { it.copy(error = draft.problem() ?: "Die Sammelüberweisung ist unvollständig.") }
            return
        }
        startBatchTransfer(request, pin)
    }

    /**
     * Starts a batch transfer. The core checks every payment and names the first faulty row; the
     * bank dialogue uses the same TAN rail as a single transfer. Demo has no core to send with, so
     * nothing pretends to be sent.
     */
    fun startBatchTransfer(request: BatchTransferRequest, pin: String = "") {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update {
                it.copy(error = "Sammelüberweisungen brauchen einen eigenen Tresor — im Demo-Tresor wird nichts gesendet.")
            }
            return
        }
        if (_state.value.privacyMode) {
            _state.update { it.copy(error = "Im Datenschutzmodus lassen sich keine Sammelüberweisungen senden.") }
            return
        }
        if (_state.value.transferBusy || activeTransfer != null || debitRun != null) {
            _state.update { it.copy(error = "Es läuft bereits eine Zahlung.") }
            return
        }
        if (request.payments.isEmpty()) {
            _state.update { it.copy(error = "Die Sammelüberweisung enthält keine Zahlung.") }
            return
        }
        _state.update {
            it.copy(
                transferBusy = true, error = null, transferDone = null, transferDoneKind = null,
                transferChallenge = null,
                transferPayee = null, transferInstantDeclined = null, transferUnknown = null,
                transferSentNotBooked = null,
            )
        }
        val generation = ++transferGeneration
        activeTransferKind = ActiveTransferKind.Batch
        lastTransfer = viewModelScope.launch {
            var pendingRun: TransferRun? = null
            try {
                if (paymentStale(vault, generation)) {
                    abortStaleStart(vault, generation, "Sammelüberweisung")
                    return@launch
                }
                val run = withContext(Dispatchers.IO) {
                    vault.beginBatchTransfer(request, pin, demo = false).also { pendingRun = it }
                }
                if (paymentStale(vault, generation)) {
                    pendingRun = null
                    runCatching { run.close() }
                    abortStaleStart(vault, generation, "Sammelüberweisung")
                    return@launch
                }
                pendingRun = null
                activeTransfer = run
                _state.update { it.copy(transferCancelNotice = null) }
                driveTransfer(run, withContext(Dispatchers.IO) { run.start() }, vault, generation)
            } catch (e: kotlinx.coroutines.CancellationException) {
                pendingRun?.let { runCatching { it.close() } }
                throw e
            } catch (e: Exception) {
                if (generation == transferGeneration) failTransfer(e, generation)
            }
        }
    }

    /** The start was refused after the await (privacy switch, vault change, lock). */
    private fun abortStaleStart(vault: OwnVault, generation: Int, what: String) {
        if (generation != transferGeneration || cleared || ownVault !== vault ||
            _state.value.vaultState != VaultState.Own
        ) return
        activeTransferKind = ActiveTransferKind.Single
        _state.update {
            it.copy(
                transferBusy = false, transferChallenge = null, transferPayee = null,
                error = if (it.privacyMode) "Im Datenschutzmodus lassen sich keine Zahlungen senden." else "$what unterbrochen.",
            )
        }
    }

    private suspend fun finishBatchTransfer(outcome: TransferOutcome, vault: OwnVault?) {
        closeTransfer()
        activeTransferKind = ActiveTransferKind.Single
        val booked = outcome.recordError == null
        _state.update {
            it.copy(
                transferBusy = false,
                transferChallenge = null,
                transferPayee = null,
                transferCancelNotice = null,
                transferDone = if (booked) "Sammelüberweisung freigegeben und vorgemerkt" else null,
                transferDoneKind = null,
                // The bank accepted the batch even when local booking failed: never let a reopened
                // sheet resend the same rows (duplicate payment).
                batchDraft = null,
                transferSentNotBooked = outcome.recordError?.let { reason -> "Gesendet, aber nicht gebucht: $reason" },
            )
        }
        if (vault != null) runWrite("Sammelüberweisung laden", vault) { }
    }

    // ---- Lastschriften: Dateien erzeugen, einreichen, als eingezogen markieren ---------------

    /** Opens the collection sheet for [accountId] (or the first collectable account) and loads its creditor id. */
    fun openCollection(accountId: String? = null) {
        if (_state.value.privacyMode) {
            _state.update { it.copy(error = "Im Datenschutzmodus lässt sich kein Einzug vorbereiten.") }
            return
        }
        if (_state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(error = "Lastschriften lassen sich nur im eigenen Tresor vorbereiten.") }
            return
        }
        if (_state.value.transferBusy || activeTransfer != null || debitRun != null) {
            _state.update { it.copy(error = "Es läuft bereits eine Zahlung.") }
            return
        }
        val accounts = debitAccounts(_state.value.data.accounts)
        val chosen = if (accountId == null) {
            accounts.firstOrNull { acc -> _state.value.data.mandates.any { it.collectableFrom(acc.id) } }
                ?: accounts.firstOrNull()
        } else {
            accounts.firstOrNull { it.id == accountId }
        }
        val chosenId = chosen?.id?.toLongOrNull()
        if (chosen == null || chosenId == null) {
            _state.update {
                it.copy(
                    error = if (accountId != null) "Das gewählte Konto ist für Lastschriften nicht verfügbar."
                    else "Kein FinTS-Girokonto mit IBAN für Lastschriften vorhanden.",
                )
            }
            return
        }
        val gen = synchronized(recipientLock) {
            collectionGen++
            builtCollection = null
            _state.update {
                it.copy(
                    collectionOpen = true, collectionAccountId = chosen.id, collectionFiles = emptyList(),
                    collectionDue = null, creditorId = null,
                    collectionError = when {
                        !it.collectionLocksLoaded -> collectionLocksPendingMessage()
                        chosen.id in it.collectionReconcilingAccountIds -> collectionReconcilingMessage()
                        chosen.id in it.collectionUncertainAccountIds -> collectionUncertainMessage()
                        else -> null
                    },
                    collectionBusy = false, debitProgress = null, collectionLines = null, collectionDraftDue = null,
                )
            }
            collectionGen
        }
        // If the settings load exhausted its attempts earlier, the fail-closed locks guard
        // would keep the sheet unusable forever: retry once per reopen while no load runs.
        if (!_state.value.collectionLocksLoaded) retryCollectionLocks()
        loadCreditorId(chosenId, gen)
    }

    private fun retryCollectionLocks() {
        if (settingsLoad?.isActive != true) ownVault?.let { reloadSettings(it) }
    }

    /** Stores the lines the user is editing in the open collection sheet (ViewModel memory only). */
    fun updateCollectionLines(lines: List<CollectionLineDraft>) {
        val accountId = _state.value.collectionAccountId ?: return
        if (accountId in _state.value.collectionUncertainAccountIds) return
        // An in-flight build/collectionGen would otherwise publish files for the pre-edit items.
        if (_state.value.transferBusy || debitRun != null || _state.value.collectionBusy) return
        synchronized(recipientLock) {
            val invalidateBuilt = builtCollection != null
            if (invalidateBuilt) builtCollection = null
            _state.update {
                it.copy(
                    collectionLines = lines,
                    collectionFiles = if (invalidateBuilt) emptyList() else it.collectionFiles,
                    collectionDue = if (invalidateBuilt) null else it.collectionDue,
                )
            }
        }
    }

    /** Stores the due date picked in the open collection sheet (ViewModel memory only). */
    fun updateCollectionDraftDue(due: LocalDate) {
        val accountId = _state.value.collectionAccountId ?: return
        if (accountId in _state.value.collectionUncertainAccountIds) return
        if (_state.value.transferBusy || debitRun != null || _state.value.collectionBusy) return
        synchronized(recipientLock) {
            val invalidateBuilt = builtCollection != null
            if (invalidateBuilt) builtCollection = null
            _state.update {
                it.copy(
                    collectionDraftDue = due,
                    collectionFiles = if (invalidateBuilt) emptyList() else it.collectionFiles,
                    collectionDue = if (invalidateBuilt) null else it.collectionDue,
                )
            }
        }
    }

    /**
     * The user checked the uncertain collection in online banking: allow preparing a new one for
     * this account again. Kept explicit so closing/reopening the sheet cannot bypass the block.
     */
    fun acknowledgeCollectionUnknown() {
        val accountId = _state.value.collectionAccountId ?: return
        if (_state.value.privacyMode) {
            _state.update { it.copy(collectionError = "Im Datenschutzmodus lässt sich der Einzug nicht freigeben.") }
            return
        }
        if (accountId !in _state.value.collectionUncertainAccountIds) return
        val lockGeneration = synchronized(recipientLock) {
            if (accountId !in _state.value.collectionUncertainAccountIds) return
            uncertainLockGenerations[accountId] ?: 0
        }
        val vault = ownVault
        viewModelScope.launch {
            // Persist the release first and under the write lock, so a later uncertain lock for
            // the same account cannot be overwritten by an older, unawaited clear (#4098 review).
            val persisted = vault != null &&
                updatePersistedUncertain(vault, accountId, add = false, expectedGeneration = lockGeneration)
            if (!persisted) {
                synchronized(recipientLock) {
                    if (!cleared && ownVault === vault && _state.value.vaultState == VaultState.Own &&
                        _state.value.collectionAccountId == accountId
                    ) {
                        _state.update {
                            it.copy(
                                collectionError = "Die Freigabe konnte nicht gespeichert werden. " +
                                    "Der Einzug bleibt für dieses Konto gesperrt.",
                            )
                        }
                    }
                }
                return@launch
            }
            var restartGen: Int? = null
            synchronized(recipientLock) {
                if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own) return@launch
                if (accountId !in _state.value.collectionUncertainAccountIds) return@launch
                // Eine inzwischen neu entstandene Unsicher-Sperre (z. B. ein weiterer Einzug mit
                // unklarem Ausgang) gehört nicht mehr zu dieser Bestätigung (#4529 review).
                if (uncertainLockGeneration(accountId) != lockGeneration) return@launch
                _state.update {
                    it.copy(collectionUncertainAccountIds = it.collectionUncertainAccountIds - accountId)
                }
                // Only the sheet still showing this account owns the reset and a new creditor read;
                // a user who switched to B keeps B's draft, files and in-flight read.
                if (_state.value.collectionOpen && _state.value.collectionAccountId == accountId) {
                    collectionGen++
                    builtCollection = null
                    _state.update {
                        it.copy(
                            collectionFiles = emptyList(), collectionDue = null,
                            collectionLines = null, collectionDraftDue = null, collectionError = null,
                        )
                    }
                    restartGen = collectionGen
                }
            }
            restartGen?.let { gen -> accountId.toLongOrNull()?.let { loadCreditorId(it, gen) } }
        }
    }

    /**
     * Adds or removes one account from the persisted uncertain-collection set, serialised by writeLock.
     * A new lock is also stored behind the demo: the app may end before the return to the own vault.
     */
    private suspend fun updatePersistedUncertain(
        vault: OwnVault,
        accountId: String,
        add: Boolean,
        expectedGeneration: Int? = null,
    ): Boolean = try {
        writeLock.withLock {
            if (!isCurrent(vault) || (!add && _state.value.vaultState != VaultState.Own)) {
                false
            } else if (expectedGeneration != null && uncertainLockGeneration(accountId) != expectedGeneration) {
                // A newer uncertainty lock for this account arrived before this acknowledgement
                // obtained the write lock. Do not clear it; the stale caller returns below.
                true
            } else withContext(ioDispatcher) {
                val stored = vault.getSetting(COLLECTION_UNCERTAIN_KEY).orEmpty()
                val ids = stored.split(',').map { it.trim() }.filter { it.isNotEmpty() }.toMutableSet()
                if (add) ids += accountId else ids -= accountId
                vault.setSetting(
                    COLLECTION_UNCERTAIN_KEY,
                    if (ids.isEmpty()) "" else ids.joinToString(","),
                )
                true
            }
        }
    } catch (e: kotlinx.coroutines.CancellationException) {
        throw e
    } catch (e: Exception) {
        false
    }

    fun selectCollectionAccount(accountId: String) {
        // Choosing the account that is already selected must not rebuild the sheet or drop its files.
        if (accountId == _state.value.collectionAccountId) return
        if (_state.value.transferBusy || debitRun != null || _state.value.collectionBusy) return
        val account = debitAccounts(_state.value.data.accounts).firstOrNull { it.id == accountId } ?: return
        val accountIdLong = account.id.toLongOrNull() ?: return
        val gen = synchronized(recipientLock) {
            collectionGen++
            builtCollection = null
            _state.update {
                it.copy(
                    collectionAccountId = account.id, collectionFiles = emptyList(), collectionDue = null,
                    creditorId = null,
                    collectionError = when {
                        !it.collectionLocksLoaded -> collectionLocksPendingMessage()
                        account.id in it.collectionUncertainAccountIds -> collectionUncertainMessage()
                        else -> null
                    },
                    debitProgress = null, collectionLines = null, collectionDraftDue = null,
                )
            }
            collectionGen
        }
        loadCreditorId(accountIdLong, gen)
    }

    private fun loadCreditorId(accountId: Long, gen: Int, clearBusy: Boolean = false): Job? {
        val vault = ownVault
        if (vault == null) {
            if (clearBusy) synchronized(recipientLock) {
                if (gen == collectionGen) _state.update { it.copy(collectionBusy = false) }
            }
            return null
        }
        return viewModelScope.launch(ioDispatcher) {
            val outcome = try {
                Result.success(vault.creditorId(accountId))
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(e)
            }
            synchronized(recipientLock) {
                if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                    gen != collectionGen || _state.value.collectionAccountId != accountId.toString()
                ) return@launch
                outcome.fold(
                    onSuccess = { id ->
                        _state.update {
                            it.copy(
                                creditorId = id,
                                collectionBusy = if (clearBusy) false else it.collectionBusy,
                                // A successful read ends the wait the sheet opened with: the stale
                                // "locks still loading" placeholder gives way to the account's
                                // current state; an unrelated collectionError stays untouched.
                                collectionError = if (it.collectionLocksLoaded) {
                                    collectionErrorAfterLocksLoaded(it)
                                } else it.collectionError,
                            )
                        }
                    },
                    onFailure = { e ->
                        _state.update {
                            it.copy(
                                collectionBusy = if (clearBusy) false else it.collectionBusy,
                                collectionError = paymentMessage(e, "Gläubiger-ID konnte nicht gelesen werden."),
                            )
                        }
                    },
                )
            }
        }
    }

    /** Saves (or clears, with an empty string) the creditor id of the selected collection account. */
    fun saveCreditorId(creditorId: String) {
        val vault = ownVault
        val accountId = _state.value.collectionAccountId?.toLongOrNull()
        if (vault == null || _state.value.vaultState != VaultState.Own || accountId == null) {
            _state.update { it.copy(collectionError = "Die Gläubiger-ID lässt sich nur im eigenen Tresor speichern.") }
            return
        }
        if (_state.value.privacyMode) {
            _state.update { it.copy(collectionError = "Im Datenschutzmodus lässt sich keine Gläubiger-ID ändern.") }
            return
        }
        if (_state.value.collectionBusy) return
        val gen = synchronized(recipientLock) {
            // Discard the creditor-ID load started by openCollection so only the post-save
            // reload (clearBusy = true) may publish creditorId.
            ++collectionGen
            _state.update { it.copy(collectionBusy = true, collectionError = null) }
            collectionGen
        }
        lastWrite = viewModelScope.launch {
            try {
                val outcome = runWrite("Gläubiger-ID speichern", vault, blockInPrivacy = true) {
                    it.setCreditorId(accountId, creditorId.trim())
                }
                var reload = false
                synchronized(recipientLock) {
                    if (gen != collectionGen) return@launch
                    when (outcome) {
                        WriteOutcome.Written, WriteOutcome.WrittenStaleSnapshot -> {
                            // Built files embed the previous creditor id; changing it invalidates them.
                            builtCollection = null
                            _state.update {
                                it.copy(
                                    collectionError = null, collectionFiles = emptyList(),
                                    collectionDue = null,
                                )
                            }
                            reload = true
                        }
                        WriteOutcome.Failed -> _state.update {
                            it.copy(collectionBusy = false, collectionError = it.error ?: "Gläubiger-ID konnte nicht gespeichert werden.")
                        }
                        WriteOutcome.Dropped -> _state.update { it.copy(collectionBusy = false) }
                    }
                }
                if (reload) loadCreditorId(accountId, gen, clearBusy = true)?.join()
            } catch (e: kotlinx.coroutines.CancellationException) {
                synchronized(recipientLock) {
                    if (gen == collectionGen) _state.update { it.copy(collectionBusy = false) }
                }
                throw e
            } catch (e: Exception) {
                synchronized(recipientLock) {
                    if (gen == collectionGen) {
                        _state.update {
                            it.copy(collectionBusy = false, collectionError = it.error ?: "Gläubiger-ID konnte nicht gespeichert werden.")
                        }
                    }
                }
            }
        }
    }

    /** Builds the `pain.008` files for the included lines (`build_collection_files`). */
    fun buildCollectionFiles(accountId: Long, items: List<CollectionItem>, collectionDate: String) {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(collectionError = "Dateien lassen sich nur im eigenen Tresor erzeugen.") }
            return
        }
        if (_state.value.privacyMode) {
            _state.update { it.copy(collectionError = "Im Datenschutzmodus lassen sich keine Lastschriftdateien erzeugen.") }
            return
        }
        if (!_state.value.collectionLocksLoaded) {
            _state.update { it.copy(collectionOpen = true, collectionError = collectionLocksPendingMessage()) }
            retryCollectionLocks()
            return
        }
        if (accountId.toString() in _state.value.collectionReconcilingAccountIds) {
            _state.update {
                it.copy(collectionOpen = true, collectionError = collectionReconcilingMessage())
            }
            return
        }
        if (accountId.toString() in _state.value.collectionUncertainAccountIds) {
            _state.update {
                it.copy(collectionOpen = true, collectionError = collectionUncertainMessage())
            }
            return
        }
        if (_state.value.collectionBusy || _state.value.saving || _state.value.transferBusy || debitRun != null) return
        if (items.isEmpty()) {
            _state.update { it.copy(collectionError = "Bitte mindestens ein Mandat mit gültigem Betrag auswählen.") }
            return
        }
        val gen = synchronized(recipientLock) {
            _state.update { it.copy(collectionBusy = true, collectionError = null) }
            collectionGen
        }
        lastCollectionBuild = viewModelScope.launch(ioDispatcher) {
            val outcome = try {
                Result.success(vault.buildCollectionFiles(accountId, items, collectionDate))
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                Result.failure(e)
            }
            synchronized(recipientLock) {
                if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                    gen != collectionGen || _state.value.collectionAccountId != accountId.toString()
                ) return@launch
                outcome.fold(
                    onSuccess = { files ->
                        builtCollection = items to collectionDate
                        _state.update {
                            it.copy(
                                collectionBusy = false, collectionFiles = files,
                                collectionDue = collectionDate,
                                collectionDraftDue = runCatching { LocalDate.parse(collectionDate) }.getOrNull(),
                                collectionError = null,
                            )
                        }
                    },
                    onFailure = { e ->
                        builtCollection = null
                        _state.update {
                            it.copy(
                                collectionBusy = false, collectionFiles = emptyList(),
                                collectionError = paymentMessage(e, "Dateien konnten nicht erzeugt werden."),
                            )
                        }
                    },
                )
            }
        }
    }

    /** Back from the files to the lines; invalidates any in-flight build. */
    fun clearCollectionFiles() {
        if (_state.value.transferBusy || debitRun != null || _state.value.collectionBusy) return
        synchronized(recipientLock) {
            collectionGen++
            builtCollection = null
            _state.update {
                it.copy(collectionFiles = emptyList(), collectionDue = null, collectionError = null, debitProgress = null)
            }
        }
    }

    fun closeCollection() {
        if (_state.value.transferBusy || debitRun != null) return
        synchronized(recipientLock) {
            collectionGen++
            builtCollection = null
            _state.update {
                it.copy(
                    collectionOpen = false, collectionAccountId = null, collectionFiles = emptyList(),
                    collectionDue = null, creditorId = null, collectionError = null, collectionBusy = false,
                    debitProgress = null, collectionLines = null, collectionDraftDue = null,
                )
            }
        }
    }

    /** Submits every built file, one after the other, each with its own TAN (`begin_direct_debit`). */
    fun submitCollection(b2bConfirmed: Boolean, pin: String) {
        val vault = ownVault
        val built = builtCollection
        val accountId = _state.value.collectionAccountId?.toLongOrNull()
        val files = _state.value.collectionFiles
        if (vault == null || _state.value.vaultState != VaultState.Own || accountId == null) {
            _state.update { it.copy(collectionOpen = true, collectionError = "Lastschriften lassen sich nur im eigenen Tresor einreichen.") }
            return
        }
        if (_state.value.privacyMode) {
            _state.update { it.copy(collectionOpen = true, collectionError = "Im Datenschutzmodus lassen sich keine Lastschriften einreichen.") }
            return
        }
        if (!_state.value.collectionLocksLoaded) {
            _state.update { it.copy(collectionOpen = true, collectionError = collectionLocksPendingMessage()) }
            retryCollectionLocks()
            return
        }
        if (accountId.toString() in _state.value.collectionReconcilingAccountIds) {
            _state.update {
                it.copy(collectionOpen = true, collectionError = collectionReconcilingMessage())
            }
            return
        }
        if (accountId.toString() in _state.value.collectionUncertainAccountIds) {
            _state.update {
                it.copy(collectionOpen = true, collectionError = collectionUncertainMessage())
            }
            return
        }
        if (_state.value.transferBusy || activeTransfer != null || debitRun != null ||
            _state.value.collectionBusy || _state.value.saving
        ) {
            // Keep the sheet closed behind an active TAN dialog; only the message changes.
            _state.update { it.copy(collectionError = "Es läuft bereits eine Zahlung.") }
            return
        }
        if (files.isEmpty() || built == null) {
            _state.update { it.copy(collectionOpen = true, collectionError = "Bitte zuerst die Dateien erzeugen.") }
            return
        }
        val (items, due) = built
        debitRun = PendingDebitRun(
            accountId = accountId,
            items = items,
            due = due,
            remaining = files.toList(),
            total = files.size,
            batchBooking = true,
            b2bConfirmed = b2bConfirmed,
            pin = pin,
        )
        _state.update {
            it.copy(
                collectionOpen = false, collectionError = null,
                transferBusy = true, error = null, transferDone = null, transferDoneKind = null,
                transferChallenge = null,
                transferPayee = null, transferInstantDeclined = null, transferUnknown = null,
                transferSentNotBooked = null,
                debitProgress = DebitProgress(done = 0, total = files.size),
            )
        }
        val generation = ++transferGeneration
        activeTransferKind = ActiveTransferKind.Debit
        lastTransfer = viewModelScope.launch { startNextDebitGroup(vault, generation) }
    }

    private suspend fun startNextDebitGroup(vault: OwnVault, generation: Int) {
        val run = debitRun ?: return
        val file = run.remaining.firstOrNull() ?: return
        val fileMandateIds = file.mandateIds.toSet()
        val items = run.items.filter { it.mandateId in fileMandateIds }
        val request = DirectDebitRequest(
            accountId = run.accountId, items = items, collectionDate = run.due,
            sequence = file.sequence, b2bConfirmed = run.b2bConfirmed, batchBooking = run.batchBooking,
        )
        var pending: TransferRun? = null
        try {
            if (paymentStale(vault, generation)) {
                abortDebitRun(vault, generation)
                return
            }
            val session = withContext(Dispatchers.IO) {
                vault.beginDirectDebit(request, run.pin, demo = false).also { pending = it }
            }
            if (paymentStale(vault, generation) || debitRun == null) {
                pending = null
                runCatching { session.close() }
                abortDebitRun(vault, generation)
                return
            }
            pending = null
            activeTransfer = session
            _state.update { it.copy(transferCancelNotice = null) }
            driveTransfer(session, bankStep(session) { it.start() }, vault, generation)
        } catch (e: kotlinx.coroutines.CancellationException) {
            pending?.let { runCatching { it.close() } }
            throw e
        } catch (e: Exception) {
            failDebitRun(e, vault, generation)
        }
    }

    /**
     * One file was accepted (the core already recorded its mandates as collected): next file, or
     * done. Returns the next session and its first step so the same coroutine keeps driving the TAN
     * rail; null ends the run.
     */
    private suspend fun finishDebitGroup(
        outcome: TransferOutcome,
        vault: OwnVault?,
        generation: Int,
    ): Pair<TransferRun, TransferStep>? {
        closeTransfer()
        val run = debitRun
        if (run == null) {
            activeTransferKind = ActiveTransferKind.Single
            _state.update {
                it.copy(
                    transferBusy = false, transferChallenge = null, transferPayee = null,
                    transferCancelNotice = null, debitProgress = null,
                )
            }
            return null
        }
        val remaining = run.remaining.drop(1)
        val done = run.total - remaining.size
        if (outcome.recordError != null) {
            run.saveFailed = true
            _state.update {
                it.copy(transferSentNotBooked = "Ausgeführt, aber nicht gespeichert: ${outcome.recordError}")
            }
        }
        if (remaining.isEmpty()) {
            val accountId = run.accountId.toString()
            if (vault != null) beginCollectionReconciliation(accountId)
            debitRun = null
            activeTransferKind = ActiveTransferKind.Single
            _state.update {
                it.copy(
                    transferBusy = false, transferChallenge = null, transferPayee = null,
                    transferCancelNotice = null,
                    debitProgress = null, collectionOpen = false, collectionFiles = emptyList(),
                    collectionDue = null, collectionError = null,
                    collectionLines = null, collectionDraftDue = null,
                    transferDone = if (!run.saveFailed && it.transferSentNotBooked == null) {
                        "Lastschriften eingereicht und unter „Geplant“ vorgemerkt"
                    } else null,
                    transferDoneKind = null,
                )
            }
            if (vault != null) {
                reloadDebitMandates(
                    vault,
                    accountId,
                    saveWarning = run.saveFailed,
                )
            }
            return null
        }
        run.remaining = remaining
        _state.update {
            it.copy(
                transferBusy = true, debitProgress = DebitProgress(done = done, total = run.total),
                transferChallenge = null, transferPayee = null,
            )
        }
        val vaultNow = vault
        if (vaultNow == null || paymentStale(vaultNow, generation)) {
            abortDebitRun(vaultNow, generation)
            return null
        }
        val file = remaining.first()
        val fileMandateIds = file.mandateIds.toSet()
        val items = run.items.filter { it.mandateId in fileMandateIds }
        val request = DirectDebitRequest(
            accountId = run.accountId, items = items, collectionDate = run.due,
            sequence = file.sequence, b2bConfirmed = run.b2bConfirmed, batchBooking = run.batchBooking,
        )
        var pendingNext: TransferRun? = null
        val nextRun = try {
            withContext(Dispatchers.IO) {
                vaultNow.beginDirectDebit(request, run.pin, demo = false).also { pendingNext = it }
            }
        } catch (e: kotlinx.coroutines.CancellationException) {
            // Cancelled while the bank session was being opened: close it, nothing else can reach it.
            pendingNext?.let { runCatching { it.close() } }
            throw e
        } catch (e: Exception) {
            failDebitRun(e, vaultNow, generation)
            return null
        }
        if (paymentStale(vaultNow, generation) || debitRun == null) {
            runCatching { nextRun.close() }
            abortDebitRun(vaultNow, generation)
            return null
        }
        activeTransfer = nextRun
        val step = try {
            bankStep(nextRun) { it.start() }
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            failDebitRun(e, vaultNow, generation)
            return null
        }
        _state.update { it.copy(transferCancelNotice = null) }
        return nextRun to step
    }

    /**
     * A collection run failed before/while sending one file: keep the files only when no file has
     * been accepted yet. Once an earlier file went through, retaining it would send its mandates
     * (and the earlier ones) to the bank a second time on the next attempt, so clear them and
     * reload the core like the partial-abort path.
     */
    private suspend fun failDebitRun(e: Throwable, vault: OwnVault?, generation: Int) {
        // The vault may have been locked/replaced or the run retired while the bank IO was in
        // flight: a stale completion must not resurrect the sheet or overwrite the fresh state.
        if (generation != transferGeneration || cleared || vault == null || ownVault !== vault ||
            _state.value.vaultState != VaultState.Own
        ) return
        // Capture before closeTransfer(): the progress tells us which files went through.
        val progress = _state.value.debitProgress
        val done = progress?.done ?: 0
        val total = progress?.total ?: 0
        val accountId = debitRun?.accountId?.toString() ?: _state.value.collectionAccountId
        val message = paymentMessage(e, "Der Einzug ist fehlgeschlagen: ${e.javaClass.simpleName}")
        // Limit the safeguard to the refused file's mandates: an earlier successful file's
        // `lastCollected` must not mask a missing unclear marker on the refused file (#4098 review).
        val expectedUnclear = if (message.contains("Die Bank kann den Einzug trotzdem angenommen haben")) {
            debitRun?.let { run ->
                run.remaining.firstOrNull()?.let { file ->
                    runCatching { LocalDate.parse(run.due) }.getOrNull()?.let { due ->
                        due to file.mandateIds.toSet()
                    }
                }
            }
        } else null
        val expired = e is DebitApprovalExpired
        val cancelOutcome = (e as? DebitApprovalExpired)?.cancelOutcome
        // Keep an earlier file's failed record when this terminal path clears the run (#4098 review).
        val runSaveFailed = debitRun?.saveFailed == true
        // `Cancelled` confirms that no order was sent, for any `done` value (#4098 review).
        val nothingSent = expired && cancelOutcome is TransferCancel.Cancelled
        // A bank refusal that may still have been accepted is uncertain like an expired approval:
        // never reopen the form with the same files, and count that file as submitted with unclear
        // status instead of "not sent" (fzwo review).
        val uncertain = !nothingSent && (expired || expectedUnclear != null)
        val notice = when {
            !uncertain -> null
            expectedUnclear != null -> debitApprovalNotice(
                expired = false,
                outcome = cancelOutcome,
                done = done,
                total = total,
                refusalMessage = message,
            )
            else -> debitApprovalNotice(expired = true, outcome = cancelOutcome, done = done, total = total)
        }
        if (vault != null && accountId != null) beginCollectionReconciliation(accountId)
        closeTransfer()
        debitRun = null
        activeTransferKind = ActiveTransferKind.Single
        if (done > 0 || uncertain) builtCollection = null
        _state.update {
            it.copy(
                transferBusy = false, transferChallenge = null, transferPayee = null,
                transferCancelNotice = null,
                debitProgress = null,
                // An expired approval or a refusal that may have been accepted must not reopen
                // the form with the same files; clear the draft so a rebuild starts from mandates.
                // Only a confirmed `Cancelled` means nothing was sent.
                collectionOpen = !uncertain && done == 0,
                collectionFiles = if (!uncertain && done == 0) it.collectionFiles else emptyList(),
                collectionDue = if (!uncertain && done == 0) it.collectionDue else null,
                collectionLines = if (uncertain) null else it.collectionLines,
                collectionDraftDue = if (uncertain) null else it.collectionDraftDue,
                collectionError = when {
                    nothingSent && done == 0 -> "Die Freigabe des Einzugs ist abgelaufen; es wurde nichts gesendet."
                    uncertain -> notice
                    done == 0 -> message
                    else -> null
                },
                transferDone = when {
                    uncertain -> notice
                    done > 0 -> {
                        val unsent = total - done
                        val unsentText = when {
                            unsent == 1 -> "Die letzte Datei wurde nicht gesendet."
                            unsent > 1 -> "Die übrigen $unsent Dateien wurden nicht gesendet."
                            else -> ""
                        }
                        "$done von $total Dateien wurden bereits eingereicht. $unsentText Grund: $message"
                    }
                    else -> null
                },
                transferDoneSeq = it.transferDoneSeq + (if (uncertain) 1 else 0),
                transferDoneKind = null,
            )
        }
        // Always reload: the core also sets `unclear_due` on some rejections, even when done == 0,
        // so the mandates must not be preselected again on the next open (fzwo review #4080).
        // If saving the marker or reloading failed, lock the account like `debitOutcomeUnknown`.
        reloadDebitMandates(
            vault,
            accountId,
            saveWarning = runSaveFailed || (expired && cancelOutcome == null) ||
                debitMarkerSaveFailed(message, cancelOutcomeReason(cancelOutcome)),
            expectedUnclear = expectedUnclear,
        )
    }

    /**
     * Cancellation of a submitted collection was not confirmed by the bank (or the bank already
     * accepted it). Retire the run, drop the files, show a debit-specific notice and reload the
     * mandates so `unclearDue` / `lastCollected` is shown instead of re-offering the same files.
     */
    private suspend fun debitApprovalUnclear(
        outcome: TransferCancel,
        vault: OwnVault?,
        generation: Int,
    ) {
        if (generation != transferGeneration || cleared || vault == null || ownVault !== vault ||
            _state.value.vaultState != VaultState.Own
        ) return
        // Capture before ++transferGeneration / closeTransfer(), which retire the run and clear
        // its progress (Kodus review: AppViewModel.kt:6532).
        val progress = _state.value.debitProgress
        val done = progress?.done ?: 0
        val total = progress?.total ?: 0
        val accountId = debitRun?.accountId?.toString() ?: _state.value.collectionAccountId
        // Capture before closeTransfer() clears the run (#4098 review).
        val runSaveFailed = debitRun?.saveFailed == true
        if (accountId != null) beginCollectionReconciliation(accountId)
        ++transferGeneration
        closeTransfer()
        debitRun = null
        activeTransferKind = ActiveTransferKind.Single
        builtCollection = null
        val notice = debitApprovalNotice(expired = false, outcome = outcome, done = done, total = total)
        _state.update {
            it.copy(
                transferBusy = false, transferChallenge = null, transferPayee = null,
                transferCancelNotice = null,
                debitProgress = null,
                collectionOpen = false,
                collectionFiles = emptyList(),
                collectionDue = null,
                collectionLines = null,
                collectionDraftDue = null,
                collectionError = notice,
                transferDone = notice,
                transferDoneSeq = it.transferDoneSeq + 1,
                transferDoneKind = null,
            )
        }
        reloadDebitMandates(
            vault,
            accountId,
            saveWarning = runSaveFailed || debitMarkerSaveFailed(cancelOutcomeReason(outcome)),
        )
    }

    /**
     * Reloads the mandates after an uncertain debit. If the core could not save its `unclear_due`
     * marker or the reload failed, the visible list may still preselect the mandates: lock the
     * account like [debitOutcomeUnknown] and add its warning until the user confirms checking.
     */
    private suspend fun reloadDebitMandates(
        vault: OwnVault,
        accountId: String?,
        saveWarning: Boolean = false,
        expectedUnclear: Pair<LocalDate, Set<Long>>? = null,
    ) {
        var completed = false
        try {
            // A completed reload must store the fresh snapshot (or its fallback lock) even when
            // privacy mode retires the payment driver while the reload waits for the write lock.
            // Cancellation before this block starts still leaves the reconciliation guard in place.
            withContext(NonCancellable) {
                reloadDebitMandatesInner(vault, accountId, saveWarning, expectedUnclear)
                completed = true
            }
        } finally {
            if (completed) endCollectionReconciliation(vault, accountId)
        }
    }

    private suspend fun reloadDebitMandatesInner(
        vault: OwnVault,
        accountId: String?,
        saveWarning: Boolean = false,
        expectedUnclear: Pair<LocalDate, Set<Long>>? = null,
    ) {
        val outcome = runWrite("Lastschriften laden", vault) { }
        val reloadFailed = outcome == WriteOutcome.Failed || outcome == WriteOutcome.WrittenStaleSnapshot
        if (accountId == null) return
        // A stale reload from a replaced vault must neither read the new vault's snapshot
        // nor write the old account lock into the new vault's state (#4098 review). Holding
        // `recipientLock` across the ownership check and `_state.update` keeps an adoption
        // from intervening in between. Sheet invalidation (collectionGen) must not drop the
        // account safeguard: reopening the sheet while the reload runs still locks the account.
        var locked = false
        synchronized(recipientLock) {
            // Also behind the demo: the lock survives the visit, and nothing else would set it later.
            if (!isCurrent(vault)) return
            val markerLost = expectedUnclear != null && ownSnapshot?.let {
                debitUnclearMarkerMissing(it, expectedUnclear.first, expectedUnclear.second)
            } == true
            if (saveWarning || reloadFailed || markerLost) {
                locked = true
                if (accountId !in _state.value.collectionUncertainAccountIds) noteUncertainLock(accountId)
                _state.update {
                    it.copy(
                        collectionUncertainAccountIds = it.collectionUncertainAccountIds + accountId,
                        // Keep the account lock independent of the sheet, but only warn the
                        // sheet that is actually showing this account (#4098 review).
                        collectionError = if (it.collectionAccountId == accountId) {
                            val shown = it.collectionError?.takeIf { text -> text != collectionReconcilingMessage() }
                            listOfNotNull(shown, collectionUncertainMessage()).joinToString(" ")
                        } else it.collectionError,
                    )
                }
            }
        }
        // Survive a process restart: the in-memory lock alone is gone if Android kills the app
        // before the core could store `unclear_due` (hacktron GCI-FD-8 on #4098).
        if (locked) updatePersistedUncertain(vault, accountId, add = true)
    }

    /**
     * On a refusal that may have been executed the core only logs a failed `unclear_due` save. It
     * saves the whole file or nothing: one unmarked mandate is enough, others may be marked from before.
     */
    private fun debitUnclearMarkerMissing(
        snapshot: VaultSnapshot,
        due: LocalDate,
        mandateIds: Set<Long>,
    ): Boolean {
        if (due < LocalDate.now() || mandateIds.isEmpty()) return false
        val affected = snapshot.mandates.filter { it.id.toLongOrNull() in mandateIds }
        return affected.any {
            it.unclearDue != due && due !in it.unclearDues &&
                (it.lastCollected == null || it.lastCollected < due)
        }
    }

    private fun cancelOutcomeReason(outcome: TransferCancel?): String? = when (outcome) {
        is TransferCancel.Pending -> outcome.reason
        is TransferCancel.Unknown -> outcome.reason
        is TransferCancel.Failed -> outcome.reason
        else -> null
    }

    /** The core appends this warning when `record_unclear_debit` failed (#4080 review point 4). */
    private fun debitMarkerSaveFailed(vararg reasons: String?): Boolean =
        reasons.any { it?.contains("konnte sich diesen Einzug nicht merken") == true }

    /** Confirmed cancellation of the file in flight. Files already accepted stay recorded. */
    private suspend fun abortDebitRun(vault: OwnVault?, generation: Int) {
        // Same stale-completion guard as [failDebitRun]: a lock/vault switch retires the run and
        // must not be overwritten by this late answer.
        if (generation != transferGeneration || cleared || vault == null || ownVault !== vault ||
            _state.value.vaultState != VaultState.Own
        ) return
        // A confirmed cancellation retires this run: bump the generation so an in-flight
        // startNextDebitGroup/finishDebitGroup cannot open a new bank session afterwards.
        ++transferGeneration
        val progress = _state.value.debitProgress
        val done = progress?.done ?: 0
        val total = progress?.total ?: 0
        val accountId = debitRun?.accountId?.toString() ?: _state.value.collectionAccountId
        // Capture before closeTransfer() clears the run (#4098 review).
        val runSaveFailed = debitRun?.saveFailed == true
        if (done > 0 && accountId != null) beginCollectionReconciliation(accountId)
        closeTransfer()
        debitRun = null
        activeTransferKind = ActiveTransferKind.Single
        _state.update {
            it.copy(
                transferBusy = false, transferChallenge = null, transferPayee = null,
                transferCancelNotice = null,
                debitProgress = null,
                collectionOpen = done == 0,
                collectionFiles = if (done == 0) it.collectionFiles else emptyList(),
                collectionDue = if (done == 0) it.collectionDue else null,
                collectionError = if (done == 0) {
                    if (it.privacyMode) "Im Datenschutzmodus lassen sich keine Lastschriften einreichen."
                    else "Einzug abgebrochen — es wurde nichts gesendet."
                } else null,
                transferDone = if (done > 0) {
                    "Lastschriften teilweise eingereicht ($done von $total) — die weiteren Dateien wurden nicht gesendet."
                } else null,
                transferDoneKind = null,
            )
        }
        if (done > 0) reloadDebitMandates(vault, accountId, saveWarning = runSaveFailed)
    }

    private suspend fun debitOutcomeUnknown(reason: String, endToEndId: String, vault: OwnVault?) {
        val accountId = debitRun?.accountId?.toString() ?: _state.value.collectionAccountId
        closeTransfer()
        debitRun = null
        activeTransferKind = ActiveTransferKind.Single
        synchronized(recipientLock) {
            if (accountId != null) noteUncertainLock(accountId)
            _state.update {
                val progress = it.debitProgress
            val done = progress?.done ?: 0
            val total = progress?.total ?: 0
            val partial = done > 0
            it.copy(
                transferBusy = false, transferChallenge = null, transferPayee = null,
                transferCancelNotice = null,
                debitProgress = null, collectionOpen = true, collectionFiles = emptyList(),
                collectionDue = null,
                // A rebuild of retained lines would fall back to `CollectionSheet`'s default
                // lines; remember the affected account until the user confirms checking it.
                collectionLines = null,
                collectionDraftDue = null,
                collectionUncertainAccountIds = if (accountId != null) {
                    it.collectionUncertainAccountIds + accountId
                } else {
                    it.collectionUncertainAccountIds
                },
                collectionError = if (partial) {
                    "Die ersten $done von $total Dateien wurden bereits eingereicht. Ob die Bank die " +
                        "nächste Datei angenommen hat, ist unklar. Bitte erst im Online-Banking prüfen " +
                        "und die weiteren Einzüge nicht erneut einreichen, bevor das geklärt ist. $reason"
                } else {
                    "Ob die Bank den Einzug angenommen hat, ist unklar. Bitte erst im " +
                        "Online-Banking prüfen und die Einzüge nicht erneut einreichen, bevor das geklärt ist. $reason"
                },
            )
            }
        }
        // Also when privacy mode retires the payment driver meanwhile, as in [reloadDebitMandates].
        if (vault != null) withContext(NonCancellable) {
            if (accountId != null) updatePersistedUncertain(vault, accountId, add = true)
            runWrite("Lastschriften laden", vault) { }
        }
    }

    /** Marks the built files' mandates as collected after an external submission (`mark_files_collected`). */
    fun markCollectedFiles(dueDate: String) {
        val vault = ownVault
        val files = _state.value.collectionFiles
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(collectionError = "Mandate lassen sich nur im eigenen Tresor markieren.") }
            return
        }
        if (_state.value.privacyMode) {
            _state.update { it.copy(collectionError = "Im Datenschutzmodus lassen sich keine Mandate markieren.") }
            return
        }
        if (files.isEmpty()) {
            _state.update { it.copy(collectionError = "Bitte zuerst die Dateien erzeugen.") }
            return
        }
        if (_state.value.transferBusy || debitRun != null || _state.value.collectionBusy) return
        val gen = synchronized(recipientLock) {
            _state.update { it.copy(collectionBusy = true, collectionError = null) }
            collectionGen
        }
        lastWrite = viewModelScope.launch {
            val outcome = runWrite("Mandate markieren", vault, blockInPrivacy = true) {
                it.markFilesCollected(files, dueDate)
            }
            synchronized(recipientLock) {
                if (gen != collectionGen) return@launch
                when (outcome) {
                    WriteOutcome.Written -> {
                        builtCollection = null
                        _state.update {
                            it.copy(
                                collectionBusy = false, collectionOpen = false, collectionAccountId = null,
                                collectionFiles = emptyList(), collectionDue = null, creditorId = null,
                                collectionError = null, collectionLines = null, collectionDraftDue = null,
                                notice = "Mandate als eingezogen markiert",
                            )
                        }
                    }
                    WriteOutcome.WrittenStaleSnapshot -> {
                        builtCollection = null
                        _state.update {
                            it.copy(
                                collectionBusy = false, collectionFiles = emptyList(), collectionDue = null,
                                collectionError = it.error ?: "Gespeichert, aber die Liste ist veraltet.",
                            )
                        }
                    }
                    WriteOutcome.Failed -> _state.update {
                        it.copy(collectionBusy = false, collectionError = it.error ?: "Markieren fehlgeschlagen.")
                    }
                    WriteOutcome.Dropped -> _state.update { it.copy(collectionBusy = false) }
                }
            }
        }
    }

    /**
     * The note comes from the sheet's field, which saves when it is left (`NoteField`, like the
     * Apple client). It therefore goes straight to the core — no debounce, so nothing typed can be
     * lost by a lock inside a pause.
     */
    fun setNote(bookingId: String, note: String) = writeThrough(
        "Notiz speichern",
        local = { d -> d.copy(bookings = d.bookings.map { if (it.id == bookingId) it.copy(note = note) else it }) },
    ) { v -> v.updateTransactionNote(coreId(bookingId), note) }

    /**
     * 4.5a, iOS `updateText` (AppModel+Editing.swift): Gegenpartei und Verwendungszweck gehen an
     * den Kern (`update_transaction_text`). Der Buchungstext ist nicht editierbar — er bleibt nur
     * als zusätzliche lesende Zeile stehen. Kein optimistischer Wert: der Reload zeigt den Kern.
     */
    fun updateTransactionText(bookingId: String, counterparty: String, purpose: String) = writeThrough(
        "Buchungstext speichern",
        local = { d ->
            d.copy(
                bookings = d.bookings.map {
                    if (it.id == bookingId) it.copy(counterparty = counterparty, purpose = purpose) else it
                },
            )
        },
    ) { v -> v.updateTransactionText(coreId(bookingId), counterparty, purpose) }

    /**
     * Die Teile einer Buchung gehen an den Kern (`set_transaction_splits`, #1430), nicht mehr nur in
     * den Speicherabzug — der nächste Kern-Schreibzugriff hat sie vorher überschrieben. Die Beträge
     * prüft der Kern; die vorhandene Identität eines Teils (`uuid`) geht mit, damit Verknüpfungen
     * (z. B. Erstattungen) erhalten bleiben.
     */
    fun setSplits(bookingId: String, splits: List<SplitPart>) = writeThrough(
        "Splits speichern",
        local = { d -> d.copy(bookings = d.bookings.map { if (it.id == bookingId) it.copy(splits = splits) else it }) },
    ) { v ->
        v.setTransactionSplits(
            bookingId = coreId(bookingId),
            splits = splits.map {
                CoreSplitInput(
                    uuid = it.uuid.takeIf(String::isNotEmpty),
                    categoryId = it.categoryId?.let(::coreId),
                    amountCents = it.amountCents,
                    note = it.note,
                )
            },
        )
    }

    fun addTag(name: String, colorHex: Long = 0xFF1976D2) {
        if (name.isBlank()) return
        writeThrough(
            "Tag anlegen",
            local = { it.copy(tags = it.tags + Tag("t_${System.nanoTime()}", name.trim(), colorHex)) },
        ) { v -> v.createTag(name.trim(), VaultSnapshotMapper.hex(colorHex)) }
    }

    /** #3443/#1431 4.6: umbenennen geht über den Kern, nicht nur über den Speicherabzug. */
    fun renameTag(tagId: String, name: String) {
        val clean = name.trim()
        if (clean.isEmpty()) return
        writeThrough(
            "Tag umbenennen",
            local = { d -> d.copy(tags = d.tags.map { if (it.id == tagId) it.copy(name = clean) else it }) },
        ) { v -> v.renameTag(coreId(tagId), clean) }
    }

    /** Der Quelltag verschwindet; Buchungen und Regeln tragen danach nur noch den Zieltag. */
    fun mergeTagInto(sourceId: String, targetId: String) {
        if (sourceId == targetId) return
        writeThrough(
            "Tags zusammenführen",
            local = { d ->
                d.copy(
                    tags = d.tags.filterNot { it.id == sourceId },
                    bookings = d.bookings.map { b ->
                        if (sourceId in b.tagIds) b.copy(tagIds = (b.tagIds - sourceId + targetId).toSet()) else b
                    },
                    rules = d.rules.map { r ->
                        if (sourceId in r.tagIds) r.copy(tagIds = (r.tagIds - sourceId + targetId).toSet()) else r
                    },
                )
            },
        ) { v -> v.mergeTagInto(coreId(sourceId), coreId(targetId)) }
    }

    fun setTagColor(tagId: String, colorHex: Long) = writeThrough(
        "Tag-Farbe speichern",
        local = { d -> d.copy(tags = d.tags.map { if (it.id == tagId) it.copy(colorHex = colorHex) else it }) },
    ) { v -> v.setTagColor(coreId(tagId), VaultSnapshotMapper.hex(colorHex)) }

    fun deleteTag(tagId: String) = writeThrough(
        "Tag löschen",
        local = { d ->
            d.copy(
                tags = d.tags.filterNot { it.id == tagId },
                bookings = d.bookings.map { it.copy(tagIds = it.tagIds - tagId) },
                rules = d.rules.map { it.copy(tagIds = it.tagIds - tagId) },
            )
        },
    ) { v -> v.deleteTag(coreId(tagId)) }

    /**
     * 4.6a: die vollständige Tag-Reihenfolge in einem Kernaufruf (`reorder_tags`). Wie in iOS
     * (`applyTagOrder`) schreibt eine unveränderte Reihenfolge nichts. Der sichtbare Stand kommt
     * danach aus dem Kern-Rücklesen, nicht aus einem optimistischen Wert.
     */
    fun reorderTags(ids: List<String>) {
        if (ids == _state.value.data.tags.map { it.id }) return
        writeThrough("Tag-Reihenfolge speichern", local = { it.reorderTagsLocal(ids) }) { v ->
            v.reorderTags(ids.map(::coreId))
        }
    }

    fun addCategory(name: String, colorHex: Long = 0xFF607D8B, parentId: String? = null) {
        if (name.isBlank()) return
        writeThrough(
            "Kategorie anlegen",
            local = {
                it.copy(categories = it.categories + Category("c_${System.nanoTime()}", name.trim(), parentId, colorHex))
            },
        ) { v ->
            // The Android card draws no SF symbol; the core stores its own default for an empty one.
            v.createCategory(name.trim(), parentId?.let(::coreId), "", VaultSnapshotMapper.hex(colorHex))
        }
    }

    /**
     * Die Einträge der Rollenauswahl dieser Kategorie, so wie der Kern sie beschriftet (#931).
     * `null` heißt: kein Kern-Handle (Demo) — die Beschriftungen in Kotlin nachzubauen wäre eine
     * zweite Wahrheit, und schreiben ließe sich dort ohnehin nichts.
     */
    fun categoryRoleChoices(category: Category): List<CategoryRoleChoice>? {
        val vault = ownVault ?: return null
        if (_state.value.vaultState != VaultState.Own) return null
        return try {
            vault.categoryRoleChoices(category.role, category.inheritedRole, category.parentId != null)
        } catch (e: Exception) {
            _state.update { it.copy(error = errorText("Rollen lesen", e)) }
            null
        }
    }

    /**
     * Setzt die Rolle einer Kategorie; danach kommen Kategorien und Zahlen aus dem Kern neu (#931).
     *
     * Dieselbe Wahl erneut zu schicken schreibt nichts: `set_category_role` stempelt `role_ms`, und
     * eine nie gewählte Rolle gilt danach als gewählt — Importe und Updates fassen die Kategorie
     * dann nicht mehr an (ADR 0003). Verglichen wird gegen den gespeicherten Wert, nicht gegen den
     * gezeichneten.
     */
    fun setCategoryRole(categoryId: String, role: CategoryRole?) = writeThrough(
        "Rolle speichern",
        local = { d ->
            d.copy(categories = d.categories.map { if (it.id == categoryId) it.copy(role = role) else it })
        },
    ) { v ->
        if (storedRole(categoryId) != role) v.setCategoryRole(coreId(categoryId), role)
    }

    /** Die Rolle, die der Tresor führt — nicht die, die gerade gezeichnet ist. */
    private fun storedRole(categoryId: String): CategoryRole? =
        _state.value.data.categories.firstOrNull { it.id == categoryId }?.role

    fun deleteCategory(categoryId: String) = writeThrough(
        "Kategorie löschen",
        local = { d ->
            d.copy(
                categories = d.categories.filterNot { it.id == categoryId }
                    .map { if (it.parentId == categoryId) it.copy(parentId = null) else it },
                bookings = d.bookings.map { if (it.categoryId == categoryId) it.copy(categoryId = null) else it },
                rules = d.rules.filterNot { it.categoryId == categoryId },
            )
        },
    ) { v -> v.deleteCategory(coreId(categoryId)) }

    /**
     * 4.6a: tauscht nur innerhalb der Geschwister (`reorder_categories` mit dem unveränderten
     * `parentId`). Wie in iOS (`shiftCategory`) wird die vollständige Geschwisterliste in einem
     * Kernaufruf geschrieben; eine Liste, die nicht genau die aktuellen Geschwister sind, wird
     * verworfen, damit eine Kategorie nie die übergeordnete wechselt.
     */
    fun reorderCategories(parentId: String?, ids: List<String>) {
        val siblings = _state.value.data.categories.filter { it.parentId == parentId }.map { it.id }
        if (ids.size != siblings.size || ids.toSet() != siblings.toSet()) return
        if (ids == siblings) return
        writeThrough("Kategorie-Reihenfolge speichern", local = { it.reorderCategoriesLocal(parentId, ids) }) { v ->
            v.reorderCategories(parentId?.let(::coreId), ids.map(::coreId))
        }
    }

    /**
     * 4.3: die Gruppe mit diesem Namen unter denselben Geschwistern (Groß/Klein egal), wie iOS
     * `userGroup(named:siblingOf:)`. Gruppen in anderen Eltern dürfen gleich heißen (#2627).
     */
    fun userGroupSiblingNamed(group: UserGroup, name: String): UserGroup? {
        if (group.isUngrouped) return null
        val key = name.trim().lowercase()
        if (key.isEmpty()) return null
        return _state.value.data.userGroups.firstOrNull {
            !it.isUngrouped && it.uuid != group.uuid && it.parentUuid == group.parentUuid &&
                it.name.trim().lowercase() == key
        }
    }

    /**
     * 4.3: benennt eine Gruppe um. Gibt es unter denselben Geschwistern schon eine Gruppe mit
     * diesem Namen, wird nichts geschrieben und der Merge-Partner zurückgegeben (iOS
     * `renameUserGroup`); die Oberfläche fragt dann nach dem Zusammenführen.
     */
    fun renameUserGroup(group: UserGroup, name: String): UserGroup? {
        if (group.isUngrouped) return null
        val current = _state.value.data.userGroups.firstOrNull { it.uuid == group.uuid } ?: group
        val clean = name.trim()
        if (clean.isEmpty()) return null
        userGroupSiblingNamed(current, clean)?.let { return it }
        if (clean == current.name) return null
        writeThrough("Gruppe umbenennen", local = { it }) { v ->
            v.updateUserGroup(current.uuid, clean, current.sfSymbol, current.includeInTotal)
        }
        return null
    }

    /**
     * 4.3: legt eine Gruppe (oder Untergruppe in [parentUuid]) an; [movingAccountId] zieht ein
     * Konto gleich mit hinein, wie iOS `createUserGroup(name:moving:parent:)`.
     */
    fun createUserGroup(
        name: String,
        sfSymbol: String = "folder",
        parentUuid: String? = null,
        movingAccountId: String? = null,
    ) {
        val clean = name.trim()
        if (clean.isEmpty()) return
        val parent = parentUuid?.takeIf { it.isNotEmpty() }
        val symbol = sfSymbol.ifBlank { "folder" }
        writeThrough("Gruppe anlegen", local = { it }) { v ->
            val uuid = v.createUserGroupIn(clean, symbol, parent)
            if (movingAccountId != null) v.moveAccountToGroup(coreId(movingAccountId), uuid, null)
        }
    }

    /**
     * 4.3: Name, Symbol und Gesamtsummen-Schalter in einem Kernaufruf (`update_user_group`).
     * Nur echte Änderungen gehen an den Kern — ein unveränderter Wert schreibt nichts.
     */
    fun updateUserGroup(
        group: UserGroup,
        name: String? = null,
        sfSymbol: String? = null,
        includeInTotal: Boolean? = null,
    ) {
        val current = _state.value.data.userGroups.firstOrNull { it.uuid == group.uuid } ?: group
        if (current.isUngrouped) return
        val newName = name?.trim()?.takeIf { it.isNotEmpty() } ?: current.name
        val newSymbol = sfSymbol?.takeIf { it.isNotBlank() } ?: current.sfSymbol
        val newTotal = includeInTotal ?: current.includeInTotal
        if (newName == current.name && newSymbol == current.sfSymbol && newTotal == current.includeInTotal) return
        writeThrough("Gruppe speichern", local = { it }) { v ->
            v.updateUserGroup(current.uuid, newName, newSymbol, newTotal)
        }
    }

    /** 4.3: elterliche Gruppe setzen; nur bei echter Änderung (`set_user_group_parent`). */
    fun setUserGroupParent(group: UserGroup, parentUuid: String?) {
        val current = _state.value.data.userGroups.firstOrNull { it.uuid == group.uuid } ?: group
        if (current.isUngrouped) return
        val parent = parentUuid?.takeIf { it.isNotEmpty() }
        if (parent == current.parentUuid) return
        writeThrough("Gruppe verschieben", local = { it }) { v ->
            v.setUserGroupParent(current.uuid, parent)
        }
    }

    /** 4.3: Farbe einer Gruppe (`#RRGGBB`, `null` = keine); nur bei echter Änderung. */
    fun setUserGroupColor(group: UserGroup, colorHex: String?) {
        val current = _state.value.data.userGroups.firstOrNull { it.uuid == group.uuid } ?: group
        if (current.isUngrouped) return
        val next = colorHex?.trim()?.takeIf { it.isNotEmpty() }?.uppercase()
        val old = current.colorHex.trim().takeIf { it.isNotEmpty() }?.uppercase()
        if (next == old) return
        writeThrough("Gruppenfarbe speichern", local = { it }) { v ->
            v.setUserGroupColor(current.uuid, next)
        }
    }

    /** 4.3: Gruppe löschen (`delete_user_group`); Konten und Untergruppen bleiben erhalten. */
    fun deleteUserGroup(group: UserGroup) {
        if (group.isUngrouped) return
        writeThrough("Gruppe löschen", local = { it }) { v ->
            v.deleteUserGroup(group.uuid)
        }
    }

    /** 4.3: zwei Gruppen zusammenführen (`merge_user_groups`); [from] verschwindet. */
    fun mergeUserGroups(from: UserGroup, into: UserGroup) {
        if (from.isUngrouped || into.isUngrouped || from.uuid == into.uuid) return
        writeThrough("Gruppen zusammenführen", local = { it }) { v ->
            v.mergeUserGroups(from.uuid, into.uuid)
        }
    }

    /** 4.3: Konto in eine Gruppe (oder `null` = „Ohne Gruppe“) verschieben, ans Ende. */
    fun moveAccountToGroup(accountId: String, groupUuid: String?) {
        val target = groupUuid?.takeIf { it.isNotEmpty() }
        writeThrough("Konto verschieben", local = { it.moveAccountToGroupLocal(accountId, target) }) { v ->
            v.moveAccountToGroup(coreId(accountId), target, null)
        }
    }

    /** 4.3: Reihenfolge der Gruppen (`reorder_user_groups`); unverändert schreibt nichts. */
    fun reorderUserGroups(uuids: List<String>) {
        val current = _state.value.data.userGroups.filterNot { it.isUngrouped }.map { it.uuid }
        val next = uuids.filter { it.isNotEmpty() }
        if (next == current) return
        writeThrough("Gruppenreihenfolge speichern", local = { it.reorderUserGroupsLocal(next) }) { v ->
            v.reorderUserGroups(next)
        }
    }

    /**
     * 4.3: Reihenfolge der Konten in einer Gruppe (`reorder_accounts_in_group`). [groupUuid] `null`
     * oder leer heißt „Ohne Gruppe“; unverändert schreibt nichts.
     */
    fun reorderAccountsInGroup(groupUuid: String?, accountIds: List<String>) {
        val target = groupUuid?.takeIf { it.isNotEmpty() }
        val group = _state.value.data.userGroups.firstOrNull {
            if (target == null) it.isUngrouped else it.uuid == target
        }
        val current = group?.accountIds
        if (current != null && accountIds == current) return
        writeThrough("Kontoreihenfolge speichern", local = { it.reorderAccountsInGroupLocal(target, accountIds) }) { v ->
            v.reorderAccountsInGroup(target, accountIds.map(::coreId))
        }
    }

    /**
     * Saves a rule through the core and applies it — the two steps the Apple client takes in
     * `saveRule` (`AppModel+Editing.swift`): `save_rule`, then `apply_rule` with the id the core
     * returned, then one reload. A new rule ("0") gets the next free priority (highest + 10); an
     * edited one keeps the priority the vault stored, otherwise it would move to the back of the
     * evaluation order.
     *
     * The core commits the save on its own, so a failing apply must not hide the rule: the reload
     * still runs and the message says what did not happen (#2309 review).
     */
    fun saveRule(rule: Rule) {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            val draft = withNextPriorityIfNew(rule)
            editData { d ->
                // Demo: no core, so the draft gets a local id and stays in memory as before.
                val stored = if (draft.id == "0") draft.copy(id = "r_${System.nanoTime()}") else draft
                d.copy(rules = upsert(d.rules, stored))
            }
            return
        }
        lastWrite = viewModelScope.launch {
            var savedId: Long? = null
            var applyFailure: Throwable? = null
            runWrite("Regel speichern", vault) { v ->
                // The priority is allocated inside the write lock (#2311 review): two queued new rules
                // would otherwise read the same maximum and both end up on `max + 10`.
                val id = v.saveRule(VaultSnapshotMapper.coreRule(withNextPriorityIfNew(rule)))
                savedId = id
                applyFailure = applyQuietly(v, id, onlyUncategorized = false)
            }
            // "Speichern" closes the editor before this finishes, so the id has nobody to go to —
            // handing it on would make the next editor edit this rule. Only a failed apply is said.
            if (savedId != null && isCurrent(vault)) reportApplyFailure(applyFailure)
        }
    }

    fun deleteRule(ruleId: String) = writeThrough(
        "Regel löschen",
        local = { d -> d.copy(rules = d.rules.filterNot { it.id == ruleId }) },
    ) { v -> v.deleteRule(coreId(ruleId)) }

    /**
     * Applies every enabled rule to the whole vault (core: `apply_rules`), then reloads. The core
     * has no account scope here, so this really is every account.
     */
    fun applyRules() {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(error = "Regeln anwenden braucht den eigenen Tresor") }
            return
        }
        queueWrite("Regeln anwenden") { v -> v.applyRules(false) }
    }

    /**
     * Saves the draft and applies it to uncategorised bookings only — the editor's own button
     * (core: `apply_rule`, `only_uncategorized = true`). Saving first is what gives an unsaved
     * draft the id the core applies; that id goes back to the editor through
     * [AppUiState.ruleSavedId], so a second apply edits the same rule (#2309 review).
     */
    fun applyRuleToUncategorized(rule: Rule) {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(error = "Regeln anwenden braucht den eigenen Tresor") }
            return
        }
        val session = ruleEditorSession
        // A new attempt starts from nothing (#2311 review): the count of the previous one must not
        // stand next to the error of this one.
        _state.update { it.copy(ruleApplied = null, ruleSkipped = null) }
        lastWrite = viewModelScope.launch {
            var savedId: Long? = null
            var changed = 0
            var skipped: String? = null
            var applyFailure: Throwable? = null
            val outcome = runWrite("Regel anwenden", vault) { v ->
                // Priority inside the write lock (#2311 review): two queued drafts would otherwise
                // both read the same maximum.
                val id = v.saveRule(VaultSnapshotMapper.coreRule(withNextPriorityIfNew(rule)))
                savedId = id
                applyFailure = try {
                    changed = v.applyRule(id, onlyUncategorized = true)
                    // Nothing changed although the rule matches: say why (#2376). A failed question
                    // leaves the plain count.
                    if (changed == 0) {
                        skipped = try {
                            ruleSkipSummary(v.ruleSkippedMatches(id, onlyUncategorized = true))
                        } catch (e: kotlinx.coroutines.CancellationException) {
                            throw e
                        } catch (e: Exception) {
                            null
                        }
                    }
                    null
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    e
                }
            }
            // The core committed the save even when the reload behind it failed: the editor still
            // needs the id, or the next apply would create the rule a second time (#2311 review).
            val id = savedId
            if (id == null || !isCurrent(vault) || outcome == WriteOutcome.Dropped) return@launch
            reportApplyFailure(applyFailure)
            // The editor was closed meanwhile: the next one must not adopt this rule.
            if (session != ruleEditorSession) return@launch
            _state.update { it.copy(ruleSavedId = id.toString()) }
            // The count is the core's answer to the apply, so a stale snapshot does not spoil it —
            // only a failed write or a failed apply leaves it empty.
            if (outcome != WriteOutcome.Failed && applyFailure == null) {
                _state.update { it.copy(ruleApplied = changed, ruleSkipped = skipped) }
            }
        }
    }

    /**
     * The draft's matches as the core sees them. There is no matching in Kotlin any more: a second
     * engine would slowly disagree with the vault, and the core can answer exactly (#1880).
     * Keystrokes arrive faster than the core answers, so the previous call is dropped.
     */
    fun previewRule(rule: Rule) {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(rulePreview = emptyList(), rulePreviewLoading = false) }
            return
        }
        previewJob?.cancel()
        _state.update { it.copy(rulePreviewLoading = true, rulePreviewError = null) }
        previewJob = viewModelScope.launch {
            // The native call cannot be interrupted, so a superseded preview still returns here. It
            // must not paint its error over the newer preview or stop its spinner (#2311 review).
            suspend fun stillCurrent(): Boolean = kotlinx.coroutines.currentCoroutineContext().isActive
            // Inside the write lock: a preview must not read the vault while a write is reloading it.
            val rows = withContext(Dispatchers.IO) {
                writeLock.withLock {
                    try {
                        VaultSnapshotMapper.previewRows(vault.previewRule(VaultSnapshotMapper.coreRule(rule), PREVIEW_LIMIT))
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        // A half-typed regex is not an app failure: the editor says why, quietly.
                        if (stillCurrent()) {
                            _state.update {
                                it.copy(rulePreviewError = errorText("Vorschau", e), rulePreviewLoading = false)
                            }
                        }
                        null
                    }
                }
            }
            if (rows == null) return@launch
            if (cleared || ownVault !== vault || !stillCurrent()) return@launch
            _state.update { it.copy(rulePreview = rows, rulePreviewLoading = false, rulePreviewError = null) }
        }
    }

    /** Closing the editor drops its preview, the last apply count and the saved id. */
    fun clearRulePreview() {
        previewJob?.cancel()
        previewJob = null
        ruleEditorSession++
        _state.update {
            it.copy(
                rulePreview = emptyList(),
                rulePreviewLoading = false,
                rulePreviewError = null,
                ruleApplied = null,
                ruleSkipped = null,
                ruleSavedId = null,
            )
        }
    }

    private fun upsert(rules: List<Rule>, rule: Rule): List<Rule> =
        if (rules.any { it.id == rule.id }) rules.map { if (it.id == rule.id) rule else it } else rules + rule

    /** `apply_rule` after a successful save; its failure is reported, not swallowed. */
    private fun applyQuietly(vault: OwnVault, id: Long, onlyUncategorized: Boolean): Throwable? =
        try {
            vault.applyRule(id, onlyUncategorized = onlyUncategorized)
            null
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: Exception) {
            e
        }

    /** The saved rule stays; the message says that only the apply did not happen. */
    private fun reportApplyFailure(applyFailure: Throwable?) {
        applyFailure?.let { e -> _state.update { it.copy(error = errorText("Regel anwenden", e)) } }
    }

    /** Same check as [runWrite]: a lock or a second adoption meanwhile makes the result nobody's. */
    private fun isCurrent(vault: OwnVault) = !cleared && ownVault === vault

    private fun withNextPriorityIfNew(rule: Rule): Rule =
        if (rule.id.isNotBlank() && rule.id != "0") rule
        else rule.copy(id = "0", priority = (_state.value.data.rules.maxOfOrNull { it.priority } ?: 0) + 10)

    /**
     * 3.2b: A real loan is a core account with a Stand; own vaults go through
     * `createManualLoan`/`updateManualLoan`. The demo snapshot keeps its local record.
     */
    fun upsertLoan(loan: ManualLoan, onResult: ((Boolean, String?) -> Unit)? = null) = writeThrough(
        "Darlehen speichern",
        local = { d ->
            val others = d.loans.filterNot { it.accountId == loan.accountId }
            d.copy(loans = others + loan)
        },
        onResult = onResult?.let { callback ->
            { ok ->
                val saved = ok || _state.value.demoActive
                callback(ok, if (saved) null else _state.value.error ?: "Darlehen konnte nicht gespeichert werden.")
            }
        },
    ) { v ->
        val setup = CoreLoanSetup(
            name = loan.name.trim(),
            originalCents = loan.originalCents,
            anchorDate = loan.anchorDate.toString(),
            anchorBalanceCents = loan.anchorBalanceCents,
            interestRatePpm = loan.interestRatePpm,
            matchExpr = loan.matchExpr.trim(),
        )
        val accountId = loan.accountId.toLongOrNull()
        if (accountId != null) v.updateManualLoan(accountId, setup) else v.createManualLoan(setup)
    }

    /** 3.2b: Removing a real loan archives it and then deletes the account, matching iOS. */
    fun deleteLoan(accountId: String) = writeThrough(
        "Darlehen löschen",
        local = { d -> d.copy(loans = d.loans.filterNot { it.accountId == accountId }) },
        reloadOnFailedWrite = true,
    ) { v ->
        val id = accountId.toLongOrNull()
            ?: throw IllegalArgumentException("Darlehen ohne Kern-Konto kann nicht gelöscht werden")
        v.setAccountArchived(id, true)
        v.deleteAccount(id)
    }

    fun upsertAsset(asset: TangibleAsset, onResult: (String?) -> Unit = {}) {
        val existing = asset.id.takeIf { it.isNotBlank() }
            ?.let { id -> _state.value.data.assets.firstOrNull { it.id == id } }
        val local: (VaultSnapshot) -> VaultSnapshot = { d ->
            d.copy(
                assets = if (d.assets.any { it.id == asset.id }) {
                    d.assets.map { if (it.id == asset.id) asset else it }
                } else {
                    d.assets + asset
                },
            )
        }
        writeThrough(
            "Sachwert speichern",
            local,
            reloadOnFailedWrite = true,
            onResult = { ok ->
                val saved = ok || _state.value.demoActive
                onResult(if (saved) null else _state.value.error ?: "Sachwert konnte nicht gespeichert werden.")
            },
        ) { v ->
            val itemId = asset.id.toLongOrNull()
            val quantity = existing?.quantity?.takeIf { it > 0.0 }
                ?: asset.quantity.takeIf { it > 0.0 } ?: 1.0
            validateAssetSetup(asset, quantity)
            var accountId = asset.accountId.toLongOrNull()
            if (itemId == null) {
                accountId = accountId
                    ?: v.listTangibleAccountIds().firstOrNull { id ->
                        // not yet in the list: created just now, and reading it again failed
                        _state.value.data.accounts.none { it.id == id.toString() && it.archived }
                    }
                    ?: v.createTangibleAccount("Sachwerte")
            }
            if (accountId == null) throw IllegalStateException("Sachwert hat kein gültiges Konto.")
            if (existing != null && itemId != null) {
                val newDate = asset.acquiredDate.toString()
                val oldPurchase = existing.acquiredDate.toString()
                if (newDate != oldPurchase) {
                    val overwritesLaterPoint = v.assetItemPointDates(itemId)
                        .any { it > oldPurchase && it <= newDate }
                    if (overwritesLaterPoint) {
                        throw IllegalStateException(
                            "Das neue Erwerbsdatum würde eine spätere Bestands- oder Wertänderung überschreiben. " +
                                "Bitte ein Datum wählen, das davor liegt.",
                        )
                    }
                }
            }
            // The stored purchase-date value is the value of one piece on that date, not today's
            // total: keep it for metadata edits and use setAssetValue(today) for a value change.
            val startValue = existing?.startValueCents
                ?: unitCentsForTotal(asset.valueCents, quantity, "Der Kaufwert")
            // Validate the explicit value change before committing the setup. With a rejected
            // acquisition-date collision the post-save quantity is still currentQuantity.
            val valueUnit = if (existing != null && asset.valueCents != existing.valueCents) {
                val currentQuantity = asset.currentQuantity.takeIf { it > 0.0 }
                    ?: throw IllegalStateException("Für den aktuellen Wert fehlt die Stückzahl.")
                unitCentsForTotal(asset.valueCents, currentQuantity, "Der aktuelle Wert")
            } else null
            val savedId = v.saveAssetItem(
                asset.copy(
                    id = itemId?.toString() ?: "",
                    accountId = accountId.toString(),
                    quantity = quantity,
                    startValueCents = startValue,
                ),
            )
            if (valueUnit != null) {
                v.setAssetValue(savedId, LocalDate.now().toString(), valueUnit)
            }
        }
    }

    /** Mirrors the core's manual-asset validation before creating a missing tangible account. */
    private fun validateAssetSetup(asset: TangibleAsset, quantity: Double) {
        val name = asset.name.trim()
        if (name.isEmpty()) throw IllegalArgumentException("Bitte einen Namen angeben.")
        if (name.codePointCount(0, name.length) > 100) {
            throw IllegalArgumentException("Der Name ist zu lang (höchstens 100 Zeichen).")
        }
        if (asset.acquiredDate.isAfter(LocalDate.now())) {
            throw IllegalArgumentException("Das Datum darf nicht in der Zukunft liegen.")
        }
        if (!(quantity.isFinite() && quantity > 0.0)) {
            throw IllegalArgumentException("Die Anzahl muss größer als 0 sein.")
        }
        if (asset.valueCents < 0) throw IllegalArgumentException("Der Wert darf nicht negativ sein.")
    }

    /** Per-piece integer cents for a total; reject totals the core cannot reconstruct exactly. */
    private fun unitCentsForTotal(totalCents: Long, quantity: Double, label: String): Long {
        if (!(quantity.isFinite() && quantity > 0.0)) {
            throw IllegalArgumentException("$label braucht eine Stückzahl größer 0.")
        }
        val unit = (totalCents / quantity).roundToLong()
        if ((unit * quantity).roundToLong() != totalCents) {
            throw IllegalArgumentException(
                "$label lässt sich bei dieser Stückzahl nicht centgenau abbilden. " +
                    "Bitte Stückzahl oder Wert anpassen.",
            )
        }
        return unit
    }

    fun deleteAsset(id: String) {
        val local: (VaultSnapshot) -> VaultSnapshot = { d ->
            d.copy(assets = d.assets.filterNot { it.id == id })
        }
        val itemId = id.toLongOrNull()
        if (itemId == null) {
            editData(local)
            return
        }
        writeThrough("Sachwert löschen", local) { v -> v.deleteAssetItem(itemId) }
    }

    // ---- Settings ----

    fun setLanguage(lang: String) {
        _state.update { it.copy(language = LanguageChoice.normalize(lang)) }
        publishAnnouncements()
    }

    // ---- Projekt-Mitteilungen (Block 4.8, docs/announcements.md) ----

    /** Lädt den gespeicherten (bereits geprüften) Stand und holt höchstens alle 6 Stunden neu. */
    private fun startAnnouncements() {
        val center = announcementCenter ?: return
        center.onLoaded { if (!cleared) publishAnnouncements() }
        if (!center.enabled) return
        announcementsLoad = launchAnnouncementsRefresh(center)
    }

    /**
     * A blocking `center.refresh()` cannot be interrupted by cancelling its coroutine. Publish
     * once it returns (even after cancellation), reading the current enabled/feed state, so a
     * quick off/on toggle cannot leave the banner stale.
     */
    private fun launchAnnouncementsRefresh(center: AnnouncementCenter): Job =
        viewModelScope.launch {
            try {
                withContext(ioDispatcher) { center.refresh() }
            } finally {
                if (!cleared) publishAnnouncements()
            }
        }

    /**
     * Wendet die aktuelle Systemsprache auf die sichtbaren Mitteilungen an (Konfigurationswechsel)
     * und startet bei jeder Rückkehr in den Vordergrund einen Abruf, solange Mitteilungen an sind
     * und kein Abruf läuft. `refresh()` erzwingt selbst die Sechs-Stunden-Frist.
     */
    fun refreshAnnouncements() {
        val center = announcementCenter ?: return
        if (center.enabled && announcementsLoad?.isActive != true) {
            announcementsLoad = launchAnnouncementsRefresh(center)
        }
        publishAnnouncements()
    }

    private fun publishAnnouncements() {
        val center = announcementCenter ?: return
        val language = LanguageChoice.resolve(_state.value.language, center.systemLanguage)
        _state.update {
            it.copy(
                announcements = center.visible(language),
                announcementsEnabled = center.enabled,
                dismissedAnnouncementIds = center.dismissed,
            )
        }
    }

    /** Einstellungen › Allgemein: ein Schalter stoppt Anzeige und Abruf. */
    fun setAnnouncementsEnabled(enabled: Boolean) {
        val center = announcementCenter ?: return
        // Cancel a previous fetch before replacing it (or when disabling), so a superseded
        // refresh cannot publish after the later toggle. Its blocking refresh still finishes
        // and publishes in launchAnnouncementsRefresh, so the replacement never loses adoption.
        announcementsLoad?.cancel()
        center.enabled = enabled
        publishAnnouncements()
        if (enabled) {
            announcementsLoad = launchAnnouncementsRefresh(center)
        } else {
            announcementsLoad = null
        }
    }

    fun dismissAnnouncement(id: String) {
        val center = announcementCenter ?: return
        center.dismiss(id)
        publishAnnouncements()
    }

    /**
     * Legt einen Bankzugang an (`add_bank_connection`). Die PIN aus dem Dialog wird nicht
     * gespeichert, aber für den ersten Abruf benutzt: der Kern nimmt sie beim `begin_sync`
     * entgegen (Stufe 3, Schritt 2). Eine leere PIN lässt die PIN-Abfrage wie bisher stehen.
     *
     * **Ohne** [bankCode] legt der Kern FinTS und PSD2 unter einem Schlüssel je Zugangsart an und
     * unterscheidet sie nur am Anmeldenamen (`vault/accounts.rs`, `add_bank_connection_inner`).
     * Zwei Banken mit demselben Login würden dann zu einem Zugang verschmelzen, und die Konten der
     * zweiten Bank hingen an der ersten. Die App lehnt den zweiten Zugang deshalb sichtbar ab,
     * statt den ersten still umzubenennen (#1431, Schritt 3.3).
     *
     * **Mit** [bankCode] ist der Schlüssel `fints:<blz>` (`add_bank_connection_with_bank_code`):
     * zwei Institute mit demselben Anmeldenamen bleiben zwei Zugänge, und `begin_sync` findet über
     * `ConnectorKind::fints_blz` die FinTS-URL des richtigen Instituts (#2660 review).
     */
    fun addBankConnection(
        connector: ConnectorKind,
        displayName: String,
        loginName: String,
        bankCode: String = "",
        pin: String = "",
    ) {
        val vault = bankVault()
        if (vault == null) {
            _state.update { it.copy(error = "Ein Bankzugang braucht einen geöffneten Tresor.") }
            return
        }
        val login = loginName.trim()
        if (login.isBlank()) {
            _state.update { it.copy(error = "Der Anmeldename darf nicht leer sein.") }
            return
        }
        val name = displayName.trim()
        // Geprüft wird im Schreibzugriff, unter dem Halter und nach frischem Lesen (#2660 review):
        // hier im Aufrufer sahen zwei schnelle Anfragen beide eine leere Liste.
        // Mit Bankleitzahl ist derselbe Anmeldename bei zwei Instituten in Ordnung: der Kern
        // schlüsselt sie als `fints:<blz>` und hält sie auseinander (#2660 review).
        val guard: ((List<BankConnection>) -> String?)? = if (connector in SHARED_KEY_CONNECTORS && bankCode.isBlank()) {
            { connections ->
                val clash = connections.firstOrNull {
                    it.connector == connector && it.loginName.equals(login, ignoreCase = true)
                }
                if (clash != null && !clash.displayName.equals(name, ignoreCase = true)) {
                    "Für diesen Anmeldenamen gibt es schon einen Zugang (\"${clash.displayName}\"): " +
                        "dort hängen bereits Konten. ${connector.name} führt je Zugangsart nur einen " +
                        "Zugang — bitte einen eigenen Anmeldenamen verwenden."
                } else {
                    null
                }
            }
        } else {
            null
        }
        lastWrite = viewModelScope.launch {
            // iOS startet nach dem Anlegen den ersten Abruf (`AppModel+Connections.swift`,
            // `addConnectionStored`: toast + requestSync). Die neue Id liefert der Kern hier.
            // Die im Dialog eingegebene PIN nimmt der erste Abruf direkt mit — der Kern bekommt
            // sie nur mit diesem einen Lauf, gespeichert wird sie nicht.
            var newId: Long? = null
            refreshPolicyBeforeAdding(login)
            val outcome = runBankWrite("Bankzugang anlegen", vault, guard) {
                // Mit Bankleitzahl, wenn die Oberfläche eine kennt: der Kern schlüsselt den Zugang
                // dann als `fints:<blz>` und findet die FinTS-URL des richtigen Instituts
                // (#2660 review).
                newId = if (bankCode.isBlank()) {
                    it.addBankConnection(connector.name, name, login)
                } else {
                    it.addBankConnection(connector.name, name, login, bankCode.trim())
                }
            }
            if (outcome == WriteOutcome.Written && isCurrent(vault)) {
                newId?.let { id ->
                    val connection = _state.value.bankConnections.firstOrNull { it.id == id }
                        ?: return@launch
                    // Die PIN aus dem Anlege-Dialog gilt dem ersten Abruf: sie wird hier einmal
                    // benutzt, statt sie gleich noch einmal abzufragen. Sie bleibt im Speicher
                    // dieses Laufs und geht nicht in den Tresor.
                    if (pin.isNotBlank()) startSync(id, pin) else requestSync(connection)
                }
            }
        }
    }

    /**
     * Holt die Banking-Richtlinie, bevor der Kern einen neuen Zugang annimmt oder ablehnt. Vor dem
     * Schreibzugriff, nicht darin: der Abruf kann dauern und hielte sonst jedes andere Speichern
     * auf. Der Anmeldename `demo` steht für die simulierte Bank und ruft nichts ab.
     */
    private suspend fun refreshPolicyBeforeAdding(loginName: String) {
        if (loginName.trim().equals("demo", ignoreCase = true)) return
        withContext(Dispatchers.IO) { BankingPolicy.refresh() }
    }

    /**
     * PSD2-Zugang über Enable Banking anlegen. Land und ASPSP kommen aus dem
     * Kern-Verzeichnis (`search_banks`); der Kern schlüsselt den Zugang als
     * `enablebanking:<land>:<aspsp>` — ohne sie wäre der Zugang anonym (#2848 Review).
     * Der Anmeldename ist nur ein Etikett: der Kern nutzt die Bank, wenn er leer bleibt.
     */
    fun addEnableBankingConnection(aspsp: String, country: String, displayName: String, loginName: String) {
        val vault = bankVault()
        if (vault == null) {
            _state.update { it.copy(error = "Ein Bankzugang braucht einen geöffneten Tresor.") }
            return
        }
        val name = displayName.trim()
        lastWrite = viewModelScope.launch {
            // Wie FinTS: nach dem Anlegen den ersten Abruf anstoßen (iOS-Parität).
            var newId: Long? = null
            refreshPolicyBeforeAdding(loginName)
            val outcome = runBankWrite("PSD2-Zugang anlegen", vault, null) {
                newId = it.addEnableBankingConnection(aspsp.trim(), country.trim(), name, loginName.trim())
            }
            if (outcome == WriteOutcome.Written && isCurrent(vault)) {
                newId?.let { id ->
                    requestSync(
                        _state.value.bankConnections.firstOrNull { it.id == id } ?: return@launch,
                    )
                }
            }
        }
    }

    /** Entfernt einen Bankzugang samt seiner Konten und Buchungen (`delete_bank_connection`). */
    fun deleteBankConnection(connectionId: Long) {
        val vault = bankVault()
        if (vault == null) {
            _state.update { it.copy(error = "Ein Bankzugang braucht einen geöffneten Tresor.") }
            return
        }
        lastWrite = viewModelScope.launch {
            runBankWrite("Bankzugang löschen", vault) { it.deleteBankConnection(connectionId) }
        }
    }

    /**
     * Bearbeitet Anzeige- und Anmeldename eines Zugangs (`update_bank_connection`, Stufe 3) und
     * hinterlegt oder entfernt optional dessen PIN (`set_connection_pin`). Beides sind getrennte
     * Kern-Transaktionen: wenn die PIN schiefgeht, bleibt die Namensänderung trotzdem sichtbar.
     * Die PIN steht nie in [AppUiState] oder in einer Meldung.
     */
    fun updateBankConnection(
        connectionId: Long,
        displayName: String,
        loginName: String,
        pin: String? = null,
        clearPin: Boolean = false,
    ) {
        val vault = bankVault()
        if (vault == null) {
            _state.update { it.copy(error = "Ein Bankzugang braucht einen geöffneten Tresor.") }
            return
        }
        val wantedLogin = loginName.trim()
        lastWrite = viewModelScope.launch {
            // Der Kern führt bei gleichem Connector, Anmeldename und Bankleitzahl zusammen und kann
            // dabei genau diese Zeile löschen (vault/connections.rs, deduplicate). Die PIN käme dann
            // auf eine verschwundene Id. Lieber vorher sichtbar ablehnen (#3505 Review).
            val renamed = runBankWrite(
                "Bankzugang ändern",
                vault,
                guard = { current ->
                    val target = current.firstOrNull { it.id == connectionId }
                    val collides = current.any { other ->
                        other.id != connectionId &&
                            other.connector == target?.connector &&
                            other.bankCode == target?.bankCode.orEmpty() &&
                            other.loginName.equals(wantedLogin, ignoreCase = true)
                    }
                    if (collides) {
                        "Zwei Zugänge würden denselben Anmeldenamen tragen — bitte erst zusammenführen."
                    } else {
                        null
                    }
                },
            ) {
                it.updateBankConnection(connectionId, displayName.trim(), wantedLogin)
            }
            if (renamed != WriteOutcome.Written && renamed != WriteOutcome.WrittenStaleSnapshot) {
                return@launch
            }
            if (clearPin) {
                runBankWrite("Gespeicherte PIN entfernen", vault) { it.setConnectionPin(connectionId, null) }
            } else if (!pin.isNullOrBlank()) {
                runBankWrite("PIN hinterlegen", vault) { it.setConnectionPin(connectionId, pin.trim()) }
            }
        }
    }

    /**
     * Öffnet „TAN-Verfahren" eines FinTS-Zugangs (#2047): liest die Verfahren aus dem letzten Abruf
     * und die gespeicherte Wahl. Eine Wahl, die die Bank nicht mehr anbietet, zeigt „Automatisch".
     */
    /** Enables/disables automatic document fetching for one bank connection. */
    fun setBankDocumentsFetch(connectionId: Long, enabled: Boolean) {
        val vault = bankVault()
        if (vault == null) {
            _state.update { it.copy(error = "Ein Bankzugang braucht einen geöffneten Tresor.") }
            return
        }
        lastWrite = viewModelScope.launch {
            runBankWrite("Dokumente abrufen", vault) { it.setDocumentsFetch(connectionId, enabled) }
        }
    }

    fun openTanChoice(conn: BankConnection) {
        val vault = bankVault()
        if (vault == null) {
            _state.update { it.copy(error = "Ein Bankzugang braucht einen geöffneten Tresor.") }
            return
        }
        tanLoad = viewModelScope.launch {
            val read = withContext(Dispatchers.IO) {
                try {
                    val offered = vault.fintsTanFunctions(conn.id)
                    val stored = vault.getSetting(TanChoice.key(conn.id)).orEmpty()
                    Result.success(
                        TanChoice(
                            connectionId = conn.id,
                            displayName = conn.displayName,
                            synced = conn.lastSyncUnix != null,
                            offered = offered,
                            stored = TanChoice.shown(stored, offered),
                            keyFile = vault.connectionKey(conn.id).endsWith(":rah10"),
                        ),
                    )
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Result.failure(e)
                }
            }
            if (cleared || ownVault !== vault) return@launch
            read.fold(
                // Eine alte Meldung gehört nicht in den neuen Dialog.
                onSuccess = { choice -> _state.update { it.copy(tanChoice = choice, error = null) } },
                onFailure = { e -> _state.update { it.copy(error = errorText("TAN-Verfahren lesen", e)) } },
            )
        }
    }

    /**
     * Speichert die Wahl ("" = automatisch) als `fints.tan_function.<id>` und liest sie zurück.
     * Erst dann schließt der Dialog; scheitert es, bleibt er mit der Meldung und dem Entwurf offen.
     */
    fun saveTanChoice(code: String) {
        val choice = _state.value.tanChoice ?: return
        val vault = bankVault()
        if (vault == null) {
            _state.update { it.copy(error = "Ein Bankzugang braucht einen geöffneten Tresor.") }
            return
        }
        lastWrite = viewModelScope.launch {
            writeLock.withLock {
                _state.update { it.copy(saving = true, error = null) }
                val saved = withContext(Dispatchers.IO) {
                    try {
                        val key = TanChoice.key(choice.connectionId)
                        vault.setSetting(key, code)
                        check(vault.getSetting(key).orEmpty() == code) { "TAN-Verfahren nicht gespeichert." }
                        Result.success(Unit)
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        Result.failure(e)
                    }
                }
                if (cleared || ownVault !== vault) {
                    _state.update { it.copy(saving = false) }
                    return@withLock
                }
                saved.fold(
                    onSuccess = { _state.update { it.copy(saving = false, tanChoice = null) } },
                    onFailure = { e ->
                        _state.update { it.copy(saving = false, error = errorText("TAN-Verfahren speichern", e)) }
                    },
                )
            }
        }
    }

    fun closeTanChoice() = _state.update { it.copy(tanChoice = null, error = null) }

    private var syncScheduleLoad: Job? = null
    private var syncScheduleRequest = 0L

    /**
     * Öffnet „Automatischer Abruf" eines Zugangs: liest `sync.schedule.<id>` aus dem Tresor.
     * Fehlt der Wert, gilt 0 = nur manuell; -1 bleibt als „Nie" erhalten, ebenso ein gespeichertes
     * Intervall außerhalb der angebotenen Optionen. Ein älterer Ladeauftrag wird abgebrochen und
     * sein Ergebnis verworfen, damit ein spätes Lesen nicht den Dialog eines anderen Zugangs zeigt.
     */
    fun openSyncSchedule(connectionId: Long) {
        val vault = bankVault()
        if (vault == null) {
            _state.update { it.copy(error = "Ein Bankzugang braucht einen geöffneten Tresor.") }
            return
        }
        val displayName = _state.value.bankConnections
            .firstOrNull { it.id == connectionId }?.displayName.orEmpty()
        syncScheduleRequest++
        val request = syncScheduleRequest
        syncScheduleLoad?.cancel()
        syncScheduleLoad = viewModelScope.launch {
            val read = withContext(Dispatchers.IO) {
                try {
                    val raw = vault.getSetting(AutoSync.scheduleKey(connectionId))
                    val stored = AutoSync.storedHours(raw)
                    Result.success(SyncSchedule(connectionId, displayName, stored))
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Result.failure(e)
                }
            }
            if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own ||
                request != syncScheduleRequest
            ) return@launch
            read.fold(
                onSuccess = { schedule -> _state.update { it.copy(syncSchedule = schedule, error = null) } },
                onFailure = { e -> _state.update { it.copy(error = errorText("Zeitplan lesen", e)) } },
            )
        }
    }

    /**
     * Speichert den Zeitplan als `sync.schedule.<id>` und liest ihn zurück. Erst dann schließt der
     * Dialog; scheitert es, bleibt er mit der Meldung in [AppUiState.error] offen.
     */
    fun saveSyncSchedule(hours: Int) {
        val schedule = _state.value.syncSchedule ?: return
        val vault = bankVault()
        if (vault == null) {
            _state.update { it.copy(error = "Ein Bankzugang braucht einen geöffneten Tresor.") }
            return
        }
        lastWrite = viewModelScope.launch {
            writeLock.withLock {
                _state.update { it.copy(saving = true, error = null) }
                val saved = withContext(Dispatchers.IO) {
                    try {
                        val key = AutoSync.scheduleKey(schedule.connectionId)
                        val value = hours.toString()
                        vault.setSetting(key, value)
                        check(vault.getSetting(key) == value) { "Zeitplan nicht gespeichert." }
                        Result.success(Unit)
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        Result.failure(e)
                    }
                }
                if (cleared || ownVault !== vault) {
                    _state.update { it.copy(saving = false) }
                    return@withLock
                }
                saved.fold(
                    onSuccess = { _state.update { it.copy(saving = false, syncSchedule = null) } },
                    onFailure = { e ->
                        _state.update { it.copy(saving = false, error = errorText("Zeitplan speichern", e)) }
                    },
                )
            }
        }
    }

    fun closeSyncSchedule() {
        syncScheduleRequest++
        syncScheduleLoad?.cancel()
        syncScheduleLoad = null
        _state.update { it.copy(syncSchedule = null, error = null) }
    }

    /** Der Tresor, in dem Bankzugänge liegen können; `null` im Demo und auf dem Sperrbildschirm. */
    private fun bankVault(): OwnVault? =
        ownVault?.takeIf { _state.value.vaultState == VaultState.Own }

    /**
     * Liest die Bankzugänge nach dem Öffnen. Der Lesevorgang hält denselben Halter wie die
     * Schreibzugriffe — sonst könnte ein älteres Ergebnis eine frisch geschriebene Liste
     * überschreiben. Veröffentlicht wird nur in den eigenen Modus: der Demo-Modus darf keine
     * echten Zugänge zeigen, auch wenn das Lesen vor dem Umschalten begann.
     */
    /** Reads bank connections plus each connection's document-fetch support/preference. */
    private fun mapBankConnections(vault: OwnVault): List<BankConnection> =
        vault.listBankConnections().map { row ->
            val base = VaultSnapshotMapper.bankConnection(row)
            base.copy(
                documentsFetchSupported = runCatching {
                    vault.documentsFetchSupported(row.id)
                }.getOrDefault(false),
                documentsFetchEnabled = runCatching {
                    vault.documentsFetchEnabled(row.id)
                }.getOrDefault(false),
            )
        }

    private fun reloadBankConnections(vault: OwnVault) {
        banksLoad = viewModelScope.launch {
            writeLock.withLock {
                val rows = withContext(Dispatchers.IO) {
                    try {
                        Result.success(mapBankConnections(vault))
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        Result.failure(e)
                    }
                }
                if (cleared || ownVault !== vault) return@withLock
                rows.fold(
                    onSuccess = { list ->
                        _state.update {
                            if (it.vaultState == VaultState.Own) it.copy(bankConnections = list) else it
                        }
                    },
                    onFailure = { e ->
                        _state.update { it.copy(error = errorText("Bankzugänge lesen", e)) }
                    },
                )
            }
        }
    }

    /**
     * 4.5b: Liest die Ids der Offline-Konten (`list_offline_account_ids`). Lesen und
     * Veröffentlichen laufen zusammen unter [writeLock]: eine ältere Adoption darf die Ids
     * nicht erst nach dem Reload eines gerade angelegten Offline-Kontos veröffentlichen und damit
     * den neuen Stand überschreiben. Ein Fehler blendet den Editor aus und wird sichtbar
     * gemeldet — eine stille leere Liste sähe aus wie „keine Offline-Konten“.
     */
    private fun reloadOfflineAccountIds(vault: OwnVault) {
        offlineAccountsLoad = viewModelScope.launch(ioDispatcher) {
            writeLock.withLock {
                val outcome = try {
                    Result.success(vault.listOfflineAccountIds().toSet())
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Result.failure(e)
                }
                synchronized(recipientLock) {
                    if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own) {
                        return@withLock
                    }
                    outcome.fold(
                        onSuccess = { ids -> _state.update { it.copy(offlineAccountIds = ids) } },
                        onFailure = { e ->
                            _state.update {
                                it.copy(
                                    offlineAccountIds = emptySet(),
                                    error = errorText("Offline-Konten lesen", e),
                                )
                            }
                        },
                    )
                }
            }
        }
    }

    /**
     * Ein Schreibzugriff auf die Bankzugänge — nach dem Muster von [runWrite]: erst schreiben, dann
     * neu lesen, und ein Fehler beim Lesen ist nicht der Fehler des Schreibens. Zusätzlich wird der
     * Speicherabzug mitgelesen: ein gelöschter Zugang nimmt seine Konten und Buchungen mit
     * (`vault/accounts.rs`), sonst zeigte die Kontenliste weiter Zeilen, die es nicht mehr gibt.
     */
    private suspend fun runBankWrite(
        what: String,
        vault: OwnVault,
        guard: ((List<BankConnection>) -> String?)? = null,
        write: (OwnVault) -> Unit,
    ): WriteOutcome = writeLock.withLock {
        // A reload behind a write must not wipe an error the user has not dismissed yet
        // (#2862 review): the message stays until the user closes it or a newer error replaces it.
        _state.update { it.copy(saving = true) }
        try {
            var committed = false
            // Die Prüfung läuft unter dem Halter und nach einem frischen Lesen (#2660 review): zwei
            // Anfragen, die kurz hintereinander kommen, sähen in `_state` sonst beide eine leere
            // Liste und legten den Zugang doppelt an.
            val blocked: String? = guard?.let { check ->
                withContext(Dispatchers.IO) {
                    try {
                        check(vault.listBankConnections().map(VaultSnapshotMapper::bankConnection))
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        errorText("Bankzugänge lesen", e)
                    }
                }
            }
            if (blocked != null) {
                if (!cleared && ownVault === vault) _state.update { it.copy(error = blocked) }
                return@withLock WriteOutcome.Failed
            }
            val outcome: Result<BankLists> = withContext(Dispatchers.IO) {
                try {
                    write(vault)
                    committed = true
                    Result.success(
                        BankLists(
                            snapshot = vault.snapshot(),
                            connections = mapBankConnections(vault),
                        ),
                    )
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    Result.failure(e)
                }
            }
            // Sperren oder ein zweiter Tresor: das Ergebnis gehört niemandem mehr.
            if (cleared || ownVault !== vault) return@withLock WriteOutcome.Dropped
            outcome.fold(
                onSuccess = { lists ->
                    ownSnapshot = lists.snapshot
                    synchronized(recipientLock) {
                        // Eine laufende Händler-Historie gehört zu den alten Daten; der Effekt lädt
                        // sie über `analyticsEpoch` neu, sobald eine Buchung offen ist.
                        ++merchantHistoryGen
                        ++depotHistoryGen
                        // Auch dieser volle Snapshot-Reload kann Einstellungen wie die
                        // Online-Logos mitgebracht haben; der Sitzungs-Cache darf die Kernprüfung
                        // nicht umgehen (#1013).
                        merchantLogoCache.clear()
                        invalidateMerchantLogoLocked()
                        // Ein Bank-Abruf kann neue Dokumente/Postfach-Belege schreiben, ohne den
                        // Snapshot der Dokumentliste zu ändern: laufende Listen-/Abzeichen-Reads
                        // sofort invalidieren und danach mit dem aktuellen Filter neu lesen.
                        ++documentsGen
                        _state.update {
                            if (it.vaultState == VaultState.Own) {
                                // Nach jedem Write ist die Auswertung alt (# CodeRabbit #3189 review):
                                // `analyticsEpoch` stößt den Screen-Effekt zum Neuladen an.
                                it.copy(
                                    data = lists.snapshot, bankConnections = lists.connections,
                                    analyticsEpoch = it.analyticsEpoch + 1,
                                    merchantHistory = null,
                                    merchantLogo = null,
                                )
                            } else {
                                it
                            }
                        }
                    }
                    pruneSelection()
                    if (_state.value.vaultState == VaultState.Own) loadDocuments(documentFilter, silent = true)
                    reloadFlowTotals()
                    reloadSplitShownCents()
                    loadDepotHistory(); loadWealthHistory()
                    WriteOutcome.Written
                },
                onFailure = { e ->
                    when {
                        // Ein später Fehler des abgelösten Handles gehört nicht in den neuen Zustand.
                        ownVault !== vault -> WriteOutcome.Dropped
                        // Geschrieben, nur die Anzeige hängt hinterher — nicht "fehlgeschlagen".
                        committed -> {
                            _state.update { it.copy(error = staleText(what, e)) }
                            WriteOutcome.WrittenStaleSnapshot
                        }
                        else -> {
                            _state.update { it.copy(error = errorText(what, e)) }
                            WriteOutcome.Failed
                        }
                    }
                },
            )
        } finally {
            // Der Halter bleibt bis hierher gesperrt, damit der nächste Schreibzugriff sein `true`
            // nicht überschreiben kann; ein abgebrochener Zugriff lässt `saving` nicht hängen.
            if (!cleared) _state.update { it.copy(saving = false) }
        }
    }

    /** Speicherabzug und Bankliste aus einem Lesevorgang — sie gehören zusammen. */
    private class BankLists(val snapshot: VaultSnapshot, val connections: List<BankConnection>)

    // ---------------------------------------------------------------------------------------
    // Bankabruf über den Kern (Stufe 3.2). Der Kern führt die Zustandsmaschine
    // (`begin_sync` → `start` → `submit_code`/`poll`/`skip`), holt Konten und Buchungen und
    // speichert sie; die App zeigt nur die Schritte und liest danach Speicherabzug und Bankliste
    // aus einem Lesevorgang neu. Nichts davon rechnet in Kotlin nach.
    // ---------------------------------------------------------------------------------------

    private var activeSync: SyncRun? = null

    /** Bankzugang des laufenden manuellen Abrufs (für das Aufheben der SCA-Sperre). */
    private var activeSyncConnectionId: Long? = null

    /** Quelle des laufenden Abrufs für das Abrufprotokoll (#3581 review). */
    private var activeSyncSource: CoreSyncLogSource = CoreSyncLogSource.MANUAL

    /**
     * Wahr, solange `begin_sync` läuft. Ohne diese Marke kommen zwei schnelle Startversuche beide
     * durch die [activeSync]-Prüfung — der Lauf ist ja noch nicht gesetzt (#2660 review).
     */
    private var syncStarting = false

    /**
     * Zählt bei jedem Start, bei einer Sperre und beim Abbau hoch. Eine späte Antwort eines älteren
     * Laufs findet damit keinen offenen Abruf und schreibt nichts in den frischen Zustand.
     */
    private var syncGeneration = 0

    /** Der laufende Abruf; die Tests warten darauf wie auf [lastWrite]. */
    var lastSync: Job? = null

    /** Öffnet die PIN-Abfrage für einen Zugang. Die PIN geht je Lauf an die Bank, nicht in den Tresor. */
    fun requestSync(connection: BankConnection) {
        if (activeExportToken != 0) {
            _state.update { it.copy(error = "Während des Tresor-Exports ist kein Abruf möglich.") }
            return
        }
        if (activeSync != null || syncStarting) {
            _state.update { it.copy(error = "Es läuft bereits ein Abruf.") }
            return
        }
        _state.update {
            it.copy(syncPinFor = connection, syncNotice = null, syncWarnings = emptyList())
        }
    }

    /**
     * „Abrufen“ im Umsatz-Kopf: ein Zugang läuft über den interaktiven Weg (PIN-Abfrage wie an der
     * Konto-Zeile), mehrere über den Stillabruf aller Zugänge, der Zugänge mit Rückfrage als
     * eigene Warnzeile meldet. Ohne Zugang gibt es eine ehrliche Meldung statt eines No-Ops.
     */
    fun requestSyncAll() {
        val connections = _state.value.bankConnections
        if (connections.isEmpty()) {
            _state.update { it.copy(error = "Kein Bankzugang im Tresor.") }
            return
        }
        if (connections.size == 1) requestSync(connections.single()) else startQuietSyncAll()
    }

    fun dismissSyncPrompt() = _state.update { it.copy(syncPinFor = null) }

    /**
     * Fährt den Abruf für einen Zugang. Eine leere [pin] heißt „die im Tresor gespeicherte PIN" —
     * der Kern nimmt sie aus `pin_key`; die App speichert keine PIN und zeigt sie nicht an.
     */
    fun startSync(connectionId: Long, pin: String) = launchSync(connectionId) {
        it.beginSync(connectionId, pin, demo = false)
    }

    /**
     * „<Konto> abrufen" (Stufe 3, `begin_account_sync` — der Weg des Apple-Clients): nur dieses
     * Konto wird abgerufen, die übrigen des Logins bleiben wie sie sind. Die PIN kommt aus dem
     * Tresor ([OwnVault.beginAccountSync], leerer `secret`); der Kern entscheidet selbst, ob das
     * Konto der Bank unter seinem Merkzeichen bekannt ist — sonst wird das ganze Login abgerufen.
     * Ein Demo-Konto hat keine Kern-Id und wird sichtbar abgelehnt, statt still nichts zu tun.
     */
    fun startAccountSync(accountId: String) = launchSync(
        _state.value.data.accounts.firstOrNull { it.id == accountId }?.connectionId,
    ) {
        it.beginAccountSync(coreId(accountId), "", demo = false)
    }

        // ---- Auto-Sync (Stillabgleich nach Zeitplan, iOS-Parität) ----

    private var autoSyncJob: Job? = null
    private var autoSyncTickJob: Job? = null

    /**
     * Ids, deren `attempt`-Zeitstempel in dieser Tresor-Sitzung nicht geschrieben werden konnte.
     * Ohne die Menge wählt jeder Tick denselben Zugang erneut und andere fällige Zugänge kommen
     * nie dran; beim Entsperren und Sperren wird sie geleert.
     */
    private val autoSyncAttemptedThisSession =
        java.util.Collections.synchronizedSet(mutableSetOf<Long>())

    /** Wie iOS: 60 s nach dem Entsperren, dann alle 15 Minuten. */
    fun autoSyncStart() {
        autoSyncStop()
        if (_state.value.vaultState != VaultState.Own || _state.value.demoActive) return
        autoSyncJob = viewModelScope.launch {
            delay(AutoSync.tickDelaySeconds * 1000)
            while (isActive) {
                try {
                    autoSyncTick(System.currentTimeMillis() / 1000)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    val detail = e.message?.takeIf { it.isNotBlank() } ?: e.javaClass.simpleName
                    _state.update { it.copy(error = "Automatischer Abruf fehlgeschlagen: $detail") }
                }
                delay(AutoSync.tickPeriodSeconds * 1000)
            }
        }
    }

    fun autoSyncStop() {
        autoSyncJob?.cancel()
        autoSyncJob = null
        autoSyncTickJob?.cancel()
        autoSyncTickJob = null
    }

    /**
     * Ein Tick des Zeitplans: höchstens ein fälliger Zugang, nur bei entsperrtem, nicht im
     * Hintergrund gesperrtem Tresor und ohne laufenden Abruf, Transfer oder Dialog. Die synchronen
     * Tresorzugriffe laufen auf [Dispatchers.IO], weil sie sonst den Main-Thread am Mutex der
     * gemeinsamen SQLCipher-DB blockieren.
     */
    fun autoSyncTick(nowUnix: Long = System.currentTimeMillis() / 1000) {
        if (activeExportToken != 0) return
        if (autoSyncTickJob?.isActive == true) return
        // Ein laufender Abruf besitzt `lastSync`; der Tick darf ihn nicht überschreiben, sonst
        // träfe ein späteres `cancelSync`/`retireSync` den falschen Job.
        if (activeSync != null || syncStarting) return
        val job = viewModelScope.launch {
            try {
                val lookup = withContext(Dispatchers.IO) { findDueAutoSyncConnection(nowUnix) }
                if (activeExportToken != 0) return@launch
                val due = lookup.connection ?: return@launch
                // Zwischen IO-Lookup und Start konnte ein Transfer, Dialog, Abruf oder eine
                // Sperre dazukommen: Blocker vor dem Start erneut prüfen (Review-Befund).
                if (!autoSyncCanRun(_state.value)) return@launch
                // Der Zeitstempel darf erst NACH der letzten Blockerprüfung geschrieben werden:
                // ein zwischenzeitlich geöffneter PIN-Dialog verwirft den Tick, ohne dass eine
                // Bankanfrage lief — sonst wäre der fällige Zugang für Stunden blockiert.
                val tickVault = ownVault ?: return@launch
                val attemptWritten = withContext(Dispatchers.IO) {
                    try {
                        tickVault.setSetting(AutoSync.attemptKey(due.id), nowUnix.toString())
                        true
                    } catch (e: CancellationException) {
                        throw e
                    } catch (_: Exception) {
                        false
                    }
                }
                if (!attemptWritten) {
                    autoSyncAttemptedThisSession += due.id
                    _state.update {
                        it.copy(
                            error = "Automatischer Abruf: Zeitstempel für ${due.displayName} " +
                                "konnte nicht geschrieben werden.",
                        )
                    }
                    return@launch
                }
                startQuietSync(listOf(due), nowUnix, markScaBlock = true)
                // Der äußere Tick-Job endet erst mit dem gestarteten Abruf, damit Tests auf
                // `lastSync` warten können, egal welchen der beiden Jobs sie erwischen.
                val started = lastSync
                val self = coroutineContext[Job]
                if (started != null && started !== self) started.join()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                val detail = e.message?.takeIf { it.isNotBlank() } ?: e.javaClass.simpleName
                _state.update { it.copy(error = "Automatischer Abruf fehlgeschlagen: $detail") }
            }
        }
        autoSyncTickJob = job
    }

    /** Ergebnis des IO-Lookups; der Versuchszeitstempel wird erst nach der Blockerprüfung geschrieben. */
    private data class AutoSyncLookup(
        val connection: BankConnection?,
    )

    /** Prüft alle Blocker des Zeitplans gegen den aktuellen Zustand; auch nach der IO-Suspension. */
    private fun autoSyncCanRun(state: AppUiState): Boolean = activeExportToken == 0 && AutoSync.canRunTick(
        vaultUnlocked = state.vaultState == VaultState.Own && !state.demoActive,
        backgroundLocked = state.backgroundLocked,
        syncActive = activeSync != null || syncStarting || state.syncBusy,
        transferActive = state.transferBusy || activeTransfer != null ||
            state.transferChallenge != null || state.transferPayee != null ||
            state.transferUnknown != null,
        dialogOpen = state.tanChoice != null || state.syncPinFor != null ||
            state.syncSchedule != null,
    )

    /** Läuft auf IO; alle Tresoraufrufe hier sind synchron und teilen sich den DB-Mutex. */
    private fun findDueAutoSyncConnection(nowUnix: Long): AutoSyncLookup {
        if (activeExportToken != 0) return AutoSyncLookup(null)
        val vault = ownVault ?: return AutoSyncLookup(null)
        val state = _state.value
        if (!autoSyncCanRun(state)) return AutoSyncLookup(null)
        val due = state.bankConnections.firstOrNull { conn ->
            if (conn.id in autoSyncAttemptedThisSession) return@firstOrNull false
            val hours = AutoSync.hours(vault.getSetting(AutoSync.scheduleKey(conn.id)))
            val status = try {
                vault.connectionStatus(conn.id)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                null
            } ?: return@firstOrNull false
            if (conn.allAccountsArchived) return@firstOrNull false
            if (conn.connector == ConnectorKind.Import || conn.connector == ConnectorKind.Manual ||
                conn.connector == ConnectorKind.TradeRepublic || conn.connector == ConnectorKind.PayPal
            ) return@firstOrNull false
            (status.hasPin || status.hasSession) &&
                !AutoSync.scaBackOffActive(
                    vault.getSetting(AutoSync.scaBlockKey(conn.id))?.toLongOrNull(), nowUnix,
                ) &&
                AutoSync.decide(
                    hours, true, conn.lastSyncUnix,
                    vault.getSetting(AutoSync.attemptKey(conn.id))?.toLongOrNull(), nowUnix,
                ) == AutoSync.Decision.Run
        } ?: return AutoSyncLookup(null)
        return AutoSyncLookup(due)
    }

    /** Test-Hooks für den Zeitplan; nur für instrumentierte Tests sichtbar. */
    internal fun setScheduleForTest(id: Long, hours: Int) {
        ownVault?.setSetting(AutoSync.scheduleKey(id), hours.toString())
    }

    /** Der Tick-Job gehört dem Zeitplan, nicht [lastSync]; Tests warten auf diesen. */
    internal val autoSyncTickJobForTest get() = autoSyncTickJob

    internal fun markBackgroundForTest() {
        lockForBackground()
    }

    /** Stillabgleich über alle Zugänge: der Abruf des Hintergrundes, ohne Frage an den Nutzer. */
    fun startQuietSyncAll() = startQuietSync(_state.value.bankConnections)

    /** Gemeinsamer Stillabgleich-Helfer für Knopf und Zeitplan. */
    fun startQuietSync(
        connections: List<BankConnection>,
        nowUnix: Long = System.currentTimeMillis() / 1000,
        /** Nur der Zeitplan stellt eine Bank mit verlangter Freigabe zurück (#1997). */
        markScaBlock: Boolean = false,
    ) {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(error = "Ein Abruf braucht einen offenen Tresor.") }
            return
        }
        if (activeExportToken != 0) {
            _state.update { it.copy(error = "Während des Tresor-Exports ist kein Abruf möglich.") }
            return
        }
        if (activeSync != null || syncStarting) {
            _state.update { it.copy(error = "Es läuft bereits ein Abruf.") }
            return
        }
        if (connections.isEmpty()) {
            _state.update { it.copy(error = "Kein Bankzugang im Tresor.") }
            return
        }
        // Alle Zugänge nacheinander mit der im Tresor gespeicherten PIN (leer = `pin_key` des Kerns).
        // Ein Zugang, der ohne Frage nicht läuft (Code-TAN, keine gespeicherte PIN), erscheint unten
        // als eigene Zeile mit Name — der Rest läuft weiter (wie im Apple-Client der Quiet-Sync).
        syncStarting = true
        _state.update {
            it.copy(
                syncBusy = true,
                syncPinFor = null,
                error = null,
                syncChallenge = null,
                syncFetching = false,
                syncRetrying = false,
                syncNotice = null,
                syncWarnings = emptyList(),
            )
        }
        val generation = ++syncGeneration
        lastSync = viewModelScope.launch {
            val lines = mutableListOf<String>()
            val problems = mutableListOf<String>()
            try {
                for (connection in connections) {
                    if (generation != syncGeneration || cleared) break
                    try {
                        // Das Handle schon im IO-Block festhalten: bricht die Coroutine
                        // dazwischen ab (Tresor sperrt, retireSync()), wird die Übergabe
                        // an activeSync nie erreicht und die Sitzung bliebe am Garbage
                        // Collector hängen — deshalb hier schließen und weiterwerfen.
                        var run: SyncRun? = null
                        try {
                            // Das Handle wird schon im IO-Block der Variablen zugewiesen: bricht die
                            // Coroutine nach `beginQuietSync` ab (Tresor sperrt, retireSync()), ist
                            // `run` trotzdem gesetzt und der Catch unten kann die Sitzung schließen.
                            // Weist man erst nach der Rückkehr des `withContext` zu (wie in launchSync),
                            // bleibt `run` null und die Banksitzung hängt am Garbage Collector.
                            withContext(Dispatchers.IO) {
                                run = vault.beginQuietSync(connection.id, "", demo = false)
                            }
                            if (generation != syncGeneration) {
                                runCatching { run?.close() }
                                break
                            }
                            activeSync = run
                            activeSyncSource = if (markScaBlock) {
                                CoreSyncLogSource.AUTOMATIC
                            } else CoreSyncLogSource.MANUAL
                        } catch (e: kotlinx.coroutines.CancellationException) {
                            run?.let { runCatching { it.close() } }
                            throw e
                        }
                        // Nach dem try/catch ist run gesetzt (Abbruch wirft oben).
                        val started = run ?: error("Sync-Handle nach dem Start verloren")
                        // See launchSync: only the bridge call leaves the main thread — the drive
                        // loop and its state publication stay on Main.
                        val summary = finishQuietRun(started, withContext(Dispatchers.IO) { started.start() }, generation)
                        if (generation != syncGeneration) break
                        // Der Zeitplan-Stillabgleich: hat die Bank eine Freigabe verlangt und der
                        // Lauf ließ den Auftrag aus (approvalSkipped), bleibt die 24-h-SPERRE
                        // bestehen bzw. wird neu gesetzt; sonst hebt der Erfolg sie auf (#1828).
                        withContext(Dispatchers.IO) {
                            val key = AutoSync.scaBlockKey(connection.id)
                            if (summary.approvalSkipped) {
                                // Eine 24-h-Sperre setzt nur der geplante Pfad; ein manueller
                                // Stillabgleich (requestSyncAll/startQuietSyncAll) schreibt keine.
                                if (markScaBlock) {
                                    try {
                                        vault.setSetting(key, nowUnix.toString())
                                    } catch (e: CancellationException) {
                                        throw e
                                    } catch (_: Exception) {
                                        // Die Sperre ist eine Schutzmaßnahme; der Fehler steht bereits
                                        // als Warnzeile in `problems`.
                                    }
                                }
                            } else {
                                val blockedAt = vault.getSetting(key)?.toLongOrNull()
                                if (blockedAt != null && blockedAt > 0) {
                                    try {
                                        vault.setSetting(key, "")
                                    } catch (e: CancellationException) {
                                        throw e
                                    } catch (_: Exception) {
                                        // Die Sperre bleibt sonst bis zu ihrem Ablauf bestehen.
                                    }
                                }
                            }
                        }
                        recordSyncLog(
                            vault, connection.id,
                            if (markScaBlock) CoreSyncLogSource.AUTOMATIC else CoreSyncLogSource.MANUAL,
                            if (summary.warnings.isEmpty()) CoreSyncLogOutcome.OK else CoreSyncLogOutcome.PARTIAL,
                            summary.logMessage(), summary.transactionsImported,
                        )
                        summary.describe()?.let { lines += "${connection.displayName}: $it" }
                        // Teilausfälle des Kerns (nicht geladene Konten, ungeöffnete Postfächer)
                        // stehen in warnings/hints des Zusammenfassungsberichts — sie dürfen im
                        // Stillabgleich nicht unter den Tisch fallen (#2809 review).
                        (summary.warnings + summary.hints).forEach {
                            problems += "${connection.displayName}: $it"
                        }
                        // Der Lauf ist zu Ende: Handle schließen, bevor die Marke wechselt — sonst
                        // hängt die Reinigung der letzten Sitzung am Garbage Collector (#2809 review).
                        closeSync()
                        // Auch die zwischengespeicherte Frage des Laufs weg: ein STILL wartender
                        // Code gehört zur Bank, nicht zum nächsten Zugang (#2809 review).
                        _state.update { it.copy(syncChallenge = null, syncFetching = false, syncRetrying = false) }
                        // Der Lauf hat geschrieben: Speicherabzug und Bankliste je Zugang neu,
                        // damit die Zahlen sichtbar ankommen, bevor der nächste Zugang drankommt.
                        runBankWrite("Abruf laden", vault) { }
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: QuietScaRequiredException) {
                        // Bank verlangt einen Code: 24 h zurückstellen, damit der Zeitplan nicht
                        // bei jedem Tick erneut einloggt.
                        closeSync()
                        _state.update { it.copy(syncChallenge = null, syncFetching = false, syncRetrying = false) }
                        runBankWrite("Abruf laden", vault) { }
                        problems += "${connection.displayName}: " +
                            (e.message?.takeIf { it.isNotBlank() } ?: e.javaClass.simpleName)
                        recordSyncLog(
                            vault, connection.id,
                            if (markScaBlock) CoreSyncLogSource.AUTOMATIC else CoreSyncLogSource.MANUAL,
                            CoreSyncLogOutcome.ERROR,
                            e.message?.takeIf { it.isNotBlank() } ?: e.javaClass.simpleName, 0,
                        )
                        if (markScaBlock) {
                            try {
                                withContext(Dispatchers.IO) {
                                    vault.setSetting(
                                        AutoSync.scaBlockKey(connection.id), nowUnix.toString(),
                                    )
                                }
                            } catch (e: CancellationException) {
                                throw e
                            } catch (_: Exception) {
                                // Die Rückstellung ist eine Schutzmaßnahme; der Fehler steht bereits
                                // als Warnzeile in `problems`.
                            }
                        }
                    } catch (e: Exception) {
                        // Der Lauf dieses Zugangs ist zu Ende, sein Handle nicht: schließen, bevor
                        // der nächste Zugang übernimmt — sonst bliebe eine Banksitzung offen.
                        closeSync()
                        _state.update { it.copy(syncChallenge = null, syncFetching = false, syncRetrying = false) }
                        // Auch ein Fehler kann nach dem Speichern kommen (persist.rs store_fetch):
                        // die gespeicherten Zahlen trotzdem neu lesen (#2809 review).
                        recordSyncLog(
                            vault, connection.id,
                            if (markScaBlock) CoreSyncLogSource.AUTOMATIC else CoreSyncLogSource.MANUAL,
                            CoreSyncLogOutcome.ERROR,
                            e.message?.takeIf { it.isNotBlank() } ?: e.javaClass.simpleName, 0,
                        )
                        runBankWrite("Abruf laden", vault) { }
                        problems += "${connection.displayName}: " +
                            (e.message?.takeIf { it.isNotBlank() } ?: e.javaClass.simpleName)
                        // Eine SCA-Ablehnung kann auch als Bankfehler direkt aus Start/Abruf
                        // kommen (0030, 3956 oder SCA_NOT_ASKED = "SCA", iOS AppModel+Sync.swift):
                        // im geplanten Pfad genauso 24 h sperren wie eine Code-Frage.
                        if (markScaBlock && e is CoreException.Bank &&
                            AutoSync.isScaBankCode(e.code)
                        ) {
                            try {
                                withContext(Dispatchers.IO) {
                                    vault.setSetting(
                                        AutoSync.scaBlockKey(connection.id), nowUnix.toString(),
                                    )
                                }
                            } catch (e: CancellationException) {
                                throw e
                            } catch (_: Exception) {
                                // Der Fehler steht bereits als Warnzeile in `problems`.
                            }
                        }
                    }
                }
            } finally {
                syncStarting = false
            }
            if (generation != syncGeneration || cleared) return@launch
            closeSync()
            _state.update {
                it.copy(
                    syncBusy = false,
                    syncChallenge = null,
                    syncFetching = false,
                    syncRetrying = false,
                    syncNotice = lines.joinToString("\n").ifBlank {
                        "Stillabgleich beendet, ohne dass sich etwas geändert hat."
                    },
                    syncWarnings = problems,
                )
            }
        }
    }

    /** Eine stille Bank-Runde verlangt einen Code (SCA): der Zeitplan stellt diesen Zugang zurück. */
    private class QuietScaRequiredException(message: String) : IllegalStateException(message)

    /**
     * Fährt einen Stillabgleich-Lauf bis zum Ende. Freigaben in der Bank-App und Downloads warten
     * von selbst weiter; eine Frage mit Eingabe gibt es hier nicht — sie bricht den Lauf ab, statt
     * still auf einen Code zu warten, den niemand sieht.
     */
    private suspend fun finishQuietRun(run: SyncRun, first: SyncStep, generation: Int): SyncSummary {
        var step = first
        while (true) {
            if (generation != syncGeneration) return SyncSummary()
            when (val current = step) {
                is SyncStep.NeedsChallenge -> {
                    if (current.challenge.kind != ChallengeKind.PUSH &&
                        current.challenge.kind != ChallengeKind.PROGRESS
                    ) {
                        throw QuietScaRequiredException(
                            "Dieser Abruf braucht eine Eingabe — bitte manuell abrufen.",
                        )
                    }
                    step = pollUntilAnswered(run, current.challenge)
                }
                is SyncStep.StillWaiting -> step = pollUntilAnswered(run, current.challenge)
                is SyncStep.Finished -> return current.summary
            }
        }
    }

    /** Gemeinsamer Start: Zugangsprüfung, Aufräumen der Meldungen, Maschine des Kerns fahren. */
    private fun launchSync(connectionId: Long? = null, open: (OwnVault) -> SyncRun) {
        if (activeExportToken != 0) {
            _state.update {
                it.copy(syncPinFor = null, error = "Während des Tresor-Exports ist kein Abruf möglich.")
            }
            return
        }
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update {
                it.copy(syncPinFor = null, error = "Ein Abruf braucht einen offenen Tresor.")
            }
            return
        }
        // `syncBusy` allein reicht nicht: während einer Code-Eingabe oder einer Freigabe in der
        // Bank-App ist der Lauf offen, ohne dass die App beschäftigt ist.
        if (activeSync != null || syncStarting) {
            _state.update { it.copy(syncPinFor = null, error = "Es läuft bereits ein Abruf.") }
            return
        }
        // Marke noch auf dem Aufrufer-Thread setzen: zwei Aufrufe hintereinander dürfen nicht beide
        // an der Prüfung oben vorbeikommen (#2660 review).
        syncStarting = true
        activeSyncConnectionId = connectionId
        activeSyncSource = CoreSyncLogSource.MANUAL
        // A new retrieval does not throw away an undismissed error: only a newer error or the close
        // button removes it — otherwise a quick retry erases the message before it is read.
        _state.update {
            it.copy(
                syncBusy = true,
                syncPinFor = null,
                syncChallenge = null,
                syncFetching = false,
                syncRetrying = false,
                syncNotice = null,
                syncWarnings = emptyList(),
            )
        }
        val generation = ++syncGeneration
        lastSync = viewModelScope.launch {
            var opened: SyncRun? = null
            try {
                opened = withContext(Dispatchers.IO) { open(vault) }
                // Zwischen Rückkehr des Kerns und der Übernahme kann gesperrt oder abgebrochen
                // worden sein: dann gehört der offene Lauf geschlossen, sonst bleibt die
                // Banksitzung offen, ohne dass jemand sie noch sieht (#2660 review).
                if (generation != syncGeneration) {
                    runCatching { opened.close() }
                    activeSyncConnectionId = null
                    return@launch
                }
                activeSync = opened
                // Only the bridge call leaves the main thread (see launchSync).
                driveSync(opened, withContext(Dispatchers.IO) { opened.start() }, vault, generation)
            } catch (e: kotlinx.coroutines.CancellationException) {
                // Nur schließen, solange der Lauf noch uns gehört: hat `cancelSync()` ihn
                // übernommen, schließt der Abbruchweg ihn erst nach `run.cancel()` — sonst wäre
                // die Sitzung zu, bevor der Abbruch sie erreicht („SyncSession object has already
                // been destroyed").
                if (opened != null && activeSync === opened) closeSync()
                throw e
            } catch (e: Exception) {
                if (generation == syncGeneration) failSync(e)
            } finally {
                syncStarting = false
            }
        }
    }

    /** Der Code (SMS/TAN) oder die eingefügte Weiterleitung, den der Nutzer getippt hat. */
    fun submitSyncCode(code: String) {
        val run = activeSync ?: return
        if (code.isBlank()) return
        // Same rule as above: the current error stays until it is replaced or dismissed.
        _state.update { it.copy(syncBusy = true) }
        val generation = syncGeneration
        lastSync = viewModelScope.launch {
            try {
                // Same rule as launchSync: only the bridge call leaves the main thread.
                driveSync(run, withContext(Dispatchers.IO) { run.submitCode(code) }, ownVault, generation)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                if (generation == syncGeneration) failSync(e)
            }
        }
    }

    /**
     * Lässt den Auftrag aus, für den die Bank eine TAN will (#1730): der Rest wird abgerufen und
     * gespeichert, der Auftrag erscheint als Warnung. Eine Anmeldefrage lässt sich nicht auslassen —
     * der Kern lehnt das ab, deshalb fragt die Oberfläche nur, solange [syncFetching] gilt.
     */
    fun skipSyncOrder() {
        val run = activeSync ?: return
        if (!_state.value.syncFetching) return
        // Same rule as above: the current error stays until it is replaced or dismissed.
        _state.update { it.copy(syncBusy = true) }
        val generation = syncGeneration
        lastSync = viewModelScope.launch {
            try {
                // Same rule as launchSync: only the bridge call leaves the main thread.
                driveSync(run, withContext(Dispatchers.IO) { run.skip() }, ownVault, generation)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                if (generation == syncGeneration) failSync(e)
            }
        }
    }

    /** Bricht den Abruf ab: der Kern setzt sein Abbruchzeichen und schließt den Bankdialog. */
    fun cancelSync() {
        val run = activeSync ?: return
        val vault = ownVault
        // Generation hoch und Treiber beenden, bevor der Abbruch läuft: sonst veröffentlicht der
        // wartende Treiber noch ein „wartet auf Freigabe" und überschreibt die Abbruchmeldung
        // (#2660 review). Der Lauf selbst wird unten geschlossen, nicht hier.
        syncGeneration++
        val generation = syncGeneration
        // Die Sitzung geht an den Abbruchweg über: der gleich beendete Treiber darf sie nicht mehr
        // in seinem CancellationException-Pfad schließen, sonst ist sie zu, bevor `run.cancel()`
        // sie erreicht („SyncSession object has already been destroyed").
        activeSync = null
        autoSyncTickJob?.cancel()
        autoSyncTickJob = null
        lastSync?.cancel()
        lastSync = viewModelScope.launch {
            try {
                // `NonCancellable`: `cancel()` und `close()` gehören zusammen und in diese
                // Reihenfolge — auch wenn dieser Job (Sperre, onCleared) mittendrin abgebrochen wird.
                withContext(NonCancellable + Dispatchers.IO) {
                    run.cancel()
                    runCatching { run.close() }
                }
                if (generation != syncGeneration) return@launch
                _state.update {
                    it.copy(
                        syncBusy = false,
                        syncChallenge = null,
                        syncFetching = false,
                        syncRetrying = false,
                        syncNotice = "Abruf abgebrochen — gespeichert ist nur, was die Bank bereits geliefert hat.",
                    )
                }
                // Der Kern kann einen Abruf noch abgeschlossen haben, nachdem der Abbruch ankam:
                // was in der Datenbank steht, muss die Oberfläche zeigen (#2660 review).
                if (vault != null) runBankWrite("Abruf laden", vault) { }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                if (generation == syncGeneration) failSync(e)
            }
        }
    }

    /** Schließt nur die Meldung, ohne einen laufenden Abruf anzufassen. */
    fun dismissSyncNotice() = _state.update { it.copy(syncNotice = null, syncWarnings = emptyList()) }

    /**
     * Läuft die Zustandsmaschine des Kerns ab, bis etwas zu sehen ist. Freigaben in der Bank-App und
     * längere Downloads warten von selbst weiter, statt den Nutzer etwas tun zu lassen.
     */
    private suspend fun driveSync(run: SyncRun, first: SyncStep, vault: OwnVault?, generation: Int) {
        var step = first
        while (true) {
            if (generation != syncGeneration) return
            when (val current = step) {
                is SyncStep.NeedsChallenge -> {
                    _state.update {
                        it.copy(
                            syncChallenge = current.challenge,
                            syncFetching = run.isFetching(),
                            // Ein Code wartet auf den Nutzer; eine Freigabe in der Bank-App nicht.
                            syncBusy = current.challenge.kind == ChallengeKind.PUSH ||
                                current.challenge.kind == ChallengeKind.PROGRESS,
                        )
                    }
                    if (current.challenge.kind != ChallengeKind.PUSH &&
                        current.challenge.kind != ChallengeKind.PROGRESS
                    ) {
                        return
                    }
                    step = pollUntilAnswered(run, current.challenge)
                }
                is SyncStep.StillWaiting -> {
                    _state.update {
                        it.copy(
                            syncChallenge = current.challenge,
                            syncFetching = run.isFetching(),
                            syncBusy = true,
                        )
                    }
                    step = pollUntilAnswered(run, current.challenge)
                }
                is SyncStep.Finished -> {
                    finishSync(current.summary, vault)
                    return
                }
            }
        }
    }

    /** Wartet den Takt ab, den die Bank nennt, und fragt, bis die Antwort nicht mehr „wartet" ist. */
    private suspend fun pollUntilAnswered(run: SyncRun, challenge: SyncChallenge): SyncStep {
        var current = challenge
        var interval = current.pollIntervalSeconds.coerceIn(1, 30) * 1_000L
        var expiresAt = current.expiresInSeconds?.let { System.currentTimeMillis() + it * 1_000L }
        while (true) {
            delay(interval)
            // Erst fragen, dann auf die Uhr sehen: die letzte Antwort des Kerns entscheidet, ob die
            // Freigabe kam. Ein Ablaufen davor hieße „neu starten", obwohl der Abruf schon lief.
            val step = try {
                withContext(Dispatchers.IO) { run.poll() }
            } catch (e: CoreException.Network) {
                // Der Kern hält die Sitzung nur offen, solange sie auf die Freigabe wartet
                // (poll → login_step mit keep_on_network). Scheitert der Abruf selbst am Netz,
                // ist die Sitzung zu — ein weiterer Poll brächte nur „Sitzung geschlossen"
                // statt des eigentlichen Fehlers (#3308 Review).
                if (run.isFetching()) throw e
                // Die Bank wartet weiter, nur der Weg zu ihr ist gerade gestört (Funkloch, U-Bahn).
                // Kein Abbruch: die Frist entscheidet, nicht der erste Fehler; der nächste Takt
                // fragt erneut, und die Oberfläche zeigt so lange [AppUiState.syncRetrying].
                if (expiresAt != null && System.currentTimeMillis() > expiresAt) {
                    throw IllegalStateException("Die Freigabe ist abgelaufen. Bitte den Abruf neu starten.")
                }
                _state.update { it.copy(syncRetrying = true) }
                continue
            }
            if (step !is SyncStep.StillWaiting) return step
            // Eine Antwort kann die Anmeldefreigabe abschließen und im selben Aufruf schon die
            // nächste (Abruf-)Freigabe melden. Deren Frist gilt, nicht die der vorigen
            // (#2660 review).
            val next = step.challenge
            if (next.kind != current.kind || next.title != current.title || next.methodName != current.methodName) {
                current = next
                interval = current.pollIntervalSeconds.coerceIn(1, 30) * 1_000L
                expiresAt = current.expiresInSeconds?.let { System.currentTimeMillis() + it * 1_000L }
            }
            if (expiresAt != null && System.currentTimeMillis() > expiresAt) {
                throw IllegalStateException("Die Freigabe ist abgelaufen. Bitte den Abruf neu starten.")
            }
            _state.update { it.copy(syncChallenge = next, syncFetching = run.isFetching(), syncRetrying = false) }
        }
    }

    private suspend fun finishSync(summary: SyncSummary, vault: OwnVault?) {
        val connectionId = activeSyncConnectionId
        val source = activeSyncSource
        closeSync()
        recordSyncLog(
            vault, connectionId, source,
            if (summary.warnings.isEmpty()) CoreSyncLogOutcome.OK else CoreSyncLogOutcome.PARTIAL,
            summary.logMessage(), summary.transactionsImported,
        )
        _state.update {
            it.copy(
                syncBusy = false,
                syncChallenge = null,
                syncFetching = false,
                syncRetrying = false,
                // Die Meldung ist die Meldung des Kerns, nicht eine eigene Zählung.
                syncNotice = summary.notice(),
                syncWarnings = summary.warnings + summary.hints,
            )
        }
        // Ein manueller Abruf ist durchgegangen: die Bank liefert wieder, die SCA-Sperre des
        // Zeitplans endet (iOS `AppModel+Sync.swift`).
        if (vault != null && connectionId != null) {
            withContext(Dispatchers.IO) {
                try {
                    val key = AutoSync.scaBlockKey(connectionId)
                    val blockedAt = vault.getSetting(key)?.toLongOrNull()
                    if (blockedAt != null && blockedAt > 0) vault.setSetting(key, "")
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    // Der Abruf selbst war erfolgreich; die Sperre läuft sonst ab.
                }
            }
        }
        // Der Abruf hat Konten und Buchungen geschrieben: Speicherabzug und Bankliste (letzter
        // Abruf) gehören zusammen und kommen aus einem Lesevorgang.
        if (vault != null) runBankWrite("Abruf laden", vault) { }
    }

    private suspend fun failSync(e: Throwable) {
        val connectionId = activeSyncConnectionId
        val source = activeSyncSource
        val vault = ownVault
        closeSync()
        val message = e.message.orEmpty()
        val reason =
            if (message.contains("fints.product_id")) {
                // iOS `AppModel+Sync.swift`: nie der rohe Settings-Schlüssel — klare Anweisung.
                "Diese Version enthält keine FinTS-Produktregistrierung. Trage deine Registrierung " +
                    "in den Einstellungen ein oder baue mit dem Release-Skript."
            } else {
                errorText("Abruf", e)
            }
        recordSyncLog(vault, connectionId, source, CoreSyncLogOutcome.ERROR, reason, 0)
        _state.update {
            it.copy(
                syncBusy = false,
                syncChallenge = null,
                syncFetching = false,
                syncRetrying = false,
                error = reason,
            )
        }
    }

    private fun closeSync() {
        runCatching { activeSync?.close() }
        activeSync = null
        activeSyncConnectionId = null
    }

    /**
     * Gibt den laufenden Abruf ohne Frage an die Bank auf: eine Sperre oder ein toter ViewModel darf
     * keinen Abbruch melden, den er nie erhalten hat. Der Generationswechsel macht jede späte Antwort
     * dieses Laufs wirkungslos, der abgebrochene Job beendet die Warteschleife.
     */
    private fun retireSync() {
        syncGeneration++
        autoSyncTickJob?.cancel()
        autoSyncTickJob = null
        lastSync?.cancel()
        lastSync = null
        closeSync()
    }

    /**
     * 4.5: die Serienliste liegt nicht im Snapshot, sondern kommt aus `list_recurring`. Nach dem
     * Schreiben deshalb gezielt neu lesen (unter demselben Mutex wie der Schreibzugriff).
     * [target] ist die Turnusauswahl, gegen die [setRecurringInterval] vergleicht, solange Write
     * und Serienliste laufen (#3738 review).
     */
    private fun recurringWrite(
        what: String,
        target: Pair<String, String>? = null,
        write: (OwnVault) -> Unit,
    ) {
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update {
                it.copy(error = "$what fehlgeschlagen: Der eigene Tresor ist nicht geöffnet.")
            }
            return
        }
        val token = Any()
        synchronized(recurringPendingLock) {
            recurringPendingTarget = target
            recurringPendingToken = token
        }
        _state.update { it.copy(recurringPending = true) }
        lastWrite = viewModelScope.launch {
            try {
                val outcome = runWrite(what, vault, write = write)
                // Der Kern kann geschrieben haben, während das Snapshot-Lesen scheitert: die
                // Serienliste hat ihren eigenen Lesepfad und darf dann trotzdem neu geladen werden.
                if (outcome == WriteOutcome.Written || outcome == WriteOutcome.WrittenStaleSnapshot) {
                    loadRecurring()
                    // Erst mit der neuen Liste endet der Schreibvorgang: eine Auswahl, die noch
                    // gegen die alte Serie vergleicht, wird deshalb nicht mehr verworfen.
                    recurringLoad?.join()
                }
            } finally {
                var completed = false
                synchronized(recurringPendingLock) {
                    if (recurringPendingToken === token) {
                        recurringPendingToken = null
                        recurringPendingTarget = null
                        completed = true
                    }
                }
                if (completed) _state.update { it.copy(recurringPending = false) }
            }
        }
    }

    /** Die zur Buchung im aktuellen Snapshot passende Serie; bei überlappenden Beträgen die nächste. */
    private fun recurringSeriesForBooking(bookingId: String): CoreRecurringSeries? {
        val booking = _state.value.data.bookings.firstOrNull { it.id == bookingId } ?: return null
        if (booking.recurrenceKey.isEmpty()) return null
        return _state.value.recurring
            .filter { s ->
                s.baseKey == booking.recurrenceKey &&
                    (!s.amountSpecific ||
                        abs(booking.amountCents - s.amountCents) * 100 <= abs(s.amountCents) * 15)
            }
            .minByOrNull { s -> abs(booking.amountCents - s.amountCents) }
    }

    /**
     * 4.5: markiert die Serie einer Buchung als wiederkehrend oder stellt ihren Turnus um
     * (`mark_booking_recurring`). Der Kern speichert die Entscheidung; danach kommen Snapshot
     * und Serienliste aus dem Tresor zurück. [customDates] sind MM-DD-Daten und gelten nur für
     * [RecurrenceInterval.Custom]. Für eine betragsgebundene Unter-Serie wird die Entscheidung
     * über ihren `series_key` gespeichert, damit Geschwisterverträge unberührt bleiben.
     */
    fun markBookingRecurring(
        bookingId: String,
        interval: RecurrenceInterval,
        customDates: List<String> = emptyList(),
    ) {
        val id = bookingId.toLongOrNull()
        if (id == null) {
            _state.update {
                it.copy(error = "Als wiederkehrend markieren fehlgeschlagen: „$bookingId“ ist keine Kern-Id.")
            }
            return
        }
        val series = recurringSeriesForBooking(bookingId)
        recurringWrite("Als wiederkehrend markieren") { vault ->
            if (series?.amountSpecific == true) {
                vault.markSeriesRecurring(series.seriesKey, interval, customDates)
            } else {
                vault.markBookingRecurring(id, interval, customDates)
            }
        }
    }

    /**
     * Apple-Referenz `setRecurringInterval`: ändert den Turnus einer Serie; die letzte Buchung der
     * Serie trägt die manuelle Markierung. Der Vergleich sieht die noch laufende Auswahl, nicht
     * nur die alte Liste (#3738 review); eine betragsgebundene Serie speichert unter ihrem
     * eigenen `series_key`.
     */
    fun setRecurringInterval(series: CoreRecurringSeries, interval: RecurrenceInterval) {
        val pendingInterval = synchronized(recurringPendingLock) {
            recurringPendingTarget?.takeIf { it.first == series.seriesKey }?.second
        }
        if ((pendingInterval ?: series.interval) == interval.coreName) return
        if (series.lastBookingId <= 0L) {
            _state.update {
                it.copy(error = "Turnus ändern fehlgeschlagen: Für diese Serie ist keine Buchung bekannt.")
            }
            return
        }
        recurringWrite(
            "Turnus ändern",
            target = series.seriesKey to interval.coreName,
        ) { vault ->
            if (series.amountSpecific) {
                vault.markSeriesRecurring(series.seriesKey, interval)
            } else {
                vault.markBookingRecurring(series.lastBookingId, interval)
            }
        }
    }

    fun ignoreRecurring(seriesKey: String) =
        recurringWrite("Wiederkehrende Zahlung ignorieren") { it.ignoreRecurring(seriesKey) }

    fun resetRecurring(seriesKey: String) =
        recurringWrite("Automatische Erkennung wiederherstellen") { it.resetRecurring(seriesKey) }

    /** Liest die wiederkehrenden Zahlungen des Kerns (Geplant / Abos & Verträge). */
    fun loadRecurring() {
        val vault = ownVault?.takeIf { _state.value.vaultState == VaultState.Own }
        if (vault == null) {
            _state.update { it.copy(recurring = emptyList(), recurringError = null) }
            return
        }
        recurringLoad = viewModelScope.launch(Dispatchers.IO) {
            writeLock.withLock {
                synchronized(recipientLock) {
                    if (ownVault !== vault || _state.value.vaultState != VaultState.Own) return@launch
                    val read = runCatching { vault.listRecurring(emptyList()) }
                    read.onSuccess { rows ->
                        _state.update { it.copy(recurring = rows, recurringError = null) }
                    }.onFailure { e ->
                        _state.update { it.copy(recurringError = errorText("Wiederkehrende Zahlungen lesen", e)) }
                    }
                }
            }
        }
    }

    /** Liest den Händler-Schalter und die Listen des Kerns (Einstellungen › Händler). */
    fun loadMerchantSettings() {
        val vault = settingsVault()
        if (vault == null) {
            _state.update {
                it.copy(
                    merchantEnabled = false,
                    merchantBuiltin = emptyList(),
                    merchantCustomNames = emptyList(),
                    merchantError = "Die Händlererkennung liegt im eigenen Tresor. Im Demo-Modus gibt es keine Händlereinstellungen.",
                )
            }
            return
        }
        merchantLoad = viewModelScope.launch(Dispatchers.IO) {
            // Lesen und Veröffentlichen unter derselben Sperre wie Schreibzugriffe: sonst kann ein
            // alter Lesewert einen schon gespeicherten und angezeigten Schalter überschreiben.
            writeLock.withLock {
                if (ownVault !== vault || _state.value.vaultState != VaultState.Own) return@launch
                val read = runCatching { vault.merchantRecognition() }
                // Moduswechsel (Demo/Sperre) laufen unter recipientLock — Prüfung und
                // Veröffentlichung müssen atomar innerhalb derselben Sperre passieren.
                synchronized(recipientLock) {
                    if (ownVault !== vault || _state.value.vaultState != VaultState.Own) return@launch
                    read.onSuccess { r ->
                        _state.update {
                            it.copy(
                                merchantEnabled = r.enabled,
                                merchantBuiltin = r.builtin,
                                merchantCustomNames = r.customNames,
                                merchantError = null,
                            )
                        }
                    }.onFailure { e ->
                        _state.update { it.copy(merchantError = errorText("Händler lesen", e)) }
                    }
                }
            }
        }
    }

    /** Liest das Abrufprotokoll aus dem eigenen Tresor (#238). Demo hat keins. */
    fun loadSyncLog() {
        val vault = settingsVault()
        if (vault == null) {
            _state.update {
                it.copy(
                    syncLog = emptyList(),
                    syncLogError = "Das Abrufprotokoll liegt im eigenen Tresor. Im Demo-Modus gibt es keins.",
                )
            }
            return
        }
        syncLogLoad = viewModelScope.launch(Dispatchers.IO) {
            writeLock.withLock {
                if (ownVault !== vault || _state.value.vaultState != VaultState.Own) return@launch
                val read = runCatching {
                    vault.listSyncLog(
                        CoreSyncLogFilter(connectionId = null, onlyErrors = false, search = null, limit = 0u),
                    ).map(VaultSnapshotMapper::syncLogEntry)
                }
                synchronized(recipientLock) {
                    if (ownVault !== vault || _state.value.vaultState != VaultState.Own) return@launch
                    read.onSuccess { entries ->
                        _state.update { it.copy(syncLog = entries, syncLogError = null) }
                    }.onFailure { e ->
                        _state.update { it.copy(syncLogError = errorText("Abrufprotokoll lesen", e)) }
                    }
                }
            }
        }
    }

    /** Leert das Abrufprotokoll im eigenen Tresor; der Kern löscht alle Zeilen (#238). */
    /** Ein abgeschlossener Abruf schreibt genau eine Zeile — auch wenn das Protokoll Lesen scheitert. */
    private suspend fun recordSyncLog(
        vault: OwnVault?, connectionId: Long?, source: CoreSyncLogSource,
        outcome: CoreSyncLogOutcome, message: String, imported: Int,
    ) {
        if (vault == null || connectionId == null) return
        // Schreiben und Veröffentlichen unter demselben Lock wie `clearSyncLog`: sonst kann ein
        // Leeren dazwischen laufen und den frisch geschriebenen Eintrag wieder verdecken (#3670).
        writeLock.withLock {
            val written = withContext(Dispatchers.IO) {
                runCatching { vault.logSync(connectionId, source, outcome, message, imported) }
            }
            if (written.isSuccess) {
                synchronized(recipientLock) {
                    if (ownVault === vault && _state.value.vaultState == VaultState.Own) {
                        _state.update { it.copy(syncLogRevision = it.syncLogRevision + 1) }
                    }
                }
            }
        }
    }

    fun clearSyncLog() {
        val vault = settingsVault() ?: return
        viewModelScope.launch(Dispatchers.IO) {
            writeLock.withLock {
                if (ownVault !== vault || _state.value.vaultState != VaultState.Own) return@launch
                val written = runCatching { vault.clearSyncLog() }
                synchronized(recipientLock) {
                    if (ownVault !== vault || _state.value.vaultState != VaultState.Own) return@launch
                    written.onSuccess {
                        _state.update { it.copy(syncLog = emptyList(), syncLogError = null) }
                    }.onFailure { e ->
                        _state.update { it.copy(syncLogError = errorText("Abrufprotokoll leeren", e)) }
                    }
                }
            }
        }
    }

    /** Schaltet die Händlererkennung ein/aus und liest den neuen Stand aus dem Kern zurück. */
    fun setMerchantRecognitionEnabled(enabled: Boolean) {
        val vault = settingsVault() ?: return
        lastWrite = viewModelScope.launch {
            runMerchantWrite("Händlererkennung ändern", vault) { it.setMerchantRecognitionEnabled(enabled) }
        }
    }

    /** Schaltet einen mitgelieferten Händler ein/aus (Kern `set_builtin_merchant_enabled`). */
    fun setBuiltinMerchantEnabled(key: String, enabled: Boolean) {
        val vault = settingsVault() ?: return
        lastWrite = viewModelScope.launch {
            runMerchantWrite("Händler ändern", vault) { it.setBuiltinMerchantEnabled(key, enabled) }
        }
    }

    private suspend fun runMerchantWrite(what: String, vault: OwnVault, write: (OwnVault) -> Unit) =
        writeLock.withLock {
            _state.update { it.copy(saving = true, error = null, merchantError = null) }
            try {
                withContext(Dispatchers.IO) {
                    try {
                        write(vault)
                        val r = vault.merchantRecognition()
                        synchronized(recipientLock) {
                            if (ownVault === vault && _state.value.vaultState == VaultState.Own) {
                                _state.update {
                                    it.copy(
                                        saving = false,
                                        merchantEnabled = r.enabled,
                                        merchantBuiltin = r.builtin,
                                        merchantCustomNames = r.customNames,
                                    )
                                }
                            }
                        }
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: Exception) {
                        synchronized(recipientLock) {
                            if (ownVault === vault && _state.value.vaultState == VaultState.Own) {
                                _state.update { it.copy(saving = false, merchantError = errorText(what, e)) }
                            }
                        }
                    }
                }
            } finally {
                // `saving` gehört zur App, nicht zum Tresor: auch nach einem Moduswechsel darf
                // kein hängendes Flag die Schalter dauerhaft sperren.
                _state.update { it.copy(saving = false) }
            }
        }

    fun setOwnFintsId(own: Boolean) = _state.update { it.copy(useOwnFintsId = own) }
    /** Draft only — der eigentliche Schreibzugriff geschieht in `commitFintsProductId` (#1430). */
    fun setFintsProductId(id: String) = _state.update { it.copy(fintsProductId = id.trim()) }

    /** Eine Einstellung aus dem Katalog des Kerns (`set_setting`); ein leerer Wert löscht sie. */
    fun setVaultSetting(key: String, value: String) {
        val vault = settingsVault()
        if (vault == null) {
            _state.update { it.copy(error = "Einstellungen brauchen einen geöffneten Tresor.") }
            return
        }
        lastWrite = viewModelScope.launch {
            runSettingsWrite(
                "Einstellung speichern",
                vault,
                invalidateMerchantLogos = key == MERCHANT_ONLINE_LOGOS_KEY,
            ) { it.setSetting(key, value) }
        }
    }
    /** Liest eine Einstellung im Klartext — der einzige Weg an ein Geheimnis (`get_setting`). */
    suspend fun revealSetting(key: String): String = withContext(Dispatchers.IO) {
        val vault = settingsVault() ?: throw IllegalStateException("Kein Tresor geöffnet")
        vault.getSetting(key).orEmpty()
    }
    /** Der Tresor, in dem Einstellungen liegen können; `null` im Demo und auf dem Sperrbildschirm. */
    private fun settingsVault(): OwnVault? =
        ownVault?.takeIf { _state.value.vaultState == VaultState.Own }
    /**
     * Liest die Einstellungen des Tresors (#1430) — nach dem Öffnen und nach jedem Schreibzugriff.
     * Das Ergebnis gilt nur, solange derselbe Tresor offen ist (dieselbe Bindung wie [runWrite]).
     */
    private fun reloadSettings(vault: OwnVault) {
        settingsLoad = viewModelScope.launch {
            var attempts = 0
            while (true) {
                var done = false
                try {
                    writeLock.withLock {
                        if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own) {
                            done = true
                            return@withLock
                        }
                        val rows = withContext(ioDispatcher) {
                            Triple(
                                vault.listSettings().map(VaultSnapshotMapper::setting),
                                vault.fintsProductIdMode(),
                                vault.getSetting(COLLECTION_UNCERTAIN_KEY).orEmpty(),
                            )
                        }
                        if (cleared || ownVault !== vault || _state.value.vaultState != VaultState.Own) {
                            done = true
                            return@withLock
                        }
                        val persistedLocks = rows.third.split(',')
                            .map { it.trim() }.filter { it.isNotEmpty() }.toSet()
                        val newLocks = persistedLocks - _state.value.collectionUncertainAccountIds
                        synchronized(recipientLock) {
                            newLocks.forEach { noteUncertainLock(it) }
                            _state.update { old ->
                                val loaded = old.copy(
                                    settings = rows.first,
                                    useOwnFintsId = rows.second == FINTS_MODE_OWN,
                                    collectionUncertainAccountIds = old.collectionUncertainAccountIds + persistedLocks,
                                    collectionLocksLoaded = mandatesRead == mandatesOutdated,
                                )
                                loaded.copy(
                                    // On the false→true transition the stale "locks still loading"
                                    // placeholder gives way to the account's current state (including
                                    // a just-loaded fallback lock); unrelated collectionError stays.
                                    collectionError = if (!old.collectionLocksLoaded && loaded.collectionLocksLoaded) {
                                        collectionErrorAfterLocksLoaded(loaded)
                                    } else old.collectionError,
                                )
                            }
                        }
                        done = true
                    }
                    if (isCurrent(vault) && mandatesRead != mandatesOutdated) done = rereadMandates(vault)
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    if (ownVault === vault) {
                        _state.update {
                            it.copy(
                                error = errorText("Einstellungen lesen", e),
                                collectionLocksLoaded = false,
                            )
                        }
                    }
                }
                if (done) return@launch
                attempts++
                if (attempts >= 3) return@launch
                delay(1000L * attempts)
            }
        }
    }
    /** Replaces outdated mandates and releases the collection; files made from the old ones are dropped. */
    private suspend fun rereadMandates(vault: OwnVault): Boolean {
        // Whoever reads (also the return from the demo): the core notes an unclear collection only
        // when its session has ended. Not under the write lock, and another vault does not wait.
        interruptedDebit?.join()
        val reading = mandatesOutdated
        if (runWrite("Lastschriften laden", vault) { } != WriteOutcome.Written) return false
        mandatesRead = reading
        if (mandatesRead != mandatesOutdated) return false
        synchronized(recipientLock) {
            if (!isCurrent(vault) || _state.value.vaultState != VaultState.Own) return true
            builtCollection = null
            _state.update {
                val loaded = it.copy(
                    collectionLocksLoaded = true, collectionFiles = emptyList(), collectionDue = null,
                )
                loaded.copy(collectionError = collectionErrorAfterLocksLoaded(loaded))
            }
        }
        return true
    }
    /**
     * Ein Einstellungs-Schreibzugriff: derselbe Halter wie die übrigen Schreibzugriffe, aber ohne
     * Snapshot-Reload — Einstellungen stehen nicht im Speicherabzug, nur die Liste wird neu gelesen.
     */
    private suspend fun runSettingsWrite(
        what: String,
        vault: OwnVault,
        invalidateMerchantLogos: Boolean = false,
        write: (OwnVault) -> Unit,
    ) =
        writeLock.withLock {
            _state.update { it.copy(saving = true, error = null) }
            withContext(Dispatchers.IO) {
                try {
                    write(vault)
                    if (invalidateMerchantLogos) {
                        // Der Sitzungs-Cache ist nur eine Abkürzung vor `fetch_logo`; ändert
                        // sich der Online-Logos-Anbieter (insbesondere auf „off"), muss er
                        // verfallen, sonst überlebt ein altes Logo die Einstellung (#940).
                        // Das geschieht sofort nach dem erfolgreichen Write und unabhängig
                        // vom anschließenden Lesen: scheitert `listSettings()`/`fintsProductIdMode()`,
                        // darf das alte Logo trotzdem nicht im Cache oder Zustand überleben.
                        synchronized(recipientLock) {
                            if (ownVault === vault) {
                                merchantLogoCache.clear()
                                invalidateMerchantLogoLocked()
                                _state.update {
                                    it.copy(
                                        merchantLogo = null,
                                        merchantSettingsRevision = it.merchantSettingsRevision + 1,
                                    )
                                }
                            }
                        }
                    }
                    val settings = vault.listSettings().map(VaultSnapshotMapper::setting)
                    val mode = vault.fintsProductIdMode()
                    if (ownVault === vault) {
                        _state.update {
                            it.copy(
                                saving = false,
                                settings = settings,
                                useOwnFintsId = mode == FINTS_MODE_OWN,
                            )
                        }
                    }
                } catch (e: kotlinx.coroutines.CancellationException) {
                    throw e
                } catch (e: Exception) {
                    _state.update { it.copy(saving = false, error = errorText(what, e)) }
                }
            }
        }

    /** Wahr, wenn dieser Bau GiroCrabs FinTS-Registrierung eingebettet hat (Kern-FFI). */
    val fintsBuiltinAvailable: Boolean =
        runCatching { fintsBuiltinProductIdAvailable() }.getOrDefault(false)

    init {
        _state.update { it.copy(fintsBuiltinAvailable = fintsBuiltinAvailable) }
    }

    /**
     * Nimmt die eigene FinTS-Produktregistrierung in den Tresor auf (iOS `OwnProductIDField.commit`):
     * ein leerer Eintrag ändert nichts (die gespeicherte Nummer wird nie angezeigt oder versehentlich
     * gelöscht), ein gefüllter speichert `fints.product_id` und schaltet auf `own`.
     */
    fun commitFintsProductId() {
        val value = _state.value.fintsProductId.trim()
        if (value.isEmpty()) return
        val vault = ownVault
        if (vault == null || _state.value.vaultState != VaultState.Own) {
            _state.update { it.copy(error = "Die FinTS-Registrierung braucht einen offenen Tresor.") }
            return
        }
        // Unter lastWrite: die Tests warten darauf wie auf jeden anderen Schreibzugriff, und ein
        // laufender Abruf/Schreibzugriff bleibt über `activeSync`/`saving` sichtbar.
        lastWrite = viewModelScope.launch {
            try {
                writeLock.withLock {
                    withContext(Dispatchers.IO) {
                        vault.setSetting("fints.product_id", value)
                        vault.setFintsProductIdMode("own")
                    }
                }
                // iOS `OwnProductIDField`: das getippte Feld wird geleert — die Nummer wird nie
                // im Klartext angezeigt, auch nicht nach dem Speichern.
                if (ownVault === vault) {
                    _state.update { it.copy(fintsProductId = "") }
                }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                // Nur in den Tresor schreiben, für den der Lauf lief: ein dazwischen adoptierter
                // Tresor erbt den Fehler nicht (gleiches Muster wie `runWrite`).
                if (ownVault === vault) {
                    _state.update { it.copy(error = errorText("FinTS-Registrierung speichern", e)) }
                }
            }
        }
    }

    // ---- Derived values ----

    fun category(id: String?): Category? = id?.let { i -> _state.value.data.categories.firstOrNull { it.id == i } }
    fun account(id: String): Account? = _state.value.data.accounts.firstOrNull { it.id == id }

    /** Sum of expenses per category (cents, positive) for the current scope + filter. */
    fun spendingByCategory(): Map<String?, Long> =
        filterBookings(_state.value).filter { it.amountCents < 0 }
            .groupBy { it.categoryId }
            .mapValues { (_, v) -> -v.sumOf { it.amountCents } }

    /**
     * Net worth in [currency] — only that currency, because balances of different currencies are
     * not converted anywhere in the vault. Adding them would produce a number without a unit.
     */
    fun netWorthCents(currency: String = _state.value.data.primaryCurrency()): Long {
        val d = _state.value.data
        val counted = d.accounts.filter {
            !it.hidden && it.effectiveInTotal && it.currency.ifBlank { "EUR" } == currency
        }
        val countedIds = counted.map { it.id }.toSet()
        // A tangible asset whose account is counted is already inside that account's balance; only
        // assets of **uncounted** accounts (excluded, hidden or absent) never were, and only those
        // without any account at all are added on top (#1429).
        val allIds = d.accounts.map { it.id }.toSet()
        val looseAssets = d.assets.filter { it.accountId.isBlank() || it.accountId !in allIds }
        // A manual loan is an account whose balance already is the outstanding debt. Its record is
        // the progress behind that figure, so it counts only when that account is missing from the
        // snapshot (`allIds`, not `countedIds`): a loan account the user excluded — hidden,
        // effectiveInTotal = false, another currency — keeps its debt out of the total too, instead of
        // sneaking it back in through the record. Same predicate as the Kredite bucket.
        val looseLoans = d.loans.filter { it.accountId !in allIds }
        return counted.sumOf { it.balanceCents } + looseAssets.sumOf { it.valueCents } -
            looseLoans.sumOf { it.remainingCents }
    }

    companion object {
        /**
         * How many bookings the editor's preview asks the core for. The editor shows the first few;
         * the count is what the user reads, and nobody scrolls 10 000 rows in a dialog (#1880).
         */
        const val PREVIEW_LIMIT = 200

        /** Höchstzahl entschlüsselter Beleg-Vorschauen im Cache; ältere werden zuerst gelöscht. */
        private const val MAX_RETAINED_PREVIEWS = 8

        /** Schlüssel der eigenen FinTS-Produkt-ID im Kern (`connectors::fints::product_id::OWN_KEY`). */
        const val FINTS_PRODUCT_ID_KEY = "fints.product_id"

        /** Kern-Schlüssel des Online-Logo-Anbieters; `off` schaltet auch den Sitzungs-Cache ab. */
        private const val MERCHANT_ONLINE_LOGOS_KEY = "merchants.online_logos"
        const val COLLECTION_UNCERTAIN_KEY = "collection.uncertain"

        /** `fints_product_id_mode`, wenn die eigene Registrierung gewählt ist. */
        private const val FINTS_MODE_OWN = "own"

        /**
         * Obergrenze für eine Tresordatei beim Zusammenführen — unabhängig von der
         * Import-Grenze für Buchungsdateien (25 MB), da ein eigener Tresor mit Jahren
         * von Buchungen und Dokumenten deutlich größer sein kann.
         */
        private const val MAX_MERGE_VAULT_BYTES: Long = 512L * 1024L * 1024L

        fun filterBookings(s: AppUiState): List<Booking> {
            val ids = s.scopedAccountIds
            val f = s.filter
            val intent = SearchQueryParser.analyze(s.search, s.data.categories)
            val keyword = if (intent.categoryId != null && f.categoryId != intent.categoryId) {
                SearchQueryParser.literalSearchTerm(s.search)
            } else {
                intent.keyword
            }
            val q = keyword.trim()
            val categoryId = f.categoryId
            return s.data.bookings.asSequence()
                .filter { it.accountId in ids }
                .filter { b ->
                    when (f.direction) {
                        Direction.Any -> true
                        Direction.Income -> b.amountCents > 0
                        Direction.Expense -> b.amountCents < 0
                    }
                }
                .filter { f.minCents == null || kotlin.math.abs(it.amountCents) >= f.minCents }
                .filter { f.maxCents == null || kotlin.math.abs(it.amountCents) <= f.maxCents }
                .filter {
                    categoryId == null || it.categoryId == categoryId ||
                        // Der Kern nullt die Kategorie der Buchung, sobald sie Splitteile hat
                        // (#3148); der Filter muss wie der Kern einen passenden Teil zählen lassen.
                        it.splits.any { part -> part.categoryId == categoryId }
                }
                .filter { f.tagId == null || f.tagId in it.tagIds }
                .filter { !f.uncategorizedOnly || it.categoryId == null }
                .filter { f.from == null || !it.bookingDate.isBefore(f.from) }
                .filter { f.to == null || !it.bookingDate.isAfter(f.to) }
                .filter { b ->
                    SearchQueryParser.matches(
                        q,
                        listOf(
                            b.counterparty, b.purpose, b.note, b.reference.orEmpty(),
                            b.merchantName, b.bookingText, b.paymentMethod, b.counterpartyIban,
                            b.merchantDomain,
                        ),
                    )
                }
                .map { b ->
                    // Der Kernwert der gefilterten Abfrage ersetzt den Snapshot-Wert, solange ein
                    // Kategorie-/Tag-Filter aktiv ist; fehlt die Zeile, bleibt `shownCents` null (#3148).
                    val shown = s.splitShownCents
                    if (shown != null) b.copy(shownCents = shown[b.id]) else b
                }
                .sortedByDescending { it.bookingDate }
                .toList()
        }
    }
}

/** What applying a rule left alone, as "3 gesplittet, 1 schon kategorisiert" (#2376); null without any. */
internal fun ruleSkipSummary(s: CoreRuleSkips): String? =
    listOfNotNull(
        s.archivedAccount.takeIf { it > 0u }?.let { "$it in archivierten Konten" },
        s.split.takeIf { it > 0u }?.let { "$it gesplittet" },
        s.alreadyApplied.takeIf { it > 0u }?.let { "$it schon durch diese Regel zugeordnet" },
        s.alreadyCategorized.takeIf { it > 0u }?.let { "$it schon kategorisiert" },
        s.higherPriority.takeIf { it > 0u }?.let { "$it durch eine Regel mit höherer Priorität" },
    ).takeIf { it.isNotEmpty() }?.joinToString(", ")

/**
 * Lightweight fallback suggestions for Demo mode (no native vault handle): matches uncategorized
 * bookings against earlier categorized bookings of the same counterparty or similar purpose words.
 */
internal fun computeDemoCategorySuggestions(bookings: List<Booking>): Map<String, BookingCategorySuggestion> {
    val categorized = bookings.filter { it.categoryId != null && it.splits.isEmpty() }
    if (categorized.isEmpty()) return emptyMap()
    val result = LinkedHashMap<String, BookingCategorySuggestion>()
    for (b in bookings) {
        if (b.categoryId != null || b.splits.isEmpty().not()) continue
        val cp = b.counterparty.trim().lowercase()
        val sameDirection = categorized.filter { it.id != b.id && (it.amountCents >= 0) == (b.amountCents >= 0) }
        val sameMerchant = if (cp.isEmpty()) emptyList() else {
            sameDirection.filter { it.counterparty.trim().lowercase() == cp }
        }
        val (pool, basis) = if (sameMerchant.isNotEmpty()) {
            sameMerchant to CategorySuggestionBasis.Merchant
        } else {
            val words = b.purpose.lowercase().split(Regex("\\W+")).filter { it.length >= 4 }.toSet()
            val similar = if (words.isEmpty()) emptyList() else sameDirection.filter { o ->
                o.purpose.lowercase().split(Regex("\\W+")).any { it in words }
            }
            similar to CategorySuggestionBasis.Similar
        }
        val best = pool.groupingBy { it.categoryId!! }.eachCount().maxByOrNull { it.value } ?: continue
        result[b.id] = BookingCategorySuggestion(
            bookingId = b.id,
            categoryId = best.key,
            basis = basis,
            support = best.value,
            considered = pool.size,
        )
    }
    return result
}


/** Maximale Länge eines Dateinamen-Segments auf ext4/F2FS/APFS/NTFS in Bytes. */
private const val MAX_PREVIEW_FILE_NAME_BYTES = 255

internal fun extensionForMime(mimeType: String): String = when {
    mimeType == "application/pdf" -> "pdf"
    mimeType == "image/png" -> "png"
    mimeType == "image/jpeg" || mimeType == "image/jpg" -> "jpg"
    mimeType == "image/webp" -> "webp"
    else -> "bin"
}

/**
 * Baut den Vorschau-Dateinamen mit Id, laufbezogener UUID und bereinigtem Basenamen. Der
 * Basename wird so gekürzt, dass der vollständige Name 255 Bytes nicht überschreitet: sonst
 * scheitert das Anlegen im Cache mit `ENAMETOOLONG`. Alle Bestandteile sind ASCII, daher
 * entspricht die Zeichenlänge der Byte-Länge. Die UUID bleibt erhalten, damit parallele
 * Vorschauen sich nicht gegenseitig überschreiben.
 */
internal fun previewDocumentFileName(
    docId: Long,
    fileName: String,
    mimeType: String,
    uuid: String,
): String {
    val safeName = fileName.ifBlank { "beleg-$docId" }.replace(Regex("[^A-Za-z0-9._-]"), "_")
    val extension = safeName.substringAfterLast('.', "").takeIf { it.isNotBlank() }
        ?: extensionForMime(mimeType)
    val ext = extension.take(16)
    val prefix = "$docId-$uuid-"
    val maxBase = (MAX_PREVIEW_FILE_NAME_BYTES - prefix.length - 1 - ext.length).coerceAtLeast(1)
    val base = safeName.substringBeforeLast('.').take(maxBase).trimEnd('.').ifEmpty { "beleg" }
    return "$prefix$base.$ext"
}


/**
 * Schreibt eine Vorschau und löscht die Zieldatei bei jedem Fehler — auch wenn erst ein Teil
 * geschrieben wurde. [write] ist injizierbar, damit der Teilschreibfehler im JVM-Test nachgestellt
 * werden kann.
 */
internal fun writePreviewFile(target: File, write: (File) -> Unit) {
    try {
        write(target)
    } catch (e: Throwable) {
        // Auch ein Fehler nach Teilschreiben lässt keine halbe Datei zurück.
        runCatching { target.delete() }
        throw e
    }
}
/**
 * Updates non-split bookings in [data] matching [targetIds] and returns the updated snapshot
 * together with the exact IDs that were updated (split bookings stay untouched and unwritten).
 */
internal fun applyBatchCategoryToSnapshot(
    data: VaultSnapshot,
    targetIds: Set<String>,
    categoryId: String?,
): Pair<VaultSnapshot, Set<String>> {
    val writtenIds = LinkedHashSet<String>()
    val updatedBookings = data.bookings.map { booking ->
        if (booking.id in targetIds && booking.splits.isEmpty()) {
            writtenIds += booking.id
            booking.copy(categoryId = categoryId, categoryByRule = false)
        } else {
            booking
        }
    }
    return data.copy(bookings = updatedBookings) to writtenIds
}

/**
 * Writes categories for [uniqueIds], skipping split bookings and recording only IDs whose write
 * actually succeeded into [writtenIds] so failed or skipped IDs remain selected for retry.
 */
internal fun writeBatchCategoriesCollecting(
    uniqueIds: List<String>,
    writtenIds: MutableSet<String>,
    isSplit: (String) -> Boolean,
    writeOne: (String) -> Unit,
) {
    var firstFailure: Exception? = null
    for (id in uniqueIds) {
        try {
            if (!isSplit(id)) {
                writeOne(id)
                writtenIds += id
            }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (firstFailure == null) firstFailure = e
        }
    }
    firstFailure?.let { throw it }
}

/**
 * Entscheidet, ob eine während des Schreibens veränderte Sitzung die fertige Vorschau noch
 * übernehmen darf. Ein Datenschutzwechsel erhöht [previewGen]; auch ein kurzes An- und Ausschalten
 * verwirft den Lauf dadurch, selbst wenn der Zustand danach wieder passt.
 */
internal fun previewWriteAccepted(
    cleared: Boolean,
    ownVaultMatches: Boolean,
    ownVaultOpen: Boolean,
    privacyMode: Boolean,
    backgroundLocked: Boolean,
    previewGenAtStart: Int,
    previewGen: Int,
): Boolean =
    !cleared && ownVaultMatches && ownVaultOpen && !privacyMode && !backgroundLocked &&
        previewGenAtStart == previewGen

/** Wie lange eine an einen externen Viewer übergebene Vorschau als in Nutzung gilt. */
internal const val PREVIEW_LEASE_TTL_MS = 60 * 60 * 1000L

/** Datei im App-Cache mit Dateinamen und Zeitpunkt der aktiven Viewer-Freigaben. */
private const val PREVIEW_LEASE_FILE = ".preview-in-use"

/** Präfix und Endung der zwischengespeicherten SAF-Belegimporte im Cache-Wurzelordner. */
private const val STAGED_IMPORT_PREFIX = "beleg-"
private const val STAGED_IMPORT_SUFFIX = ".import"

/** Eine Freigabe bleibt gültig, solange ihr Alter die Frist nicht erreicht (Uhrenrücklauf schützt). */
internal fun previewLeaseActive(sharedAtMs: Long, nowMs: Long, ttlMs: Long): Boolean =
    nowMs - sharedAtMs < ttlMs

/**
 * Freigaben nach der Rückkehr in den Vordergrund: frische bleiben erhalten, weil die Rückkehr
 * nicht bedeutet, dass der externe Viewer die URI nicht mehr liest; nur abgelaufene fallen weg.
 */
internal fun previewLeasesAfterForeground(
    inUse: Map<File, Long>,
    nowMs: Long,
    ttlMs: Long = PREVIEW_LEASE_TTL_MS,
): Map<File, Long> = inUse.filterValues { previewLeaseActive(it, nowMs, ttlMs) }

/** Liest das Zeilenformat `Dateiname<TAB>Zeitpunkt`; kaputte Zeilen werden verworfen. */
internal fun decodePreviewLeases(text: String): Map<String, Long> =
    text.lineSequence().mapNotNull { line ->
        val tab = line.lastIndexOf('\t')
        if (tab <= 0) return@mapNotNull null
        val sharedAt = line.substring(tab + 1).toLongOrNull() ?: return@mapNotNull null
        val name = line.substring(0, tab)
        if (name.isBlank()) null else name to sharedAt
    }.toMap()

/**
 * Älteste nicht in Nutzung befindliche Vorschauen, die über [maxRetained] hinausgehen.
 * Eine Datei in [inUse] wird nie als Opfer genannt, auch wenn die Liste dadurch länger bleibt;
 * nach Freigabe räumt der nächste Aufruf sie ab. Reine Entscheidungshilfe, damit die Regel
 * ohne Android-Viewer im JVM-Test prüfbar ist.
 */
internal fun previewEvictionVictims(
    files: Collection<File>,
    inUse: Set<File>,
    maxRetained: Int,
): List<File> {
    var excess = files.size - maxRetained
    if (excess <= 0) return emptyList()
    val victims = mutableListOf<File>()
    for (file in files) {
        if (excess <= 0) break
        if (file in inUse) continue
        victims += file
        excess--
    }
    return victims
}

/**
 * SAF-DISPLAY_NAME bzw. letztes Pfadsegment ist unvertraute Eingabe: nur ein einzelner
 * Dateiname ohne Verzeichnisbestandteile darf an den Kern-Import gehen (#3670 review).
 */
fun safeDocumentFileName(raw: String?): String =
    raw?.substringAfterLast('/')?.substringAfterLast('\\')?.trim()
        ?.takeIf { it.isNotBlank() && it != "." && it != ".." }
        ?: "beleg"

/**
 * Removes only [writtenIds] from the active selection (and from suggestions when assigning a
 * non-null category), preserving unprocessed split bookings and failed writes.
 */
internal fun applyBatchCategoryOutcome(
    selectedBookingIds: Set<String>,
    categorySuggestions: Map<String, BookingCategorySuggestion>,
    writtenIds: Set<String>,
    categoryId: String?,
): Pair<Set<String>, Map<String, BookingCategorySuggestion>> {
    val remainingSelected = selectedBookingIds - writtenIds
    val updatedSuggestions = if (categoryId != null) {
        categorySuggestions - writtenIds
    } else {
        categorySuggestions
    }
    return remainingSelected to updatedSuggestions
}

/** Copies the directory structure written by the core into a SAF document tree. */
private fun copyDocumentTree(resolver: ContentResolver, treeUri: Uri, source: File): Int {
    val rootId = DocumentsContract.getTreeDocumentId(treeUri)
    val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootId)
    return copyTreeDirectory(resolver, treeUri, rootUri, source)
}

private fun copyTreeDirectory(
    resolver: ContentResolver,
    treeUri: Uri,
    parentUri: Uri,
    source: File,
): Int {
    var count = 0
    val children = source.listFiles()?.sortedBy { it.name } ?: return 0
    for (child in children) {
        if (child.isDirectory) {
            val target = findTreeChild(
                resolver, treeUri, parentUri, child.name, DocumentsContract.Document.MIME_TYPE_DIR,
            ) ?: DocumentsContract.createDocument(
                resolver, parentUri, DocumentsContract.Document.MIME_TYPE_DIR, child.name,
            ) ?: throw IOException("Ordner ${child.name} konnte nicht angelegt werden")
            count += copyTreeDirectory(resolver, treeUri, target, child)
        } else if (child.isFile) {
            val mime = java.net.URLConnection.guessContentTypeFromName(child.name)
                ?: "application/octet-stream"
            val target = findTreeChild(resolver, treeUri, parentUri, child.name, mime)
                ?: DocumentsContract.createDocument(resolver, parentUri, mime, child.name)
                ?: throw IOException("Datei ${child.name} konnte nicht angelegt werden")
            resolver.openOutputStream(target, "wt")?.use { output ->
                child.inputStream().use { it.copyTo(output) }
            } ?: throw IOException("Datei ${child.name} konnte nicht geschrieben werden")
            count++
        }
    }
    return count
}

private fun findTreeChild(
    resolver: ContentResolver,
    treeUri: Uri,
    parentUri: Uri,
    name: String,
    mime: String,
): Uri? {
    val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(
        treeUri, DocumentsContract.getDocumentId(parentUri),
    )
    val projection = arrayOf(
        DocumentsContract.Document.COLUMN_DOCUMENT_ID,
        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
        DocumentsContract.Document.COLUMN_MIME_TYPE,
    )
    resolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
        while (cursor.moveToNext()) {
            if (cursor.getString(1) != name) continue
            val foundMime = cursor.getString(2)
            if (foundMime != mime) {
                throw IOException("Ziel enthält bereits „$name“ mit anderem Typ")
            }
            return DocumentsContract.buildDocumentUriUsingTree(treeUri, cursor.getString(0))
        }
    }
    return null
}

/**
 * The bank stopped waiting for the approval of an already submitted direct debit (#4080). The
 * order may still have been accepted, so `failDebitRun` must not tell the user to restart a
 * transfer or offer the same files again.
 */
private class DebitApprovalExpired(
    val cancelOutcome: TransferCancel?,
) : IllegalStateException("Die Freigabe des Einzugs ist abgelaufen.")

/**
 * Notice for an expired or unconfirmed approval of a submitted direct debit (#4080). Separates
 * confirmed files, the submitted file whose status is unclear, and files never sent: expiry of
 * file 2's approval does not mean "the remaining files were not sent".
 */
internal fun debitApprovalNotice(
    expired: Boolean,
    outcome: TransferCancel?,
    done: Int = 0,
    total: Int = 0,
    refusalMessage: String? = null,
): String {
    val head = when {
        // The bank already accepted the order: do not also call its status unclear (#4098 review).
        outcome is TransferCancel.Failed -> buildString {
            if (expired) append("Die Freigabe des Einzugs ist abgelaufen. ")
            append("Der Einzug konnte nicht abgebrochen werden. Bitte nicht erneut einreichen.")
        }
        expired -> "Die Freigabe des Einzugs ist abgelaufen. Ob die Bank den Einzug angenommen hat, ist unklar."
        refusalMessage != null -> refusalMessage
        outcome is TransferCancel.Pending ->
            "Die Bank hat den Abbruch angenommen, zeigt den Auftrag aber noch offen."
        else -> "Der Einzug kann bei der Bank schon freigegeben sein."
    }
    val reason = when (outcome) {
        is TransferCancel.Pending -> outcome.reason
        is TransferCancel.Unknown -> outcome.reason
        is TransferCancel.Failed -> outcome.reason
        else -> null
    }?.trim()?.takeIf { it.isNotEmpty() && it !in head }
    val breakdown = buildList {
        if (total > 0 && done > 0) add("$done von $total Dateien wurden bereits eingereicht.")
        if (total > done) {
            add(if (outcome is TransferCancel.Failed) {
                "Datei ${done + 1} von $total wurde eingereicht und von der Bank angenommen."
            } else {
                "Datei ${done + 1} von $total wurde eingereicht, ihr Status ist unklar."
            })
            val unsent = total - done - 1
            when {
                unsent == 1 -> add("Die letzte Datei wurde nicht gesendet.")
                unsent > 1 -> add("Die übrigen $unsent Dateien wurden nicht gesendet.")
            }
        }
    }
    val tail = if (outcome is TransferCancel.Failed || refusalMessage != null) null
    else "Bitte im Online-Banking prüfen und den Einzug nicht erneut einreichen."
    return (listOfNotNull(head, reason) + breakdown + listOfNotNull(tail)).joinToString(" ")
}
