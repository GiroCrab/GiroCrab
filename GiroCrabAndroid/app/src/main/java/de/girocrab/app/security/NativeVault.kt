package de.girocrab.app.security

import de.girocrab.app.model.AssetPriceRefresh
import de.girocrab.app.model.AssetHistoryPoint
import de.girocrab.app.model.BookingCategorySuggestion
import de.girocrab.app.model.BookingsPaging
import de.girocrab.app.model.DocumentFilter
import de.girocrab.app.model.DocumentInfo
import de.girocrab.app.model.CategorySuggestionBasis
import de.girocrab.app.model.FlowTotals
import de.girocrab.app.model.MerchantHistory
import de.girocrab.app.model.MerchantTally
import de.girocrab.app.model.RecurrenceInterval
import de.girocrab.app.model.RestorePreview
import de.girocrab.app.model.MandateScheme
import de.girocrab.app.model.CategoryRole
import de.girocrab.app.model.CategoryRoleChoice
import de.girocrab.app.model.ConnectionStatus
import de.girocrab.app.model.CoreCategoryBudgetProgress
import de.girocrab.app.model.CoreKpiShare
import de.girocrab.app.model.CryptoRefreshResult
import de.girocrab.app.model.CryptoPositionRow
import de.girocrab.app.model.SavingsPlanRow
import de.girocrab.app.model.SecurityTransactionRow
import de.girocrab.app.model.ValuePositionRow
import de.girocrab.app.model.TangibleAsset
import de.girocrab.app.model.HoldingClassificationRow
import de.girocrab.app.model.DepotValuePoint
import de.girocrab.app.model.WealthHistoryPointRow
import de.girocrab.app.model.CurrencyWealthHistoryRow
import de.girocrab.app.model.TanMethod
import de.girocrab.app.model.UserGroup
import de.girocrab.app.model.VaultSnapshot
import de.girocrab.app.model.VaultSnapshotMapper
import java.io.File
import java.lang.reflect.InvocationTargetException
import java.lang.reflect.Method
import java.time.LocalDate
import kotlin.coroutines.Continuation
import kotlin.coroutines.intrinsics.COROUTINE_SUSPENDED
import kotlin.coroutines.resume
import kotlinx.coroutines.suspendCancellableCoroutine
import uniffi.girocrab_core.Account as CoreAccount
import uniffi.girocrab_core.AccountKind as CoreAccountKind
import uniffi.girocrab_core.AssetItem as CoreAssetItem
import uniffi.girocrab_core.AssetPriceRefresh as CoreAssetPriceRefresh
import uniffi.girocrab_core.DailyBalance as CoreDailyBalance
import uniffi.girocrab_core.Mandate as CoreMandate
import uniffi.girocrab_core.ManualLoan as CoreManualLoan
import uniffi.girocrab_core.ManualBookingSetup as CoreManualBookingSetup
import uniffi.girocrab_core.LoanSetup as CoreLoanSetup
import uniffi.girocrab_core.StandingOrderInfo as CoreStandingOrder
import uniffi.girocrab_core.PlannedPayment as CorePlannedPayment
import uniffi.girocrab_core.BankConnection as CoreBankConnection
import uniffi.girocrab_core.ConnectionStatus as CoreConnectionStatus
import uniffi.girocrab_core.Booking as CoreBooking
import uniffi.girocrab_core.BookingCursor as CoreCursor
import uniffi.girocrab_core.BookingFilter as CoreFilter
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.ConnectorKind as CoreConnector
import uniffi.girocrab_core.FinTsTanFunction as CoreTanFunction
import uniffi.girocrab_core.AccountGroup as CoreGroup
import uniffi.girocrab_core.BookingPage as CorePage
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.CategoryBudgetStatus as CoreCategoryBudgetStatus
import uniffi.girocrab_core.CategorySuggestion as CoreCategorySuggestion
import uniffi.girocrab_core.SuggestionBasis as CoreSuggestionBasis
import uniffi.girocrab_core.BookingKpiShare as CoreBookingKpiShare
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.SelectionFlow as CoreSelectionFlow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.RecurrenceInterval as CoreRecurrenceInterval
import uniffi.girocrab_core.RestorePreview as CoreRestorePreview
import uniffi.girocrab_core.Holding as CoreHolding
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleSkips as CoreRuleSkips
import uniffi.girocrab_core.SettingEntry as CoreSettingEntry
import uniffi.girocrab_core.SyncLogEntry as CoreSyncLogEntry
import uniffi.girocrab_core.SyncLogFilter as CoreSyncLogFilter
import uniffi.girocrab_core.SyncLogOutcome as CoreSyncLogOutcome
import uniffi.girocrab_core.SyncLogSource as CoreSyncLogSource
import uniffi.girocrab_core.Tag as CoreTag
import uniffi.girocrab_core.UserGroup as CoreUserGroup
import uniffi.girocrab_core.TransactionSplit as CoreSplit
import uniffi.girocrab_core.TransactionSplitInput as CoreSplitInput
import uniffi.girocrab_core.CancelOutcome as CoreCancelOutcome
import uniffi.girocrab_core.Challenge as CoreChallenge
import uniffi.girocrab_core.ChallengeKind as CoreChallengeKind
import uniffi.girocrab_core.PayeeCheck as CorePayeeCheck
import uniffi.girocrab_core.PayeeMatch as CorePayeeMatch
import uniffi.girocrab_core.SepaTransferRequest as CoreTransferRequest
import uniffi.girocrab_core.StandingOrderAction as CoreStandingOrderAction
import uniffi.girocrab_core.StandingOrderRequest as CoreStandingOrderRequest
import uniffi.girocrab_core.TransferTemplate as CoreTransferTemplate
import uniffi.girocrab_core.BatchPaymentInput as CoreBatchPaymentInput
import uniffi.girocrab_core.BatchTransferRequest as CoreBatchTransferRequest
import uniffi.girocrab_core.CollectionItem as CoreCollectionItem
import uniffi.girocrab_core.DebitFile as CoreDebitFile
import uniffi.girocrab_core.DirectDebitRequest as CoreDirectDebitRequest
import uniffi.girocrab_core.MandateScheme as CoreMandateScheme
import uniffi.girocrab_core.TransferOutcome as CoreTransferOutcome
import uniffi.girocrab_core.TransferSession as CoreTransferSession
import uniffi.girocrab_core.TransferStep as CoreTransferStep
import uniffi.girocrab_core.SyncSession as CoreSyncSession
import uniffi.girocrab_core.SyncStep as CoreSyncStep
import uniffi.girocrab_core.SyncSummary as CoreSyncSummary
import uniffi.girocrab_core.MerchantHistory as CoreMerchantHistory
import uniffi.girocrab_core.MerchantStats as CoreMerchantStats
import uniffi.girocrab_core.MergeStats as CoreMergeStatsRecord
import uniffi.girocrab_core.DocumentInfo as CoreDocumentInfo
import uniffi.girocrab_core.DocumentFilter as CoreDocumentFilter
import uniffi.girocrab_core.SavingsPlan as CoreSavingsPlan
import uniffi.girocrab_core.SecurityTransaction as CoreSecurityTransaction
import uniffi.girocrab_core.ValuePosition as CoreValuePosition
import uniffi.girocrab_core.SecurityDirection as CoreSecurityDirection
import uniffi.girocrab_core.DepotValuePoint as CoreDepotValuePoint
import uniffi.girocrab_core.CryptoPosition as CoreCryptoPosition
import uniffi.girocrab_core.CryptoPriceRefresh as CoreCryptoPriceRefresh
import uniffi.girocrab_core.WealthHistoryPoint as CoreWealthHistoryPoint
import uniffi.girocrab_core.CurrencyWealthHistory as CoreCurrencyWealthHistory
import uniffi.girocrab_core.InvestmentDashboard as CoreInvestmentDashboard
import uniffi.girocrab_core.AssetItemSetup as CoreAssetItemSetup
import uniffi.girocrab_core.AssetInterpolation as CoreAssetInterpolation
import uniffi.girocrab_core.ClassifiedAsset as CoreClassifiedAsset
import uniffi.girocrab_core.AssetClass as CoreAssetClass
import uniffi.girocrab_core.InstrumentKind as CoreInstrumentKind

/**
 * Handle on an open vault of `girocrab-core`, reached through the UniFFI bindings.
 *
 * Reading data stays in Rust: this type only exposes what the Kotlin side needs to prove it
 * really opened the vault (account count and names) until the snapshot mapper from #1429 (3.1)
 * arrives. Nothing here re-implements core logic.
 *
 * Every member throws when the call cannot be made. Returning `0` or an empty list on a failed
 * reflection call would make "no accounts" and "the binding could not be reached" look identical —
 * and a test asserting zero would then always pass.
 */
/** Bundled merchant as the recognition settings show it (core `BuiltinMerchant`). */
data class CoreBuiltinMerchant(val key: String, val name: String, val enabled: Boolean)

/** Master switch and lists of the core's merchant recognition (`MerchantRecognition`). */
data class CoreMerchantRecognition(
    val enabled: Boolean,
    val builtin: List<CoreBuiltinMerchant> = emptyList(),
    val customNames: List<String> = emptyList(),
)

/** Eine wiederkehrende Zahlung aus dem Kern (`RecurringSeries`), flach für die Oberfläche. */
data class CoreRecurringSeries(
    val seriesKey: String,
    val name: String,
    val categoryName: String,
    val categorySymbol: String,
    val accountId: Long,
    val interval: String,
    val amountCents: Long,
    val lastDate: String,
    val nextDue: String,
    val occurrences: Long,
    val source: String,
    /** `base_key`: matches `Booking.recurrenceKey` (4.5, mark recurring). */
    val baseKey: String = "",
    /** True when several contracts of one payee are told apart by amount. */
    val amountSpecific: Boolean = false,
    /** Only for `CUSTOM`: MM-DD days, e.g. `["03-15", "08-15"]`. */
    val customDates: List<String> = emptyList(),
    /** Latest booking of the series; carries a manual interval change. */
    val lastBookingId: Long = 0L,
)

/** Ein Kern-Tag-Total (#3148): Nettosumme, nicht Kotlin-Einnahme/Ausgabe. */
data class CoreTagTotal(val tagId: Long?, val count: Int, val netCents: Long)

/** Eine Beispielbuchung aus der Datei-Import-Vorschau. */
data class CoreFileImportSample(
    val bookingDate: String,
    val amountCents: Long,
    val currency: String,
    val counterparty: String,
    val purpose: String,
    val merchantName: String,
)

/** Trockenlauf-Vorschau für den Buchungsimport aus Datei (CSV/XML/CAMT/MT940). */
data class CoreFileImportPreview(
    val totalRows: Int,
    val newBookings: Int,
    val duplicatesSkippedOrEnriched: Int,
    val notesCount: Int,
    val dateRangeStart: String?,
    val dateRangeEnd: String?,
    val detectedCategories: List<String>,
    val sampleBookings: List<CoreFileImportSample>,
    val suggestedAccountName: String,
    val suggestedAccountId: Long?,
)

/** Ergebnis eines Buchungsimports aus Datei. */
data class CoreFileImportResult(
    val accountId: Long,
    val accountCreated: Boolean,
    val totalRows: Int,
    val imported: Int,
    val duplicates: Int,
    val enriched: Int,
    val notesImported: Int,
    val categoriesCreated: Int,
    val balanceCents: Long,
)

/** Was ein Zusammenführen eines anderen Tresors ergänzt oder aktualisiert hat (`MergeStats`). */
data class CoreMergeStats(
    val accountsAdded: Int = 0,
    val categoriesAdded: Int = 0,
    val rulesAdded: Int = 0,
    val bookingsAdded: Int = 0,
    val bookingsUpdated: Int = 0,
    val groupsUpdated: Int = 0,
    val documentsUpdated: Int = 0,
    val changes: Long = 0,
)
/**
 * A named vault in the app-private vault directory, as `vault_manager` reports it.
 * Paths are plain strings: the core maps its `PathBuf` to a `VaultInfo.path` before crossing FFI.
 */
data class ManagedVault(val id: String, val name: String, val path: String)

data class RestoreOutcome(val replaced: Boolean, val notice: String)

interface OwnVault : AutoCloseable {
    /**
     * Path of the vault file this handle was opened from. Used to keep the open vault from being
     * deleted through the vault list; fakes without a file report `null`.
     */
    val openVaultPath: String? get() = null

    /** Named vaults in this vault's directory (`list_vaults`). Throws when the core cannot list them. */
    fun listVaults(): List<ManagedVault>

    /** Creates a new named vault in this vault's directory (`create_vault`); the core validates the name. */
    fun createVault(name: String): ManagedVault

    /** Deletes a named vault in this vault's directory (`delete_vault`). */
    fun deleteVault(id: String)

    /**
     * Kategorie für eine Splitbuchung setzen und die Teile in einem Schritt entfernen (#1662,
     * #3148): der Kern prüft die Kategorie und stellt Kreditverknüpfungen wieder her.
     */
    fun replaceSplitWithCategory(bookingId: Long, categoryId: Long?): Unit =
        throw UnsupportedOperationException("replaceSplitWithCategory läuft hier nicht über den Kern")
    val accountCount: Int
    val accountNames: List<String>

    /** Writes a password-protected copy of this vault — the same format the desktop uses. */
    fun writeBackup(destPath: String, password: String)

    /**
     * Legt den deutschen Starter-Kategoriebaum samt Starter-Regeln an (`seed_starter_categories`).
     * No-Op, sobald Kategorien existieren oder je existiert haben.
     */
    fun seedStarterCategories(): Int = 0
    /** Kategorie-Vorschläge aus der Buchungshistorie (`suggest_categories`, #664). */
    fun suggestCategories(bookingIds: List<Long>): List<BookingCategorySuggestion> = emptyList()

    /** Persists an app setting inside the vault (e.g. `fints.product_id`). */
    fun setSetting(key: String, value: String)

    /** Chooses the FinTS registration the core sends: `builtin`, `own`, or empty = not decided. */
    fun setFintsProductIdMode(mode: String)

    /** What a restore would replace, and whether to ask first (`Vault::restore_preview`, #4049). */
    fun restorePreview(): RestorePreview =
        throw UnsupportedOperationException("restorePreview läuft hier nicht über den Kern")

    /**
     * Replaces this vault's contents with a backup (`Vault::restore_confirmed_backup`).
     * [expectedState] is the [RestorePreview.state] the user was shown; false = the data has
     * changed since and nothing was replaced.
     */
    fun restoreConfirmedBackup(backupPath: String, password: String, expectedState: String): Boolean =
        throw UnsupportedOperationException("restoreConfirmedBackup läuft hier nicht über den Kern")

    /**
     * Confirmed restore that also carries the explicit RAH-10 decision (GCI-FD-2).
     * `replaced == false`: the vault changed since the preview and nothing was replaced.
     */
    fun restoreConfirmedBackupWithLegacyRah10Confirmation(
        backupPath: String,
        password: String,
        expectedState: String,
        confirmLegacyRah10: Boolean,
    ): RestoreOutcome = RestoreOutcome(replaced = restoreConfirmedBackup(backupPath, password, expectedState), notice = "")

    /**
     * Localized prompt before adopting device-bound RAH-10 keys from a legacy backup
     * (`Vault::legacy_rah10_confirmation_message`); empty when none can be adopted.
     * Default-deny when no native implementation is wired.
     */
    fun legacyRah10ConfirmationMessage(backupPath: String, password: String): String = ""

    /**
     * Merges another device's sync snapshot that uses this vault's own key
     * (`Vault::merge_peer_snapshot`). Returns what was added or updated.
     */
    fun mergePeerSnapshot(otherPath: String): CoreMergeStats =
        throw UnsupportedOperationException("mergePeerSnapshot läuft hier nicht über den Kern")

    /**
     * Merges another vault file that may use a different key (`Vault::merge_other_vault`).
     * [key] is the other vault's raw 32-byte master key.
     */
    fun mergeOtherVault(otherPath: String, key: ByteArray): CoreMergeStats =
        throw UnsupportedOperationException("mergeOtherVault läuft hier nicht über den Kern")

    /** Trockenlauf für den Buchungsimport aus Datei (CSV/XML/CAMT/MT940). */
    fun previewFileImport(
        data: ByteArray,
        fileName: String,
        targetAccountId: Long?,
    ): CoreFileImportPreview =
        throw UnsupportedOperationException("previewFileImport läuft hier nicht über den Kern")

    /** Importiert Buchungen aus Datei (CSV/XML/CAMT/MT940). */
    fun importFileData(
        data: ByteArray,
        fileName: String,
        targetAccountId: Long?,
        preserveCategories: Boolean,
        preserveNotes: Boolean,
    ): CoreFileImportResult =
        throw UnsupportedOperationException("importFileData läuft hier nicht über den Kern")

    /** Markiert eine Serie dauerhaft als nicht wiederkehrend (`ignore_recurring`). */
    fun ignoreRecurring(seriesKey: String): Unit =
        throw UnsupportedOperationException("ignoreRecurring läuft hier nicht über den Kern")

    /** Gibt eine manuell markierte Serie an die automatische Erkennung zurück (`reset_recurring`). */
    fun resetRecurring(seriesKey: String): Unit =
        throw UnsupportedOperationException("resetRecurring läuft hier nicht über den Kern")

    /**
     * Markiert die Serie einer Buchung als wiederkehrend (`mark_booking_recurring`) — die bestehende
     * Serie wird auf den gewählten Turnus umgestellt, `Custom` braucht MM-DD-Daten.
     */
    fun markBookingRecurring(
        bookingId: Long,
        interval: RecurrenceInterval,
        customDates: List<String> = emptyList(),
    ): Unit = throw UnsupportedOperationException("markBookingRecurring läuft hier nicht über den Kern")

    /**
     * Markiert genau die Serie [seriesKey] (z. B. eine betragsgebundene Unter-Serie
     * `basis#median`) als wiederkehrend — anders als [markBookingRecurring] gilt die
     * Entscheidung nicht für alle Verträge derselben Gegenpartei.
     */
    fun markSeriesRecurring(
        seriesKey: String,
        interval: RecurrenceInterval,
        customDates: List<String> = emptyList(),
    ): Unit = throw UnsupportedOperationException("markSeriesRecurring läuft hier nicht über den Kern")

    /**
     * Tag-Summen aus dem Kern (`tag_totals`), mit Splitteilen und Erstattungsrollen.
     * Demo/Tests ohne Kern liefern die Ausnahme wie bei den anderen Kern-Only-Abfragen.
     */
    fun tagTotals(from: String?, to: String?, accountIds: List<Long>): List<CoreTagTotal> =
        throw UnsupportedOperationException("tagTotals läuft hier nicht über den Kern")

    /** Der Kern erkennt wiederkehrende Zahlungen selbst (`list_recurring`). */
    fun listRecurring(accountIds: List<Long>): List<CoreRecurringSeries> =
        throw UnsupportedOperationException("listRecurring läuft hier nicht über den Kern")

    /**
     * Einstellungen › Händler: master switch, bundled merchants and own merchants. */
    fun merchantRecognition(): CoreMerchantRecognition {
        throw UnsupportedOperationException("merchantRecognition läuft hier nicht über den Kern")
    }

    // ---- Händler-Historie (Block 4.8a) ----
    //
    // Lesen ist harmlos: ein Fake ohne Kern liefert eine leere Historie. Der echte Handle wirft,
    // wenn der Kern nicht antworten kann — eine stille Null wäre von „keine Buchungen" nicht zu
    // unterscheiden.

    /**
     * Händler-Historie einer Buchung (`Vault::merchant_history`): alle Konten und das eigene Konto
     * der Buchung in einem Kernlauf (#591). [merchantKey] ist `booking.merchant.key`, [accountId]
     * die Kern-Konto-Id (`i64`).
     */
    fun merchantHistory(merchantKey: String, accountId: Long): MerchantHistory = MerchantHistory()

    /**
     * #3927: echter Wertverlauf der Depots (`Vault::depot_value_history_aggregate`).
     * [accountIds] leer = alle im Gesamtstand gezählten Depots; [days] = 0 für die ganze Historie.
     * Der Kern liefert die Tage fertig inklusive Abdeckungswechsel; kein Fake-Verlauf.
     */
    fun depotValueHistory(accountIds: List<Long>, days: Int): List<DepotValuePoint> =
        throw UnsupportedOperationException("depotValueHistory läuft hier nicht über den Kern")

    /** 4.7: crypto accounts known to the core. */
    fun listCryptoAccountIds(): List<Long> =
        throw UnsupportedOperationException("listCryptoAccountIds läuft hier nicht über den Kern")

    /** 4.7: creates a crypto account and returns its id. */
    fun createCryptoAccount(name: String): Long =
        throw UnsupportedOperationException("createCryptoAccount läuft hier nicht über den Kern")

    /** 4.7: crypto positions of one account. */
    fun listCryptoPositions(accountId: Long): List<CryptoPositionRow> =
        throw UnsupportedOperationException("listCryptoPositions läuft hier nicht über den Kern")

    /** 4.7: creates/updates one crypto position. */
    fun saveCryptoPosition(
        accountId: Long,
        previousSymbol: String?,
        symbol: String,
        quantity: Double,
        purchasePriceEur: Double?,
    ): Unit = throw UnsupportedOperationException("saveCryptoPosition läuft hier nicht über den Kern")

    /** 4.7: deletes one crypto position. */
    fun deleteCryptoPosition(accountId: Long, symbol: String): Unit =
        throw UnsupportedOperationException("deleteCryptoPosition läuft hier nicht über den Kern")

    /** 4.7: refreshes crypto prices from the core's price source. */
    suspend fun refreshCryptoPrices(): CryptoRefreshResult =
        throw UnsupportedOperationException("refreshCryptoPrices läuft hier nicht über den Kern")
    /** #3927: total wealth history across cash, depots, tangible items and liabilities. */
    fun wealthHistory(
        cashIds: List<Long>,
        depotIds: List<Long>,
        itemIds: List<Long>,
        liabilityIds: List<Long>,
        days: Int,
    ): List<WealthHistoryPointRow> =
        throw UnsupportedOperationException("wealthHistory läuft hier nicht über den Kern")

    /** #3927: total wealth history per foreign currency. */
    fun wealthHistoryOtherCurrencies(
        cashIds: List<Long>,
        depotIds: List<Long>,
        itemIds: List<Long>,
        liabilityIds: List<Long>,
        days: Int,
    ): List<CurrencyWealthHistoryRow> =
        throw UnsupportedOperationException("wealthHistoryOtherCurrencies läuft hier nicht über den Kern")
    /** 4.7: value history of one tangible asset (`Vault::asset_item_history`). */
    fun assetItemHistory(itemId: Long): List<AssetHistoryPoint> =
        throw UnsupportedOperationException("assetItemHistory läuft hier nicht über den Kern")
    /** 4.7: securities activities of one depot (`Vault::list_security_transactions`). */
    fun listSecurityTransactions(accountId: Long): List<SecurityTransactionRow> =
        throw UnsupportedOperationException("listSecurityTransactions läuft hier nicht über den Kern")

    /** 4.7: value-history positions of one depot (`Vault::depot_value_positions`). */
    fun depotValuePositions(accountId: Long): List<ValuePositionRow> =
        throw UnsupportedOperationException("depotValuePositions läuft hier nicht über den Kern")

    /** 4.7: recognized savings plans of one depot (`Vault::depot_savings_plans`). */
    fun depotSavingsPlans(accountId: Long, months: Int, endOffsetMonths: Int): List<SavingsPlanRow> =
        throw UnsupportedOperationException("depotSavingsPlans läuft hier nicht über den Kern")
    /** 4.7: tangible asset accounts known to the core. */
    fun listTangibleAccountIds(): List<Long> =
        throw UnsupportedOperationException("listTangibleAccountIds läuft hier nicht über den Kern")

    /** 4.7: creates a new tangible asset account and returns its id. */
    fun createTangibleAccount(name: String): Long =
        throw UnsupportedOperationException("createTangibleAccount läuft hier nicht über den Kern")

    /** 4.7: dates of all stored quantity/value points for an asset (for acquisition-date checks). */
    fun assetItemPointDates(itemId: Long): List<String> = emptyList()

    /** 4.7: creates or updates a manual tangible asset (`Vault::save_asset_item`). */
    fun saveAssetItem(asset: TangibleAsset): Long =
        throw UnsupportedOperationException("saveAssetItem läuft hier nicht über den Kern")

    /** 4.7: sets the manual value per piece for [date] (`Vault::set_asset_value`). */
    fun setAssetValue(itemId: Long, date: String, valueCents: Long): Unit =
        throw UnsupportedOperationException("setAssetValue läuft hier nicht über den Kern")

    /** 4.7: deletes a tangible asset (`Vault::delete_asset_item`). */
    fun deleteAssetItem(itemId: Long): Unit =
        throw UnsupportedOperationException("deleteAssetItem läuft hier nicht über den Kern")
    /** 4.7: classified holdings of one depot (`Vault::classified_assets`). */
    fun classifiedAssets(accountId: Long): List<HoldingClassificationRow> =
        throw UnsupportedOperationException("classifiedAssets läuft hier nicht über den Kern")

    /** 4.7: sets or removes (`null`) the asset-class override. */
    fun setAssetClassOverride(securityKey: String, value: String?): Unit =
        throw UnsupportedOperationException("setAssetClassOverride läuft hier nicht über den Kern")

    /** 4.7: sets or removes (`null`) the instrument-kind override. */
    fun setInstrumentOverride(securityKey: String, value: String?): Unit =
        throw UnsupportedOperationException("setInstrumentOverride läuft hier nicht über den Kern")

    /**
     * 4.8b: Setzt (`domain`) oder entfernt (`null`) die manuelle Logo-Domain eines Händlers
     * (`Vault::set_merchant_domain`). Gibt die gespeicherte, normalisierte Domain zurück oder
     * `null`, wenn die Zuordnung entfernt wurde. Der echte Handle wirft, wenn der Kern nicht
     * antworten kann; ein Fake ohne Kern wirft ebenfalls, statt einen Erfolg vorzutäuschen.
     */
    fun setMerchantDomain(merchantKey: String, domain: String?): String? =
        throw UnsupportedOperationException("setMerchantDomain läuft hier nicht über den Kern")

    /**
     * 4.8b: Zwischengespeichertes oder online geladenes Favicon einer Domain (`Vault::fetch_logo`,
     * Tier 2). `null` bedeutet: Online-Logos sind aus, es gibt keins oder ein früherer Fehlschlag
     * ist noch frisch — kein Fehler. Der echte Handle wirft nur, wenn der Kern selbst nicht lesen
     * kann; eine leere Domain beantwortet der Kern ebenfalls mit `null`.
     */
    suspend fun fetchLogo(domain: String): ByteArray? = null

    /** Fetches missing metal/asset prices (`Vault::refresh_asset_prices`). */
    suspend fun refreshAssetPrices(force: Boolean): AssetPriceRefresh =
        throw UnsupportedOperationException("refreshAssetPrices läuft hier nicht über den Kern")


    // ---- Dokumente lesen (Block 4.1a) ----
    //
    // Lesen ist harmlos: ein Fake ohne Kern liefert leere Listen, 0 und leere Bytes. Die beiden
    // Schreibpfade der Gelesen-Markierung werfen, weil ein stiller No-op den Zustand nur so
    // aussehen ließe, als hätte der Kern geschrieben.

    /** Dokumentliste (`Vault::list_all_documents`) mit dem Filter des Kerns. */
    fun listAllDocuments(filter: DocumentFilter): List<DocumentInfo> = emptyList()

    /** Die Datei eines gespeicherten Dokuments (`Vault::get_document_bytes`); Link-Belege haben keine. */
    fun getDocumentBytes(docId: Long): ByteArray = ByteArray(0)

    /** Markiert Dokumente gelesen/ungelesen (`Vault::mark_documents_seen`), liefert die Zahl der Änderungen. */
    fun markDocumentsSeen(docIds: List<Long>, seen: Boolean): Int =
        throw UnsupportedOperationException("markDocumentsSeen läuft hier nicht über den Kern")

    /** Markiert alle ungelesenen Dokumente gelesen (`Vault::mark_all_documents_seen`). */
    fun markAllDocumentsSeen(accountId: Long?): Int =
        throw UnsupportedOperationException("markAllDocumentsSeen läuft hier nicht über den Kern")

    /** Zahl der ungelesenen Dokumente für das Abzeichen (`Vault::unseen_document_count`). */
    fun unseenDocumentCount(): Int = 0

    /** Konten, die mindestens ein Dokument tragen (`Vault::document_account_ids`). */
    fun documentAccountIds(): List<Long> = emptyList()

    /** Konten, die der Verbindungsfilter zählt (`Vault::document_connection_account_ids`). */
    fun documentConnectionAccountIds(connectionId: Long): List<Long> = emptyList()

    // ---- Dokumente zuordnen und ablegen (Block 4.1b) ----
    //
    // Alles hier schreibt in den Tresor. Ein Fake ohne Kern wirft, statt einen stillen
    // Erfolg vorzutäuschen — die Oberfläche zeigt sonst eine Änderung, die es nie gab.

    /** Hängt einen Beleg an eine Buchung (`Vault::attach_document_to_booking`) und liefert die Id. */
    fun attachDocumentToBooking(bookingId: Long, fileName: String, bytes: ByteArray): Long =
        throw UnsupportedOperationException("attachDocumentToBooking läuft hier nicht über den Kern")

    /**
     * Legt ein Dokument ohne Buchung an einem Konto ab (`Vault::attach_document_to_account`)
     * und liefert seine Id. [title] ist der angezeigte Titel, [docType] die Dokumentart.
     */
    fun attachDocumentToAccount(
        accountId: Long,
        title: String,
        fileName: String,
        bytes: ByteArray,
        docType: String,
    ): Long = throw UnsupportedOperationException(
        "attachDocumentToAccount läuft hier nicht über den Kern",
    )

    /** Verknüpft ein Dokument mit einer Buchung oder hebt die Zuordnung auf (`Vault::link_document`). */
    fun linkDocument(docId: Long, bookingId: Long?): Unit =
        throw UnsupportedOperationException("linkDocument läuft hier nicht über den Kern")

    /** Ordnet ein Dokument einem Konto zu; `null` = ohne Konto (`Vault::set_document_account`). */
    fun setDocumentAccount(docId: Long, accountId: Long?): Unit =
        throw UnsupportedOperationException("setDocumentAccount läuft hier nicht über den Kern")

    /** Löscht ein gespeichertes Dokument (`Vault::delete_document`). */
    fun deleteDocument(docId: Long): Unit =
        throw UnsupportedOperationException("deleteDocument läuft hier nicht über den Kern")

    /**
     * Exportiert gespeicherte Dokumente in einen Ordner (`Vault::export_documents`); eine leere
     * [docIds]-Liste exportiert alle. Liefert die Zahl der geschriebenen Dateien.
     */
    fun exportDocuments(destDir: String, docIds: List<Long>, subfolder: String): Long =
        throw UnsupportedOperationException("exportDocuments läuft hier nicht über den Kern")

    /**
     * Ordnet eine Datei automatisch einer Buchung zu, wahlweise nur innerhalb eines Kontos
     * (`Vault::auto_match_document_for_account`). Liefert die kernbeschriebene Zusammenfassung
     * oder `null`, wenn kein Umsatz passt — die Datei bleibt dann in „Belege & Postbox“.
     */
    fun autoMatchDocumentForAccount(
        fileName: String,
        bytes: ByteArray,
        textHint: String?,
        accountId: Long?,
    ): String? = throw UnsupportedOperationException(
        "autoMatchDocumentForAccount läuft hier nicht über den Kern",
    )

    fun setMerchantRecognitionEnabled(enabled: Boolean): Unit =
        throw UnsupportedOperationException("setMerchantRecognitionEnabled läuft hier nicht über den Kern")

    fun setBuiltinMerchantEnabled(key: String, enabled: Boolean): Unit {
        throw UnsupportedOperationException("setBuiltinMerchantEnabled läuft hier nicht über den Kern")
    }

    /**
     * Die Bankzugänge des Tresors (`list_bank_connections`, Stufe 3). Sie stehen nicht im
     * Speicherabzug: der Kern führt sie in einer eigenen Tabelle, und die App liest sie nach dem
     * Öffnen und nach jeder Änderung neu.
     */
    fun listBankConnections(): List<CoreBankConnection> =
        throw UnsupportedOperationException("listBankConnections läuft hier nicht über den Kern")

    /**
     * Legt einen Bankzugang an (`add_bank_connection`) und gibt seine Id zurück. [connector] ist
     * der Name des App-Connectors (`FinTS`, `Comdirect`, `EnableBanking`, `PayPal`,
     * `TradeRepublic`). Die PIN geht zunächst **nicht** in den Kern; sie kann danach über
     * [setConnectionPin] hinterlegt werden (Stufe 3). Ohne hinterlegte PIN fragt der Abruf sie jedes Mal.
     */
    fun addBankConnection(connector: String, displayName: String, loginName: String): Long =
        throw UnsupportedOperationException("addBankConnection läuft hier nicht über den Kern")

    /**
     * Legt einen Zugang mit Bankleitzahl an. Der Kern schlüsselt FinTS-Zugänge dann als
     * `fints:<blz>` — zwei Banken mit demselben Anmeldenamen bleiben zwei Zugänge, und
     * `begin_sync` findet über `ConnectorKind::fints_blz` die FinTS-URL des Instituts
     * (#2660 review). Wer die Bankleitzahl nicht kennt, bleibt bei der Methode ohne sie.
     */
    fun addBankConnection(connector: String, displayName: String, loginName: String, bankCode: String): Long =
        addBankConnection(connector, displayName, loginName)
    /**
     * Legt einen PSD2-Zugang über Enable Banking an (`add_enable_banking_connection`). [aspsp]
     * ist der Enable-Banking-Bankname, [country] der ISO-Ländercode — beides kommt aus dem
     * Kern-Verzeichnis (`search_banks`). Der Schlüssel lautet `enablebanking:<land>:<aspsp>`;
     * ohne die beiden Angaben wäre der Zugang anonym und der Abruf wüsste nicht, welche Bank
     * gemeint ist (#2848 Review).
     */
    fun addEnableBankingConnection(aspsp: String, country: String, displayName: String, loginName: String): Long =
        throw UnsupportedOperationException("addEnableBankingConnection läuft hier nicht über den Kern")


    /** Entfernt einen Bankzugang samt seiner Konten (`delete_bank_connection`). */
    fun deleteBankConnection(connectionId: Long): Unit =
        throw UnsupportedOperationException("deleteBankConnection läuft hier nicht über den Kern")

    /**
     * Ändert Anzeigename und Anmeldename eines Zugangs (`update_bank_connection`). Der Kern
     * normalisiert den Namen je Connector, räumt eine gespeicherte Session weg, wenn sich der
     * Anmeldename ändert, und nimmt die Konten des Zugangs mit um.
     */
    fun updateBankConnection(connectionId: Long, displayName: String, loginName: String): Unit =
        throw UnsupportedOperationException("updateBankConnection läuft hier nicht über den Kern")

    /**
     * Hinterlegt (`Some`) oder entfernt (`null`) die PIN eines Zugangs im verschlüsselten Tresor
     * (`set_connection_pin`). Sie wird nie in den App-Speicherabzug übernommen und nicht protokolliert.
     */
    fun setConnectionPin(connectionId: Long, pin: String?): Unit =
        throw UnsupportedOperationException("setConnectionPin läuft hier nicht über den Kern")

    /**
     * Gespeicherte Zugangsdaten eines Zugangs (`connection_status`): ob PIN oder Session ohne
     * Nutzerfrage vorhanden sind. Die Geheimnisse selbst liefert der Kern hier nicht.
     */
    fun connectionStatus(connectionId: Long): ConnectionStatus =
        throw UnsupportedOperationException("connectionStatus läuft hier nicht über den Kern")

    /** Whether this connection supports automatic document/statement fetching. */
    fun documentsFetchSupported(connectionId: Long): Boolean =
        throw UnsupportedOperationException("documentsFetchSupported läuft hier nicht über den Kern")

    /** Whether document fetching is enabled for this connection (default true). */
    fun documentsFetchEnabled(connectionId: Long): Boolean =
        throw UnsupportedOperationException("documentsFetchEnabled läuft hier nicht über den Kern")

    /** Enables/disables document fetching for this connection (`set_documents_fetch`). */
    fun setDocumentsFetch(connectionId: Long, enabled: Boolean): Unit =
        throw UnsupportedOperationException("setDocumentsFetch läuft hier nicht über den Kern")

    /**
     * Die TAN-Verfahren, die die Bank dem FinTS-Zugang beim letzten Abruf erlaubt hat (#2047,
     * `fints_tan_functions`); leer vor dem ersten Abruf. Die Wahl ist die Einstellung
     * `fints.tan_function.<id>`.
     */
    fun fintsTanFunctions(connectionId: Long): List<TanMethod> =
        throw UnsupportedOperationException("fintsTanFunctions läuft hier nicht über den Kern")

    /** Schlüssel des Zugangs (`connection_key`), z. B. `fints:<blz>`; `…:rah10` = Schlüsseldatei. */
    fun connectionKey(connectionId: Long): String =
        throw UnsupportedOperationException("connectionKey läuft hier nicht über den Kern")

    /**
     * Creates a local account — needed to prove an import really brought data along (#1428, 2.6)
     * and the entry point for manual accounts later. [kind] is one of `CHECKING`, `SAVINGS`,
     * `TIME_DEPOSIT`, `CREDIT_CARD`, `PAYMENT_SERVICE`, `CASH`.
     */
    fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long): Long

    /**
     * Creates an offline loan (`Vault::create_offline_loan`); both amounts are positive magnitudes
     * (`originalCents > 0`, `remainingCents >= 0`).
     */
    fun createOfflineLoan(
        name: String,
        currency: String,
        originalCents: Long,
        remainingCents: Long,
    ): Long = throw UnsupportedOperationException("createOfflineLoan läuft hier nicht über den Kern")

    /** Legt ein manuelles Darlehen (`Vault::create_manual_loan`) an; liefert die Konto-Id. */
    fun createManualLoan(setup: CoreLoanSetup): Long =
        throw UnsupportedOperationException("createManualLoan läuft hier nicht über den Kern")

    /** Ändert die Stammdaten eines manuellen Darlehens (`Vault::update_manual_loan`). */
    fun updateManualLoan(accountId: Long, setup: CoreLoanSetup): Unit =
        throw UnsupportedOperationException("updateManualLoan läuft hier nicht über den Kern")

    /** Löscht ein archiviertes Konto (`Vault::delete_account`). */
    fun deleteAccount(accountId: Long): Unit =
        throw UnsupportedOperationException("deleteAccount läuft hier nicht über den Kern")

    /** Stammdatenbearbeitung (4.2): die Setter des Kerns, nur im eigenen Tresor. */
    fun renameAccount(accountId: Long, name: String): Unit =
        throw UnsupportedOperationException("renameAccount läuft hier nicht über den Kern")

    fun setAccountOwner(accountId: Long, owner: String): Unit =
        throw UnsupportedOperationException("setAccountOwner läuft hier nicht über den Kern")

    fun setAccountIban(accountId: Long, iban: String): Unit =
        throw UnsupportedOperationException("setAccountIban läuft hier nicht über den Kern")

    fun setAccountIncludeInTotal(accountId: Long, include: Boolean): Unit =
        throw UnsupportedOperationException("setAccountIncludeInTotal läuft hier nicht über den Kern")

    fun setAccountNote(accountId: Long, note: String): Unit =
        throw UnsupportedOperationException("setAccountNote läuft hier nicht über den Kern")

    fun setAccountColor(accountId: Long, colorHex: String?): Unit =
        throw UnsupportedOperationException("setAccountColor läuft hier nicht über den Kern")

    fun setAccountArchived(accountId: Long, archived: Boolean): Unit =
        throw UnsupportedOperationException("setAccountArchived läuft hier nicht über den Kern")

    fun setAccountKind(accountId: Long, kind: CoreAccountKind): Unit =
        throw UnsupportedOperationException("setAccountKind läuft hier nicht über den Kern")

    fun setAccountOpeningBalance(accountId: Long, cents: Long?, date: String): Unit =
        throw UnsupportedOperationException("setAccountOpeningBalance läuft hier nicht über den Kern")

    fun correctOfflineBalance(accountId: Long, targetCents: Long): Long? =
        throw UnsupportedOperationException("correctOfflineBalance läuft hier nicht über den Kern")

    // ---- Manuelle Buchungen (Block 4.5b) ----
    //
    // Lesen ist harmlos: ein Fake ohne Offline-Konten liefert eine leere Liste und die Oberfläche
    // blendet den Editor aus. Schreiben geht nur im echten Tresor; ein Stillfall wirft.

    /** Ids der Konten, die manuelle Buchungen annehmen (`Vault::list_offline_account_ids`). */
    fun listOfflineAccountIds(): List<Long> = emptyList()

    /**
     * Legt eine Buchung in einem Offline-Konto an (`bookingId == null`) oder ändert eine
     * (`Vault::save_manual_booking`) und liefert die Buchungs-Id. [setup] trägt den Betrag in Cent,
     * negativ = Ausgabe; `0` ist nur bei einer bestehenden Splitbuchung erlaubt.
     */
    fun saveManualBooking(accountId: Long, bookingId: Long?, setup: CoreManualBookingSetup): Long =
        throw UnsupportedOperationException("saveManualBooking läuft hier nicht über den Kern")

    /** Löscht eine Buchung eines Offline-Kontos (`Vault::delete_manual_booking`). */
    fun deleteManualBooking(bookingId: Long): Unit =
        throw UnsupportedOperationException("deleteManualBooking läuft hier nicht über den Kern")

    /**
     * Reads the whole vault into the app's snapshot format (#1429, 3.1).
     *
     * The handle may be closed right after: the snapshot is a plain Kotlin copy and the core keeps
     * nothing back. Every call throws when the binding or the core cannot answer — an empty list
     * would make "this vault has no accounts" indistinguishable from "the mapper never ran".
     */
    fun snapshot(): VaultSnapshot

    /**
     * Flushes committed WAL frames into the vault file (`Vault::checkpoint`). Needed because the
     * handle now stays open for the session: a caller that copies the vault file as a backup would
     * otherwise miss frames that only live in `-wal`. Throws when the checkpoint could not run or
     * the database was busy — the caller must not copy the file after a silent failure.
     */
    fun checkpoint()

    // ---- Regeln (#1880, Teil 2) ----
    //
    // Signaturen wie im Kern (`vault/rules.rs`), Typen wie im Kern: die App hält eine Regel als
    // `CoreRule`, genau wie der Apple-Client (dort ist `Rule` der Kerntyp). Damit entfällt der
    // Kotlin-Nachbau des Matchers samt seiner Abweichungen.

    /** Legt eine Regel an (`id == 0`) oder ändert sie und gibt ihre Id zurück (`Vault::save_rule`). */
    fun saveRule(rule: CoreRule): Long

    /** Löscht eine Regel und nimmt ihre Kategorisierung zurück (`Vault::delete_rule`). */
    fun deleteRule(ruleId: Long)

    /**
     * Wendet alle Regeln an. `onlyUncategorized = false` bewertet auch Buchungen neu, die eine Regel
     * vorher gesetzt hat — nie eine manuell gesetzte Kategorie. Gibt die Zahl der geänderten
     * Buchungen zurück (`Vault::apply_rules`).
     */
    fun applyRules(onlyUncategorized: Boolean): Int

    /** Wendet genau eine Regel an — die Aktion aus dem Regel-Editor (#759, `Vault::apply_rule`). */
    fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int

    /**
     * Warum [applyRule] Treffer der Regel ausgelassen hat (#2376, `Vault::rule_skipped_matches`):
     * nach einem Lauf ohne Änderung fragen. Ohne eigene Antwort (Test-Tresore) ist nichts übersprungen.
     */
    fun ruleSkippedMatches(ruleId: Long, onlyUncategorized: Boolean): CoreRuleSkips =
        CoreRuleSkips(0u, 0u, 0u, 0u, 0u)

    /** Bis zu [limit] der neuesten Buchungen, die die (noch ungespeicherte) Regel trifft. */
    fun previewRule(rule: CoreRule, limit: Int): List<CoreBooking>

    /**
     * Alle bekannten Empfänger (`Vault::list_known_recipients`): Buchungen und Daueraufträge, eine
     * Zeile je IBAN, in der Reihenfolge des Kerns, versteckte eingeschlossen — das Formular filtert
     * selbst. Die App rechnet die Liste nicht nach (#2401).
     */
    fun knownRecipients(): List<CoreKnownRecipient>

    // ---- Nutzergruppen (Block 4.3) ----
    //
    // Lesen ist harmlos: ein Fake ohne Gruppen liefert eine leere Liste. Schreiben läuft nur im
    // echten Tresor; ein Stillfall dort ist ein Fehler (`UnsupportedOperationException`), kein
    // stiller No-op.

    /** Nutzergruppen des Tresors (`list_user_groups`), flach als Baum mit „Ohne Gruppe“ am Ende. */
    fun listUserGroups(): List<UserGroup> = emptyList()

    /** Legt eine Gruppe in [parentUuid] an (`create_user_group_in`) und liefert ihre uuid. */
    fun createUserGroupIn(name: String, sfSymbol: String, parentUuid: String?): String =
        throw UnsupportedOperationException("createUserGroupIn läuft hier nicht über den Kern")

    fun updateUserGroup(uuid: String, name: String, sfSymbol: String, includeInTotal: Boolean): Unit =
        throw UnsupportedOperationException("updateUserGroup läuft hier nicht über den Kern")

    fun setUserGroupParent(uuid: String, parentUuid: String?): Unit =
        throw UnsupportedOperationException("setUserGroupParent läuft hier nicht über den Kern")

    fun deleteUserGroup(uuid: String): Unit =
        throw UnsupportedOperationException("deleteUserGroup läuft hier nicht über den Kern")

    fun mergeUserGroups(fromUuid: String, intoUuid: String): Unit =
        throw UnsupportedOperationException("mergeUserGroups läuft hier nicht über den Kern")

    fun moveAccountToGroup(accountId: Long, groupUuid: String?, index: Int? = null): Unit =
        throw UnsupportedOperationException("moveAccountToGroup läuft hier nicht über den Kern")

    fun setUserGroupColor(uuid: String, colorHex: String?): Unit =
        throw UnsupportedOperationException("setUserGroupColor läuft hier nicht über den Kern")

    fun reorderUserGroups(uuids: List<String>): Unit =
        throw UnsupportedOperationException("reorderUserGroups läuft hier nicht über den Kern")

    fun reorderAccountsInGroup(groupUuid: String?, accountIds: List<Long>): Unit =
        throw UnsupportedOperationException("reorderAccountsInGroup läuft hier nicht über den Kern")

    // ---- Schreibzugriffe (#1430) ----
    //
    // Jede Änderung geht an den Kern; die App hält danach keinen eigenen Stand mehr. Die Signaturen
    // folgen `vault/bookings.rs`, `tags.rs` und `vault/categories.rs`, damit ein umbenannter
    // Parameter oder ein anderer Typ in `NativeVaultWriteTest` auffällt, statt erst im UI.

    /**
     * Füllt einen leeren Tresor mit den fiktiven Demodaten des Kerns und liefert die Zahl der
     * angelegten Buchungen (`Vault::seed_demo_data`); auf einem Tresor mit Daten ein No-op.
     *
     * Der Apple-Client öffnet seine Demo so (`--demo-seed`), und die Schreib-Tests brauchen
     * Buchungen, auf die sie schreiben können — ohne Sicherungsdatei und ohne Import.
     */
    fun seedDemoData(): Int

    /** Setzt die Kategorie einer Buchung (`Vault::set_transaction_category`); `null` = ohne. */
    fun setTransactionCategory(bookingId: Long, categoryId: Long?)

    /** Freitext-Notiz einer Buchung; leerer Text löscht sie (`Vault::update_transaction_note`). */
    fun updateTransactionNote(bookingId: Long, note: String)

    /** Geprüft-Häkchen einer Buchung (`Vault::set_transaction_checked`). */
    fun setTransactionChecked(bookingId: Long, checked: Boolean)

    /**
     * Korrigiert Gegenpartei und Verwendungszweck einer Buchung (`Vault::update_transaction_text`);
     * der Kern trimmt beide Texte. Nur diese beiden Felder — der Buchungstext bleibt unberührt.
     */
    fun updateTransactionText(bookingId: Long, counterparty: String, purpose: String): Unit =
        throw UnsupportedOperationException("updateTransactionText läuft hier nicht über den Kern")

    /**
     * Setzt das Geprüft-Häkchen für genau diese Buchungen (`Vault::set_checked_for_ids`) — die
     * Rücknahme von „Alle als gelesen“.
     */
    fun setCheckedForIds(ids: List<Long>, checked: Boolean): Unit =
        throw UnsupportedOperationException("setCheckedForIds läuft hier nicht über den Kern")

    /**
     * Setzt das Häkchen für alle Buchungen eines Kernfilters (`Vault::set_checked_for_filter`) und
     * liefert die tatsächlich geänderten Ids. Die App verdrahtet ihn noch nicht mit ihrem lokalen
     * Filter (4.5a); gebunden und getestet ist er allein über diese Brücke.
     */
    fun setCheckedForFilter(filter: CoreFilter, checked: Boolean): List<Long> =
        throw UnsupportedOperationException("setCheckedForFilter läuft hier nicht über den Kern")

    /** Ersetzt die Tags einer Buchung vollständig (`Vault::set_booking_tags`). */
    fun setBookingTags(bookingId: Long, tagIds: List<Long>)

    /**
     * Ersetzt die Teile einer Buchung (`Vault::set_transaction_splits`). Die Beträge müssen den
     * Buchungsbetrag ergeben; eine leere Liste hebt den Split auf. Die Prüfung ist die des Kerns —
     * die App rechnet nicht nach.
     */
    fun setTransactionSplits(bookingId: Long, splits: List<CoreSplitInput>)

    /** Die Teile einer Buchung in des Kerns Reihenfolge (`Vault::list_transaction_splits`). */
    fun listTransactionSplits(bookingId: Long): List<CoreSplit>

    /**
     * Legt einen Tag an (`Vault::create_tag`). Ein bereits vorhandener Name — in beliebiger
     * Schreibweise — liefert den bestehenden Tag, statt einen zweiten anzulegen.
     */
    fun createTag(name: String, colorHex: String)

    /** Löscht einen Tag; er verschwindet von allen Buchungen, die Buchungen bleiben. */
    fun deleteTag(tagId: Long)

    /** Benennt einen Tag um (`rename_tag`), ohne Buchungen oder Regeln zu verändern. */
    fun renameTag(tagId: Long, name: String): Unit =
        throw UnsupportedOperationException("renameTag läuft hier nicht über den Kern")

    /** Führt einen Tag in einen anderen zusammen (`merge_tag_into`); der Quelltag verschwindet. */
    fun mergeTagInto(sourceId: Long, targetId: Long): Unit =
        throw UnsupportedOperationException("mergeTagInto läuft hier nicht über den Kern")

    /** Setzt die Farbe eines Tags (`set_tag_color`), übergeben als `#RRGGBB`. */
    fun setTagColor(tagId: Long, colorHex: String): Unit =
        throw UnsupportedOperationException("setTagColor läuft hier nicht über den Kern")

    /** Puts the tags in this order (`Vault::reorder_tags`); ids not listed keep their place after them. */
    fun reorderTags(ids: List<Long>): Unit =
        throw UnsupportedOperationException("reorderTags läuft hier nicht über den Kern")

    /**
     * Puts `ids` as the children of `parentId` in this order (`Vault::reorder_categories`);
     * `null` is the top level. The App only reorders siblings and never changes a parent.
     */
    fun reorderCategories(parentId: Long?, ids: List<Long>): Unit =
        throw UnsupportedOperationException("reorderCategories läuft hier nicht über den Kern")

    /** Legt eine Kategorie an und gibt ihre Id zurück (`Vault::create_category`). */
    fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String): Long

    /**
     * Starts a transfer (`Vault::begin_transfer`); [TransferRun] is the state machine that follows.
     *
     * `secret` is the banking PIN, an empty string means the PIN stored in the vault; `demo` runs the
     * core's simulated bank. The core checks the request (amount, IBAN, BIC, name, purpose length,
     * execution date) and answers with its own message — the app does not pre-check any of it.
     */
    fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun

    /**
     * Saved transfer templates (`Vault::list_transfer_templates`). A fake without a core answers
     * empty so opening the form never fails; the real handle throws when the core cannot answer.
     */
    fun listTransferTemplates(): List<TransferTemplate> = emptyList()

    /** Inserts (`id == 0`) or updates a template and returns its id (`Vault::save_transfer_template`). */
    fun saveTransferTemplate(template: TransferTemplate): Long =
        throw UnsupportedOperationException("saveTransferTemplate läuft hier nicht über den Kern")

    /** Deletes a template (`Vault::delete_transfer_template`). */
    fun deleteTransferTemplate(id: Long): Unit =
        throw UnsupportedOperationException("deleteTransferTemplate läuft hier nicht über den Kern")

    /**
     * Starts a standing order (`Vault::begin_standing_order`); [TransferRun] is the same TAN state
     * machine a transfer uses. `secret` and `demo` follow [beginTransfer]; the core validates the
     * request and FinTS-only limitation itself.
     */
    fun beginStandingOrder(request: StandingOrderRequest, secret: String, demo: Boolean): TransferRun =
        throw UnsupportedOperationException("beginStandingOrder läuft hier nicht über den Kern")

    /**
     * Starts a batch transfer (`Vault::begin_batch_transfer`); the returned session follows the
     * same TAN rail as [beginTransfer]. The core validates every payment and names the first
     * faulty row by its position (1-based). Same `secret`/`demo` rule as [beginTransfer].
     */
    fun beginBatchTransfer(request: BatchTransferRequest, secret: String, demo: Boolean): TransferRun =
        throw UnsupportedOperationException("beginBatchTransfer läuft hier nicht über den Kern")

    /**
     * Builds the `pain.008` files for a collection run (`Vault::build_collection_files`).
     * The creditor ID of the account must be set in the vault.
     */
    fun buildCollectionFiles(
        accountId: Long,
        items: List<CollectionItem>,
        collectionDate: String,
    ): List<DebitFile> =
        throw UnsupportedOperationException("buildCollectionFiles läuft hier nicht über den Kern")

    /**
     * Hands one built collection file to the bank (`Vault::begin_direct_debit`); the returned
     * session follows the shared TAN rail. The core checks that the mandates still form the
     * group the file was built from and that B2B was confirmed.
     */
    fun beginDirectDebit(request: DirectDebitRequest, secret: String, demo: Boolean): TransferRun =
        throw UnsupportedOperationException("beginDirectDebit läuft hier nicht über den Kern")

    /** The creditor ID stored for a collection account (`Vault::creditor_id`), empty when none is set. */
    fun creditorId(accountId: Long): String =
        throw UnsupportedOperationException("creditorId läuft hier nicht über den Kern")

    /** Saves the creditor ID of an account (`Vault::set_creditor_id`); empty removes it. */
    fun setCreditorId(accountId: Long, creditorId: String): Unit =
        throw UnsupportedOperationException("setCreditorId läuft hier nicht über den Kern")

    /**
     * After [files] were handed to the bank outside the app's submission path (`Vault::mark_files_collected`):
     * the next collection of their mandates is a follow-up (`RCUR`), after the last one (`FNAL`) the core
     * switches the mandate off. It stores all of it or nothing.
     */
    fun markFilesCollected(files: List<DebitFile>, dueDate: String): Unit =
        throw UnsupportedOperationException("markFilesCollected läuft hier nicht über den Kern")

    /**
     * Starts the bank fetch for one connection (`Vault::begin_sync`); [SyncRun] is the state machine
     * that follows. `secret` is the banking PIN — an empty string means the PIN stored in the vault —
     * and the core simulates the bank for a connection whose login is the magic `demo`, so the whole
     * path is testable without a bank or a network.
     */
    fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun

    /**
     * Same fetch as [beginSync] for the background (Stufe 3, `Vault::begin_quiet_sync`): nothing in
     * it may ask the user — the PostBox fetch stays out and the fetch itself asks for no TAN. A bank
     * that still wants a code makes the session fail; the caller then says "manually fetch instead".
     * Same [secret] rule as [beginSync]: empty means the PIN stored in the vault.
     */
    fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun

    /**
     * Same fetch as [beginSync] for a single account of its login (Stufe 3, `Vault::begin_account_sync`,
     * the Apple client's „<Konto> abrufen"): only this account's balance and bookings are fetched and
     * stored, the login's other accounts stay as they are. An account the bank does not know under
     * its own ref (imported, not yet taken over) gets a full sync of the login instead — the core
     * decides that, not the app.
     */
    fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun

    /** Löscht eine Kategorie samt Unterkategorien; ihre Buchungen werden unkategorisiert. */
    fun deleteCategory(categoryId: Long)

    /**
     * Die Einträge der Rollenauswahl einer Kategorie (#931), fertig beschriftet vom Kern
     * (`category_role_choices`): „Wie übergeordnete Kategorie (aktuell: …)" bzw. „Standard (…)"
     * zuerst, dann die sechs Rollen. Die Liste wird unverändert angezeigt.
     */
    fun categoryRoleChoices(
        role: CategoryRole?,
        inheritedRole: CategoryRole,
        hasParent: Boolean,
    ): List<CategoryRoleChoice> =
        throw UnsupportedOperationException("categoryRoleChoices läuft hier nicht über den Kern")

    /**
     * Setzt die Rolle einer Kategorie (`Vault::set_category_role`); `null` heißt „von der
     * übergeordneten Kategorie erben". Wer dieselbe Wahl erneut schickt, schreibt nichts — ein
     * neuer Stempel machte eine nie gewählte Rolle zur Wahl (ADR 0003), deshalb prüft der Aufrufer
     * gegen den gespeicherten Wert.
     */
    fun setCategoryRole(categoryId: Long, role: CategoryRole?): Unit =
        throw UnsupportedOperationException("setCategoryRole läuft hier nicht über den Kern")

    /**
     * Einnahmen/Ausgaben der laufenden Ansicht aus dem Kern (`selection_flow`), wie sie der
     * Referenzclient für die Liste nutzt. `null` = kein Handle oder der Aufruf lief nicht über
     * den Kern (Demo) — die Oberfläche darf dann weiter lokal zusammenzählen. Die Kernmethode
     * kennt nur Konten und Zeitraum, nicht die lokale Suche; das entspricht iOS.
     */
    fun selectionFlow(accountIds: List<Long>, dateFrom: String?, dateTo: String?): FlowTotals? = null

    /**
     * `Booking.shown_cents` der Buchungen, deren Teile [categoryId] oder [tagId] eingrenzt (#3148):
     * der Kern setzt den Wert nur in der kategorie-/tag-gefilterten Liste (`list_transactions`,
     * `narrows_parts`), nicht im ungefilterten Snapshot. Liefert je Buchungs-Id den Betrag des
     * tatsächlich passenden Teils. Default `emptyMap()`: ein Lesepfad, den Test-Fakes ohne Kern
     * harmlos beantworten statt zu werfen.
     */
    fun splitShownCents(accountIds: List<Long>, categoryId: Long?, tagId: Long?): Map<Long, Long> = emptyMap()

    /**
     * Income vs. expenses for the last `count` periods over the core (`cashflow_by_period`),
     * oldest first, empty periods included; `accountIds = null` means all accounts.
     */
    fun cashflowByPeriod(
        granularity: CorePeriodGranularity,
        count: Int,
        accountIds: List<Long>?,
        respectInTotal: Boolean = false,
    ): List<CorePeriodCashflow>

    /**
     * Categories with their sums over the selected range (`list_categories_filtered_amount`);
     * `checked`, `amountMinCents` and `amountMaxCents` are optional filters, `tagIds` and
     * `untaggedOnly` filter by tags.
     */
    fun listCategoriesFilteredAmount(
        dateFrom: String?,
        dateTo: String?,
        accountIds: List<Long>,
        checked: Boolean?,
        direction: CoreBookingDirection,
        amountMinCents: Long?,
        amountMaxCents: Long?,
        tagIds: List<Long>,
        untaggedOnly: Boolean,
    ): List<CoreCategory>

    /**
     * Signed sum of entries without a category (`uncategorized_filtered_amount`), with the same
     * filters as [listCategoriesFilteredAmount] including the independent tag filter. Unlike
     * [listCategoriesFilteredAmount], which never emits a NULL-category row, this aggregate
     * exposes the „Ohne Kategorie“ amount directly (including uncategorized split parts).
     */
    fun uncategorizedFilteredAmount(
        dateFrom: String?,
        dateTo: String?,
        accountIds: List<Long>,
        checked: Boolean?,
        direction: CoreBookingDirection,
        amountMinCents: Long?,
        amountMaxCents: Long?,
        tagIds: List<Long>,
        untaggedOnly: Boolean,
    ): Long

    /** Sets the monthly budget of a category (`set_category_budget`); `null` clears it. */
    fun setCategoryBudget(categoryId: Long, budgetCents: Long?)

    /**
     * Monatsbudgets mit Verbrauch über den Kern (`list_category_budget_progress`), tresorweit —
     * der Kern kennt keinen Konto-Scope. [month] ist 1..12 (wie `u32` im Kern, auf der JVM als
     * `Int` übergeben wie `count` bei `cashflowByPeriod`).
     */
    fun listCategoryBudgetProgress(year: Int, month: Int): List<CoreCategoryBudgetProgress>

    /**
     * KPI-Anteile der genannten Buchungen über den Kern (`booking_kpi_shares`), je Währung
     * getrennt und nach Kategorierolle klassifiziert; fehlende Ids lässt der Kern weg.
     */
    fun bookingKpiShares(ids: List<Long>): List<CoreKpiShare>
    // ---- Einstellungen (#1430) ----
    //
    // Die Einstellungen liegen im Tresor, nicht in der App: sonst überschreibt der nächste
    // Kern-Schreibzugriff sie, und ein Gerätewechsel verliert sie. Geheimnisse kommen aus der Liste
    // ohne Wert; nur [getSetting] gibt ihn her.

    /** Alle bekannten Einstellungen mit Beschriftung, Gruppe und Kennzeichen „geheim“ (`list_settings`). */
    fun listSettings(): List<CoreSettingEntry>

    /**
     * Abrufprotokoll aus dem Tresor (`list_sync_log`; #238). Der Kern hat die Meldungen beim
     * Schreiben bereinigt; eine zweite Maskierung in der App wäre abweichend vom Desktop.
     */
    fun listSyncLog(filter: CoreSyncLogFilter): List<CoreSyncLogEntry> = emptyList()

    /** Das Abrufprotokoll leeren (`clear_sync_log`). */
    fun clearSyncLog(): Unit = Unit

    /** Ein abgeschlossenes Abrufereignis schreiben (`log_sync`). */
    fun logSync(
        connectionId: Long, source: CoreSyncLogSource, outcome: CoreSyncLogOutcome,
        message: String, imported: Int,
    ): Unit = Unit

    /** Eine Einstellung im Klartext — der einzige Weg an ein Geheimnis (`get_setting`). */
    fun getSetting(key: String): String?

    /** Schreibt eine Einstellung (`set_setting`); ein leerer Wert löscht sie. */
    /** Gewählte FinTS-Registrierung: `builtin`, `own` oder leer (`fints_product_id_mode`). */
    fun fintsProductIdMode(): String

    /** Setzt die FinTS-Registrierung (`set_fints_product_id_mode`); die eigene ID bleibt unberührt. */
    /** Welche Registrierung gerade gesendet würde — nie die ID selbst (`fints_product_id_source`). */
    fun fintsProductIdSource(): String
}

/**
 * Opens vaults through the generated Kotlin bindings (`uniffi.girocrab_core.Vault`).
 *
 * The bindings are reached by reflection, exactly like `CorePaymentParser`: the app has to
 * build and run without the native library, and every call then simply reports "no core"
 * instead of failing at class load time.
 */
class NativeVaultOpener {

    val available: Boolean get() = entry != null

    /**
     * Opens (or creates) the vault at [path] with the raw 32-byte master key.
     *
     * Returns null when the core is not linked; a key of the wrong length is refused before
     * anything is touched. A failure inside the core (wrong key, corrupt file) is rethrown as the
     * core's own exception — `Method.invoke` would otherwise wrap it in
     * [InvocationTargetException] and hide what actually went wrong.
     */
    fun open(path: String, key: ByteArray): OwnVault? {
        require(key.size == MASTER_KEY_BYTES) {
            "master key must be $MASTER_KEY_BYTES bytes, was ${key.size}"
        }
        val resolved = entry ?: return null
        // The core opens a file, it does not create directories: `filesDir/vaults` is missing on a
        // fresh install, and the core then reports a database error without any message.
        File(path).parentFile?.let { dir ->
            if (!dir.isDirectory && !dir.mkdirs()) {
                throw IllegalStateException("cannot create ${dir.path}")
            }
        }
        val handle = invoke(resolved.openMethod, resolved.receiver, path, key) ?: return null
        return Handle(handle, path)
    }

    /** Path the app keeps its own vault at; `vaults/` is runtime data, never in the repository. */
    fun defaultVaultPath(filesDir: File): String =
        File(File(filesDir, "vaults"), "girocrab.sqlcipher").path

    /**
     * Frischer 32-Byte-Master-Schlüssel aus dem Kern (`generate_master_key`, FFI-exportiert) —
     * der Weg, mit dem auch der Apple-Client seinen ersten Tresor anlegt: erster Unlock mit
     * leerer Datei erzeugt Schlüssel und Tresor, ohne den Tresor-Manager.
     *
     * Es wird nichts gespeichert und nichts geöffnet: [VaultUnlocker] umwickelt den Schlüssel
     * mit dem Cipher, den der biometrische Prompt authentifiziert hat ([VaultKeyStore.storeWrapped]),
     * und öffnet dann die noch fehlende Datei.
     */
    fun generateMasterKey(): ByteArray {
        val key = try {
            uniffi.girocrab_core.generateMasterKey()
        } catch (e: Throwable) {
            throw IllegalStateException(
                "Schlüsselerzeugung nicht möglich (${e.javaClass.simpleName}: ${e.message})",
                e,
            )
        }
        require(key.size == MASTER_KEY_BYTES) {
            "master key must be $MASTER_KEY_BYTES bytes, was ${key.size}"
        }
        return key
    }

    // --- reflection plumbing -------------------------------------------------------------

    /**
     * The method is resolved together with its receiver: Kotlin companion functions are only
     * `static` on the class with `@JvmStatic`, which UniFFI does not emit, so looking the method
     * up on the class while calling it on the `Companion` throws `NoSuchMethodException`.
     */
    private class Entry(val openMethod: Method, val receiver: Any?)

    private val entry: Entry? by lazy {
        val cls = runCatching { Class.forName(VAULT_CLASS) }.getOrNull() ?: return@lazy null
        findOpen(cls)?.let { return@lazy Entry(it, null) }
        val companion = runCatching { cls.getField("Companion").get(null) }.getOrNull()
            ?: return@lazy null
        findOpen(companion.javaClass)?.let { Entry(it, companion) }
    }

    private fun findOpen(target: Class<*>): Method? =
        runCatching { target.getMethod("open", String::class.java, ByteArray::class.java) }.getOrNull()

    private class Handle(private val vault: Any, private val vaultPath: String) : OwnVault {
        override val openVaultPath: String get() = vaultPath

        private val stateLock = Any()
        @Volatile private var closed = false

        /** Directory-based FFI calls must never run on a handle that was already closed. */
        private inline fun <T> withOpenHandle(what: String, block: () -> T): T =
            synchronized(stateLock) {
                check(!closed) { "Tresor-Handle ist geschlossen ($what)." }
                block()
            }

        private fun vaultDirectory(): String =
            File(vaultPath).absoluteFile.parentFile?.path
                ?: throw IllegalStateException("Tresorordner nicht bestimmbar: $vaultPath")

        override fun listVaults(): List<ManagedVault> = withOpenHandle("listVaults") {
            try {
                uniffi.girocrab_core.listVaults(vaultDirectory()).map { info ->
                    ManagedVault(id = info.id, name = info.name, path = info.path)
                }
            } catch (e: Throwable) {
                throw IllegalStateException(
                    "Tresore nicht lesbar (${e.javaClass.simpleName}: ${e.message})",
                    e,
                )
            }
        }

        override fun createVault(name: String): ManagedVault = withOpenHandle("createVault") {
            try {
                val info = uniffi.girocrab_core.createVault(vaultDirectory(), name)
                ManagedVault(id = info.id, name = info.name, path = info.path)
            } catch (e: Throwable) {
                throw IllegalStateException(
                    "Tresor nicht angelegt (${e.javaClass.simpleName}: ${e.message})",
                    e,
                )
            }
        }

        override fun deleteVault(id: String) = withOpenHandle("deleteVault") {
            val dir = vaultDirectory()
            val target = File(dir, "$id.girocrab")
            val active = File(vaultPath)
            // Fail closed: if either path cannot be resolved, treat it as the open vault and
            // refuse the deletion instead of letting the core remove the active file.
            if (runCatching { target.canonicalFile == active.canonicalFile }.getOrElse { true }) {
                throw IllegalStateException("Der geöffnete Tresor kann nicht gelöscht werden.")
            }
            try {
                uniffi.girocrab_core.deleteVault(dir, id)
            } catch (e: Throwable) {
                throw IllegalStateException(
                    "Tresor nicht gelöscht (${e.javaClass.simpleName}: ${e.message})",
                    e,
                )
            }
        }

        override val accountCount: Int
            get() {
                val raw = callNoArgs("accountCount") as? Number
                    ?: throw IllegalStateException("accountCount did not return a number")
                return raw.toInt()
            }

        override val accountNames: List<String>
            get() {
                val list = callNoArgs("listAccounts") as? List<*>
                    ?: throw IllegalStateException("listAccounts did not return a list")
                return list.map { account ->
                    val name = account?.let { invoke(it.javaClass.getMethod("getName"), it) }
                    name as? String ?: throw IllegalStateException("account without a name getter")
                }
            }

        override fun writeBackup(destPath: String, password: String) {
            callWith("writeBackup", destPath, password)
        }

        override fun seedStarterCategories(): Int =
            count(callNoArgs("seedStarterCategories"), "seedStarterCategories")
        @Suppress("UNCHECKED_CAST")
        override fun suggestCategories(bookingIds: List<Long>): List<BookingCategorySuggestion> {
            if (bookingIds.isEmpty()) return emptyList()
            val rows = callWith("suggestCategories", bookingIds) as? List<CoreCategorySuggestion>
                ?: throw IllegalStateException("suggestCategories did not return a list")
            return rows.map { row ->
                BookingCategorySuggestion(
                    bookingId = row.bookingId.toString(),
                    categoryId = row.categoryId.toString(),
                    basis = when (row.basis) {
                        CoreSuggestionBasis.IBAN -> CategorySuggestionBasis.Iban
                        CoreSuggestionBasis.MERCHANT -> CategorySuggestionBasis.Merchant
                        CoreSuggestionBasis.SIMILAR -> CategorySuggestionBasis.Similar
                    },
                    support = row.support.toInt(),
                    considered = row.considered.toInt(),
                )
            }
        }

        override fun restorePreview(): RestorePreview {
            val p = callWith("restorePreview") as? CoreRestorePreview
                ?: throw IllegalStateException("restorePreview did not return a preview")
            return RestorePreview(
                needsConfirmation = p.needsConfirmation,
                accounts = p.accounts.toLong(),
                bookings = p.bookings.toLong(),
                categories = p.categories.toLong(),
                rules = p.rules.toLong(),
                tags = p.tags.toLong(),
                documents = p.documents.toLong(),
                other = p.other,
                state = p.state,
            )
        }

        override fun restoreConfirmedBackup(backupPath: String, password: String, expectedState: String): Boolean =
            callWith("restoreConfirmedBackup", backupPath, password, expectedState) as Boolean

        override fun restoreConfirmedBackupWithLegacyRah10Confirmation(
            backupPath: String,
            password: String,
            expectedState: String,
            confirmLegacyRah10: Boolean,
        ): RestoreOutcome {
            val o = callWith(
                "restoreConfirmedBackupWithLegacyRah10Confirmation",
                backupPath,
                password,
                expectedState,
                confirmLegacyRah10,
            ) as uniffi.girocrab_core.ConfirmedRestoreOutcome
            return RestoreOutcome(replaced = o.replaced, notice = o.notice)
        }

        override fun legacyRah10ConfirmationMessage(backupPath: String, password: String): String =
            callWith("legacyRah10ConfirmationMessage", backupPath, password) as String

        override fun mergePeerSnapshot(otherPath: String): CoreMergeStats =
            mergeStats(callWith("mergePeerSnapshot", otherPath))

        override fun mergeOtherVault(otherPath: String, key: ByteArray): CoreMergeStats =
            mergeStats(callWith("mergeOtherVault", otherPath, key))

        private fun mergeStats(raw: Any?): CoreMergeStats {
            val record = raw as? CoreMergeStatsRecord
                ?: throw IllegalStateException("merge did not return stats")
            return CoreMergeStats(
                accountsAdded = record.accountsAdded.toInt(),
                categoriesAdded = record.categoriesAdded.toInt(),
                rulesAdded = record.rulesAdded.toInt(),
                bookingsAdded = record.bookingsAdded.toInt(),
                bookingsUpdated = record.bookingsUpdated.toInt(),
                groupsUpdated = record.groupsUpdated.toInt(),
                documentsUpdated = record.documentsUpdated.toInt(),
                changes = record.changes.toLong(),
            )
        }

        override fun setSetting(key: String, value: String) {
            callWith("setSetting", key, value)
        }

        override fun setFintsProductIdMode(mode: String) {
            callWith("setFintsProductIdMode", mode)
        }

        override fun createOfflineAccount(
            name: String,
            kind: String,
            currency: String,
            openingCents: Long,
        ): Long {
            val kindClass = Class.forName(ACCOUNT_KIND_CLASS)
            val value = kindClass.enumConstants?.firstOrNull { (it as Enum<*>).name == kind }
                ?: throw IllegalArgumentException("unknown account kind '$kind'")
            val raw = callWith("createOfflineAccount", name, value, currency, openingCents)
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("createOfflineAccount did not return an id")
        }

        override fun createOfflineLoan(
            name: String,
            currency: String,
            originalCents: Long,
            remainingCents: Long,
        ): Long {
            val raw = callWith("createOfflineLoan", name, currency, originalCents, remainingCents)
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("createOfflineLoan did not return an id")
        }

        override fun createManualLoan(setup: CoreLoanSetup): Long {
            val raw = callWith("createManualLoan", setup)
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("createManualLoan did not return an id")
        }

        override fun updateManualLoan(accountId: Long, setup: CoreLoanSetup) {
            callWith("updateManualLoan", accountId, setup)
        }

        override fun deleteAccount(accountId: Long) {
            callWith("deleteAccount", accountId)
        }

        override fun renameAccount(accountId: Long, name: String) {
            callWith("renameAccount", accountId, name)
        }

        override fun setAccountOwner(accountId: Long, owner: String) {
            callWith("setAccountOwner", accountId, owner)
        }

        override fun setAccountIban(accountId: Long, iban: String) {
            callWith("setAccountIban", accountId, iban)
        }

        override fun setAccountIncludeInTotal(accountId: Long, include: Boolean) {
            callWith("setAccountIncludeInTotal", accountId, include)
        }

        override fun setAccountNote(accountId: Long, note: String) {
            callWith("setAccountNote", accountId, note)
        }

        override fun setAccountColor(accountId: Long, colorHex: String?) {
            callWith("setAccountColor", accountId, colorHex)
        }

        override fun setAccountArchived(accountId: Long, archived: Boolean) {
            callWith("setAccountArchived", accountId, archived)
        }

        override fun setAccountKind(accountId: Long, kind: CoreAccountKind) {
            callWith("setAccountKind", accountId, kind)
        }

        override fun setAccountOpeningBalance(accountId: Long, cents: Long?, date: String) {
            callWith("setAccountOpeningBalance", accountId, cents, date)
        }

        override fun correctOfflineBalance(accountId: Long, targetCents: Long): Long? =
            callWith("correctOfflineBalance", accountId, targetCents) as? Long

        @Suppress("UNCHECKED_CAST")
        override fun listOfflineAccountIds(): List<Long> =
            (callNoArgs("listOfflineAccountIds") as? List<*>
                ?: throw IllegalStateException("listOfflineAccountIds did not return a list"))
                .map { raw ->
                    (raw as? Number)?.toLong()
                        ?: throw IllegalStateException("listOfflineAccountIds returned a non-number")
                }

        override fun saveManualBooking(accountId: Long, bookingId: Long?, setup: CoreManualBookingSetup): Long {
            val raw = callWith("saveManualBooking", accountId, bookingId, setup)
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("saveManualBooking did not return an id")
        }

        override fun deleteManualBooking(bookingId: Long) {
            callWith("deleteManualBooking", bookingId)
        }

        @Suppress("UNCHECKED_CAST")
        override fun snapshot(): VaultSnapshot {
            val groups = callNoArgs("listAccountGroups") as? List<CoreGroup>
                ?: throw IllegalStateException("listAccountGroups did not return a list")
            val accounts = callNoArgs("listAccounts") as? List<CoreAccount>
                ?: throw IllegalStateException("listAccounts did not return a list")
            // Every page, not just the first: the analytics screen sums whatever arrived, so a
            // truncated page made its totals too small without saying so (#1429, 3.3). Keyset
            // cursors keep each query bounded and remove the old page cap.
            val coverage = BookingsPaging.readAll<CoreBooking> { cursor ->
                val page = callWith(
                    "listTransactions",
                    VaultSnapshotMapper.pageFilter(
                        cursor?.let { CoreCursor(it.bookingDate, it.id) },
                        BookingsPaging.PAGE_SIZE.toUInt(),
                    ),
                ) as? CorePage
                    ?: throw IllegalStateException("listTransactions did not return a page")
                BookingsPaging.Page(
                    page.transactions,
                    page.totalCount.toInt(),
                    page.nextCursor?.let { BookingsPaging.Cursor(it.bookingDate, it.id) },
                )
            }
            // The core wants both bounds explicitly; `null` means "no limit", not "today".
            val noDate: String? = null
            val categories = callWith("listCategories", noDate, noDate) as? List<CoreCategory>
                ?: throw IllegalStateException("listCategories did not return a list")
            val tags = callNoArgs("listTags") as? List<CoreTag>
                ?: throw IllegalStateException("listTags did not return a list")
            // Core rules. Matching, preview and applying are the core's too (#1880); the mapper
            // only keeps the shape, so nothing the vault holds is lost on the way in or out.
            val rules = callNoArgs("listRules") as? List<CoreRule>
                ?: throw IllegalStateException("listRules did not return a list")
            // The core asks per account here; the flat list is assembled on this side.
            val holdings = accounts.associate { account ->
                val rows = callWith("listHoldings", account.id) as? List<CoreHolding>
                    ?: throw IllegalStateException("listHoldings did not return a list")
                account.id to rows
            }
            val assets = callNoArgs("listAllAssetItems") as? List<CoreAssetItem>
                ?: throw IllegalStateException("listAllAssetItems did not return a list")
            // `null` = every account, as in the core's `list_mandates(Option<i64>)`.
            val mandates = callWith("listMandates", null as Any?) as? List<CoreMandate>
                ?: throw IllegalStateException("listMandates did not return a list")
            // Empty list = every account, as the core's `list_standing_orders(account_ids)` does.
            val standingOrders = callWith("listStandingOrders", emptyList<Long>()) as? List<CoreStandingOrder>
                ?: throw IllegalStateException("listStandingOrders did not return a list")
            // The core computes the schedule; the window covers the app's longest horizon (365 days).
            val today = LocalDate.now()
            val planned = callWith(
                "listPlannedPayments",
                today.toString(),
                today.plusDays(PLANNED_WINDOW_DAYS).toString(),
                emptyList<Long>(),
            ) as? List<CorePlannedPayment>
                ?: throw IllegalStateException("listPlannedPayments did not return a list")
            // Manual loans: an account plus a Stand and the core's own status; no argument needed.
            val loans = callNoArgs("listManualLoans") as? List<CoreManualLoan>
                ?: throw IllegalStateException("listManualLoans did not return a list")
            // Nutzergruppen: der Kern liefert den flachen Baum samt „Ohne Gruppe“.
            val userGroups = callNoArgs("listUserGroups") as? List<CoreUserGroup>
                ?: throw IllegalStateException("listUserGroups did not return a list")
            return VaultSnapshotMapper.map(
                groups = groups,
                accounts = accounts,
                bookings = coverage.rows,
                bookingsTotal = coverage.totalCount,
                categories = categories,
                tags = tags,
                rules = rules,
                holdingsByAccount = holdings,
                assets = assets,
                mandates = mandates,
                standingOrders = standingOrders,
                planned = planned,
                loans = loans,
                userGroups = userGroups,
            )
        }

        override fun splitShownCents(
            accountIds: List<Long>,
            categoryId: Long?,
            tagId: Long?,
        ): Map<Long, Long> {
            val page = callWith(
                "listTransactions",
                VaultSnapshotMapper.splitBadgeFilter(accountIds, categoryId, tagId),
            ) as? CorePage
                ?: throw IllegalStateException("listTransactions did not return a page")
            return page.transactions.mapNotNull { row ->
                row.shownCents?.let { row.id to it }
            }.toMap()
        }

        /**
         * UniFFI objects implement `AutoCloseable`; older bindings only had `destroy`.
         *
         * Only the *lookup* is guarded: a core failure while closing has to reach the caller,
         * otherwise a leaked handle looks exactly like a clean one.
         */
        override fun close() {
            synchronized(stateLock) {
                if (closed) return
                closed = true
                val close = runCatching { vault.javaClass.getMethod("close") }.getOrNull()
                invoke(close ?: vault.javaClass.getMethod("destroy"), vault)
            }
        }

        /** `Vault::checkpoint` — a busy checkpoint comes back as a `CoreError` and is rethrown. */
        override fun checkpoint() {
            callNoArgs("checkpoint")
        }

        override fun saveRule(rule: CoreRule): Long {
            val raw = callWith("saveRule", rule)
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("saveRule did not return an id")
        }

        override fun deleteRule(ruleId: Long) {
            callWith("deleteRule", ruleId)
        }

        override fun applyRules(onlyUncategorized: Boolean): Int =
            count(callWith("applyRules", onlyUncategorized), "applyRules")

        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int =
            count(callWith("applyRule", ruleId, onlyUncategorized), "applyRule")

        override fun ruleSkippedMatches(ruleId: Long, onlyUncategorized: Boolean): CoreRuleSkips =
            callWith("ruleSkippedMatches", ruleId, onlyUncategorized) as? CoreRuleSkips
                ?: throw IllegalStateException("ruleSkippedMatches did not return a record")

        @Suppress("UNCHECKED_CAST")
        override fun previewRule(rule: CoreRule, limit: Int): List<CoreBooking> =
            // `limit` is an `Int` on purpose: a `u32` parameter turns the JVM method into a mangled
            // `previewRule-<hash>` with a plain `int`, and reflection refuses a boxed `UInt`.
            callWith("previewRule", rule, limit) as? List<CoreBooking>
                ?: throw IllegalStateException("previewRule did not return a list")

        @Suppress("UNCHECKED_CAST")
        override fun knownRecipients(): List<CoreKnownRecipient> =
            // leerer Filter: das Formular sucht selbst in der Liste, damit es nur einmal fragt
            callWith("listKnownRecipients", "") as? List<CoreKnownRecipient>
                ?: throw IllegalStateException("listKnownRecipients did not return a list")

        @Suppress("UNCHECKED_CAST")
        override fun listUserGroups(): List<UserGroup> =
            (callNoArgs("listUserGroups") as? List<CoreUserGroup>
                ?: throw IllegalStateException("listUserGroups did not return a list"))
                .map(VaultSnapshotMapper::userGroup)

        override fun createUserGroupIn(name: String, sfSymbol: String, parentUuid: String?): String =
            callWith("createUserGroupIn", name, sfSymbol, parentUuid) as? String
                ?: throw IllegalStateException("createUserGroupIn did not return a uuid")

        override fun updateUserGroup(uuid: String, name: String, sfSymbol: String, includeInTotal: Boolean) {
            callWith("updateUserGroup", uuid, name, sfSymbol, includeInTotal)
        }

        override fun setUserGroupParent(uuid: String, parentUuid: String?) {
            callWith("setUserGroupParent", uuid, parentUuid)
        }

        override fun deleteUserGroup(uuid: String) {
            callWith("deleteUserGroup", uuid)
        }

        override fun mergeUserGroups(fromUuid: String, intoUuid: String) {
            callWith("mergeUserGroups", fromUuid, intoUuid)
        }

        override fun moveAccountToGroup(accountId: Long, groupUuid: String?, index: Int?) {
            // `Option<u32>` ist auf der JVM ein nullable `UInt` (boxed); `null` bleibt `null`.
            val position: Any? = index?.let { it.toUInt() }
            callWith("moveAccountToGroup", accountId, groupUuid, position)
        }

        override fun setUserGroupColor(uuid: String, colorHex: String?) {
            callWith("setUserGroupColor", uuid, colorHex)
        }

        override fun reorderUserGroups(uuids: List<String>) {
            callWith("reorderUserGroups", uuids)
        }

        override fun reorderAccountsInGroup(groupUuid: String?, accountIds: List<Long>) {
            callWith("reorderAccountsInGroup", groupUuid, accountIds)
        }

        /**
         * The core returns `u32`; on the JVM that is a mangled method with a plain `int` return, so
         * the value arrives as an `Integer`. The `UInt` branch stays as a guard in case a binding
         * generation boxes it — without it such a result would look like "no count at all".
         */
        private fun count(raw: Any?, function: String): Int = when (raw) {
            is UInt -> raw.toInt()
            is Number -> raw.toInt()
            else -> throw IllegalStateException("$function did not return a count")
        }

        // ---- Schreibzugriffe (#1430) ----
        //
        // Argumente werden unboxed übergeben, wie UniFFI sie erzeugt: `Option<i64>` ist `Long?`
        // (also `null` für "keine"), `Vec<i64>` eine `List<Long>`, `bool` ein `Boolean`.

        override fun seedDemoData(): Int = count(callWith("seedDemoData"), "seedDemoData")

        override fun setTransactionCategory(bookingId: Long, categoryId: Long?) {
            callWith("setTransactionCategory", bookingId, categoryId)
        }

        override fun updateTransactionNote(bookingId: Long, note: String) {
            callWith("updateTransactionNote", bookingId, note)
        }

        override fun setTransactionChecked(bookingId: Long, checked: Boolean) {
            callWith("setTransactionChecked", bookingId, checked)
        }

        override fun updateTransactionText(bookingId: Long, counterparty: String, purpose: String) {
            callWith("updateTransactionText", bookingId, counterparty, purpose)
        }

        override fun setCheckedForIds(ids: List<Long>, checked: Boolean) {
            callWith("setCheckedForIds", ids, checked)
        }

        @Suppress("UNCHECKED_CAST")
        override fun setCheckedForFilter(filter: CoreFilter, checked: Boolean): List<Long> =
            callWith("setCheckedForFilter", filter, checked) as? List<Long>
                ?: throw IllegalStateException("setCheckedForFilter did not return a list")

        override fun setBookingTags(bookingId: Long, tagIds: List<Long>) {
            callWith("setBookingTags", bookingId, tagIds)
        }

        override fun setTransactionSplits(bookingId: Long, splits: List<CoreSplitInput>) {
            callWith("setTransactionSplits", bookingId, splits)
        }

        @Suppress("UNCHECKED_CAST")
        override fun listTransactionSplits(bookingId: Long): List<CoreSplit> =
            callWith("listTransactionSplits", bookingId) as? List<CoreSplit>
                ?: throw IllegalStateException("listTransactionSplits did not return a list")

        // Die Auswertung folgt der gewählten Auswahl, nicht dem Gesamtsaldo — der Interface-Default
        // für `respectInTotal` ist `false`; hier wird er als 4. Binding-Parameter durchgerechnet.
        override fun selectionFlow(
            accountIds: List<Long>,
            dateFrom: String?,
            dateTo: String?,
        ): FlowTotals? {
            val flow = callWith("selectionFlow", accountIds, dateFrom, dateTo) as? CoreSelectionFlow
                ?: throw IllegalStateException("selectionFlow did not return a flow")
            // Der Kern liefert Konsum und Investition als positive Ausgabenbeträge,
            // Einnahmen ebenfalls positiv (wie cashflow_by_period). Die Anzeige bildet
            // den Saldo selbst als Einnahmen minus Ausgaben.
            return FlowTotals(
                incomeCents = flow.incomeCents,
                expenseCents = flow.consumptionCents + flow.investedCents,
            )
        }

        @Suppress("UNCHECKED_CAST")
        override fun cashflowByPeriod(
            granularity: CorePeriodGranularity,
            count: Int,
            accountIds: List<Long>?,
            respectInTotal: Boolean,
        ): List<CorePeriodCashflow> =
            callWith("cashflowByPeriod", granularity, count, accountIds, respectInTotal) as? List<CorePeriodCashflow>
                ?: throw IllegalStateException("cashflowByPeriod did not return a list")

        @Suppress("UNCHECKED_CAST")
        override fun listCategoriesFilteredAmount(
            dateFrom: String?,
            dateTo: String?,
            accountIds: List<Long>,
            checked: Boolean?,
            direction: CoreBookingDirection,
            amountMinCents: Long?,
            amountMaxCents: Long?,
            tagIds: List<Long>,
            untaggedOnly: Boolean,
        ): List<CoreCategory> =
            callWith(
                "listCategoriesFilteredAmount",
                dateFrom,
                dateTo,
                accountIds,
                checked,
                direction,
                amountMinCents,
                amountMaxCents,
                tagIds,
                untaggedOnly,
            ) as? List<CoreCategory>
                ?: throw IllegalStateException("listCategoriesFilteredAmount did not return a list")

        override fun uncategorizedFilteredAmount(
            dateFrom: String?,
            dateTo: String?,
            accountIds: List<Long>,
            checked: Boolean?,
            direction: CoreBookingDirection,
            amountMinCents: Long?,
            amountMaxCents: Long?,
            tagIds: List<Long>,
            untaggedOnly: Boolean,
        ): Long = callWith(
            "uncategorizedFilteredAmount",
            dateFrom,
            dateTo,
            accountIds,
            checked,
            direction,
            amountMinCents,
            amountMaxCents,
            tagIds,
            untaggedOnly,
        ) as? Long
            ?: throw IllegalStateException("uncategorizedFilteredAmount did not return a Long")

        override fun setCategoryBudget(categoryId: Long, budgetCents: Long?) {
            callWith("setCategoryBudget", categoryId, budgetCents)
        }

        override fun listCategoryBudgetProgress(year: Int, month: Int): List<CoreCategoryBudgetProgress> {
            // `month` ist im Kern ein `u32`; die generierte Methode erwartet auf der JVM ein `Int`
            // (wie `cashflowByPeriod`), ein boxed `UInt` lehnt Reflection ab.
            val rows = callWith("listCategoryBudgetProgress", year, month) as? List<*>
                ?: throw IllegalStateException("listCategoryBudgetProgress did not return a list")
            return rows.map { raw ->
                val row = raw as? CoreCategoryBudgetStatus
                    ?: throw IllegalStateException("listCategoryBudgetProgress returned an unexpected row")
                CoreCategoryBudgetProgress(
                    categoryId = row.categoryId,
                    name = row.name,
                    budgetCents = row.budgetCents,
                    spentCents = row.spentCents,
                    percent = row.percent,
                )
            }
        }

        override fun bookingKpiShares(ids: List<Long>): List<CoreKpiShare> {
            val rows = callWith("bookingKpiShares", ids) as? List<*>
                ?: throw IllegalStateException("bookingKpiShares did not return a list")
            return rows.map { raw ->
                val row = raw as? CoreBookingKpiShare
                    ?: throw IllegalStateException("bookingKpiShares returned an unexpected row")
                CoreKpiShare(
                    bookingId = row.bookingId,
                    currency = row.currency,
                    incomeCents = row.incomeCents,
                    expenseCents = row.expenseCents,
                )
            }
        }

        @Suppress("UNCHECKED_CAST")
        override fun listBankConnections(): List<CoreBankConnection> =
            callWith("listBankConnections") as? List<CoreBankConnection>
                ?: throw IllegalStateException("listBankConnections did not return a list")

        override fun addBankConnection(connector: String, displayName: String, loginName: String): Long =
            callWith("addBankConnection", coreConnector(connector), displayName, loginName) as? Long
                ?: throw IllegalStateException("addBankConnection did not return an id")

        override fun addBankConnection(
            connector: String,
            displayName: String,
            loginName: String,
            bankCode: String,
        ): Long = callWith(
            "addBankConnectionWithBankCode",
            coreConnector(connector),
            bankCode,
            displayName,
            loginName,
        ) as? Long ?: throw IllegalStateException("addBankConnectionWithBankCode did not return an id")
        override fun addEnableBankingConnection(aspsp: String, country: String, displayName: String, loginName: String): Long =
            callWith("addEnableBankingConnection", aspsp, country, displayName, loginName) as? Long
                ?: throw IllegalStateException("addEnableBankingConnection did not return an id")


        override fun deleteBankConnection(connectionId: Long) {
            callWith("deleteBankConnection", connectionId)
        }

        override fun updateBankConnection(connectionId: Long, displayName: String, loginName: String) {
            callWith("updateBankConnection", connectionId, displayName, loginName)
        }

        override fun setConnectionPin(connectionId: Long, pin: String?) {
            callWith("setConnectionPin", connectionId, pin)
        }

        @Suppress("UNCHECKED_CAST")
        override fun connectionStatus(connectionId: Long): ConnectionStatus {
            val value = callWith("connectionStatus", connectionId) as? CoreConnectionStatus
                ?: throw IllegalStateException("connectionStatus lieferte keinen Kern-Status")
            return ConnectionStatus(
                hasPin = value.hasPin,
                hasSession = value.hasSession,
                sessionSavedUnix = value.sessionSavedUnix,
                consentValidUntil = value.consentValidUntil,
            )
        }

        override fun documentsFetchSupported(connectionId: Long): Boolean =
            callWith("documentsFetchSupported", connectionId) as? Boolean ?: false

        override fun documentsFetchEnabled(connectionId: Long): Boolean =
            callWith("documentsFetchEnabled", connectionId) as? Boolean ?: true

        override fun setDocumentsFetch(connectionId: Long, enabled: Boolean) {
            callWith("setDocumentsFetch", connectionId, enabled)
        }

        override fun fintsTanFunctions(connectionId: Long): List<TanMethod> {
            val list = callWith("fintsTanFunctions", connectionId) as? List<*>
                ?: throw IllegalStateException("fintsTanFunctions did not return a list")
            return list.map {
                val f = it as? CoreTanFunction
                    ?: throw IllegalStateException("fintsTanFunctions returned no FinTsTanFunction")
                TanMethod(f.code, f.name)
            }
        }

        override fun connectionKey(connectionId: Long): String =
            callWith("connectionKey", connectionId) as? String
                ?: throw IllegalStateException("connectionKey did not return a string")

        /**
         * Der App-Name des Connectors als Kern-Enum. `Import` und `Manual` sind keine Bankzugaenge —
         * ein Zugang laesst sich damit nicht anlegen, und ein stiller Ersatz waere falsch.
         */
        private fun coreConnector(name: String): CoreConnector = when (name) {
            "FinTS" -> CoreConnector.FIN_TS_GENERIC
            "Comdirect" -> CoreConnector.COMDIRECT
            "TradeRepublic" -> CoreConnector.TRADE_REPUBLIC
            "EnableBanking" -> CoreConnector.ENABLE_BANKING
            "PayPal" -> CoreConnector.PAY_PAL
            else -> throw IllegalArgumentException(
                "'$name' ist kein anlegbarer Bankzugang (nur FinTS, Comdirect, TradeRepublic, " +
                    "EnableBanking, PayPal)",
            )
        }
        override fun replaceSplitWithCategory(bookingId: Long, categoryId: Long?): Unit {
            callWith("replaceSplitWithCategory", bookingId, categoryId)
        }
        override fun ignoreRecurring(seriesKey: String) {
            callWith("ignoreRecurring", seriesKey)
        }

        override fun resetRecurring(seriesKey: String) {
            callWith("resetRecurring", seriesKey)
        }

        override fun markBookingRecurring(
            bookingId: Long,
            interval: RecurrenceInterval,
            customDates: List<String>,
        ) {
            callWith("markBookingRecurring", bookingId, coreRecurrenceInterval(interval), customDates)
        }

        override fun markSeriesRecurring(
            seriesKey: String,
            interval: RecurrenceInterval,
            customDates: List<String>,
        ) {
            callWith("markSeriesRecurring", seriesKey, coreRecurrenceInterval(interval), customDates)
        }

        /**
         * Der Kern nimmt sein UniFFI-Enum, nicht den App-Namen: Reflection muss den
         * typisierten Enum-Wert übergeben, kein String.
         */
        private fun coreRecurrenceInterval(interval: RecurrenceInterval): CoreRecurrenceInterval =
            when (interval) {
                RecurrenceInterval.Monthly -> CoreRecurrenceInterval.MONTHLY
                RecurrenceInterval.Quarterly -> CoreRecurrenceInterval.QUARTERLY
                RecurrenceInterval.HalfYearly -> CoreRecurrenceInterval.HALF_YEARLY
                RecurrenceInterval.Yearly -> CoreRecurrenceInterval.YEARLY
                RecurrenceInterval.Custom -> CoreRecurrenceInterval.CUSTOM
            }

        override fun previewFileImport(
            data: ByteArray,
            fileName: String,
            targetAccountId: Long?,
        ): CoreFileImportPreview {
            val raw = callWith("previewMoneymoneyImport", data, fileName, targetAccountId)
            val p = raw as? uniffi.girocrab_core.MoneyMoneyImportPreview
                ?: throw IllegalStateException("previewMoneymoneyImport lieferte keine Vorschau")
            return CoreFileImportPreview(
                totalRows = p.totalRows.toInt(),
                newBookings = p.newBookings.toInt(),
                duplicatesSkippedOrEnriched = p.duplicatesSkippedOrEnriched.toInt(),
                notesCount = p.notesCount.toInt(),
                dateRangeStart = p.dateRangeStart,
                dateRangeEnd = p.dateRangeEnd,
                detectedCategories = p.detectedCategories,
                sampleBookings = p.sampleBookings.map { b ->
                    CoreFileImportSample(
                        bookingDate = b.bookingDate,
                        amountCents = b.amountCents,
                        currency = b.currency.ifBlank { "EUR" },
                        counterparty = b.counterparty,
                        purpose = b.purpose,
                        merchantName = b.merchantName,
                    )
                },
                suggestedAccountName = p.suggestedAccountName,
                suggestedAccountId = p.suggestedAccountId,
            )
        }

        override fun importFileData(
            data: ByteArray,
            fileName: String,
            targetAccountId: Long?,
            preserveCategories: Boolean,
            preserveNotes: Boolean,
        ): CoreFileImportResult {
            val raw = callWith(
                "importMoneymoneyData",
                data,
                fileName,
                targetAccountId,
                preserveCategories,
                preserveNotes,
            )
            val r = raw as? uniffi.girocrab_core.MoneyMoneyImportResult
                ?: throw IllegalStateException("importMoneymoneyData lieferte kein Ergebnis")
            return CoreFileImportResult(
                accountId = r.accountId,
                accountCreated = r.accountCreated,
                totalRows = r.totalRows.toInt(),
                imported = r.imported.toInt(),
                duplicates = r.duplicates.toInt(),
                enriched = r.enriched.toInt(),
                notesImported = r.notesImported.toInt(),
                categoriesCreated = r.categoriesCreated.toInt(),
                balanceCents = r.balanceCents,
            )
        }

        override fun tagTotals(from: String?, to: String?, accountIds: List<Long>): List<CoreTagTotal> {
            // Der Kern setzt `limit`/`offset`/`tag_ids` in tag_totals selbst zurück; die
            // übrigen Felder sind der echte Filter (Zeitraum, Konten, Richtung, Scope).
            val filter = uniffi.girocrab_core.BookingFilter(
                accountIds = accountIds,
                categoryId = null,
                includeSubcategories = false,
                uncategorizedOnly = false,
                search = null,
                dateFrom = from,
                dateTo = to,
                limit = 0u,
                offset = 0u,
                scope = uniffi.girocrab_core.BookingScope.ALL,
                merchantKey = null,
                direction = uniffi.girocrab_core.BookingDirection.ALL,
                checked = null,
                wholeDays = false,
            )
            val rows = callWith("tagTotals", filter) as? List<*>
                ?: throw IllegalStateException("tagTotals lieferte keine Liste")
            return rows.map { row ->
                val r = row as? uniffi.girocrab_core.TagTotal
                    ?: throw IllegalStateException("tagTotals: unbekannte Zeile")
                // `booking_count` ist u32 und damit auf der JVM ein int (#3148).
                CoreTagTotal(r.tagId, r.bookingCount.toInt(), r.sumCents)
            }
        }

        override fun listRecurring(accountIds: List<Long>): List<CoreRecurringSeries> {
            val rows = callWith("listRecurring", accountIds) as? List<*>
                ?: throw IllegalStateException("listRecurring lieferte keine Liste")
            // Der Datensatz liegt typisiert auf dem Classpath. `occurrences` ist u32 und hat daher
            // einen mutmaßlich umbenannten JVM-Getter — Reflection würde hier zuverlässig scheitern.
            return rows.map { row ->
                val r = row as? uniffi.girocrab_core.RecurringSeries
                    ?: throw IllegalStateException("listRecurring: unbekannte Zeile")
                CoreRecurringSeries(
                    seriesKey = r.seriesKey,
                    name = r.name,
                    categoryName = r.categoryName,
                    categorySymbol = r.categorySymbol,
                    accountId = r.accountId,
                    interval = r.interval.name,
                    amountCents = r.amountCents,
                    lastDate = r.lastDate,
                    nextDue = r.nextDue,
                    occurrences = r.occurrences.toLong(),
                    source = r.source.name,
                    baseKey = r.baseKey,
                    amountSpecific = r.amountSpecific,
                    customDates = r.customDates,
                    lastBookingId = r.lastBookingId,
                )
            }
        }

        override fun merchantRecognition(): CoreMerchantRecognition {
            val record = callWith("merchantRecognition")
                ?: throw IllegalStateException("merchantRecognition lieferte keinen Datensatz")
            fun field(obj: Any, name: String): Any? =
                obj.javaClass.getMethod("get" + name.replaceFirstChar { it.uppercaseChar() }).invoke(obj)
            val enabled = field(record, "enabled") as? Boolean
                ?: throw IllegalStateException("merchantRecognition lieferte keinen Schalter")
            val builtin = (field(record, "builtin") as? List<*>)?.map { row ->
                val r = row ?: throw IllegalStateException("merchantRecognition: leerer Händler")
                CoreBuiltinMerchant(
                    key = field(r, "key") as? String ?: "",
                    name = field(r, "name") as? String ?: "",
                    enabled = field(r, "enabled") as? Boolean ?: false,
                )
            }.orEmpty()
            val custom = (field(record, "custom") as? List<*>)?.mapNotNull { row ->
                (row?.let { field(it, "name") } as? String)?.takeIf { it.isNotBlank() }
            }.orEmpty()
            return CoreMerchantRecognition(enabled, builtin, custom)
        }

        override fun setMerchantRecognitionEnabled(enabled: Boolean) {
            callWith("setMerchantRecognitionEnabled", enabled)
        }

        override fun setBuiltinMerchantEnabled(key: String, enabled: Boolean) {
            callWith("setBuiltinMerchantEnabled", key, enabled)
        }

        override fun merchantHistory(merchantKey: String, accountId: Long): MerchantHistory {
            val raw = callWith("merchantHistory", merchantKey, accountId) as? CoreMerchantHistory
                ?: throw IllegalStateException("merchantHistory lieferte keine Historie")
            fun tally(stats: CoreMerchantStats) = MerchantTally(
                key = stats.key,
                name = stats.name,
                // `count` ist im Kern ein `u32` → auf der JVM eine `UInt`.
                count = stats.count.toInt(),
                totalCents = stats.totalCents,
                averageCents = stats.averageCents,
                firstDate = stats.firstDate,
                lastDate = stats.lastDate,
            )
            return MerchantHistory(all = tally(raw.all), account = tally(raw.account))
        }

        override fun setMerchantDomain(merchantKey: String, domain: String?): String? =
            callWith("setMerchantDomain", merchantKey, domain) as? String

        @Suppress("UNCHECKED_CAST")
        override fun depotValueHistory(accountIds: List<Long>, days: Int): List<DepotValuePoint> {
            // Der Kern rechnet `days.max(1)`: 0 würde nur heute liefern. "Max" ist deshalb eine
            // bewusst begrenzte, aber für echte Tresore vollständige Spanne (100 Jahre); kein
            // beliebig großes Tagesfenster, das eine endlose Tagesreihe allocate könnte.
            val boundedDays = if (days <= 0) 36_500 else days
            val raw = callWith("depotValueHistoryAggregate", accountIds, boundedDays) as? List<CoreDepotValuePoint>
                ?: throw IllegalStateException("depotValueHistoryAggregate lieferte keine Historie")
            return raw.map {
                DepotValuePoint(
                    date = it.date,
                    valueCents = it.valueCents,
                    // `covered_depots` / `total_depots` sind im Kern `u32` → JVM `UInt`.
                    coveredDepots = it.coveredDepots.toInt(),
                    totalDepots = it.totalDepots.toInt(),
                    coverageChanged = it.coverageChanged,
                )
            }
        }

        override fun listCryptoAccountIds(): List<Long> {
            val raw = callWith("listCryptoAccountIds") as? List<*> ?: return emptyList()
            return raw.mapNotNull { (it as? Number)?.toLong() }
        }

        override fun createCryptoAccount(name: String): Long =
            (callWith("createCryptoAccount", name) as? Number)?.toLong()
                ?: throw IllegalStateException("createCryptoAccount did not return an id")

        override fun listCryptoPositions(accountId: Long): List<CryptoPositionRow> {
            val raw = callWith("listCryptoPositions", accountId) as? List<*>
                ?: throw IllegalStateException("listCryptoPositions lieferte keine Positionen")
            return raw.map { row ->
                val p = row as? CoreCryptoPosition
                    ?: throw IllegalStateException("listCryptoPositions lieferte eine ungültige Position")
                CryptoPositionRow(
                    accountId = accountId.toString(),
                    symbol = p.symbol,
                    quantity = p.quantity,
                    purchasePriceEur = p.purchasePriceEur,
                    priceEur = p.priceEur,
                    valueCents = p.valueCents,
                )
            }
        }

        override fun classifiedAssets(accountId: Long): List<HoldingClassificationRow> {
            val raw = callWith("classifiedAssets", accountId) as? List<*>
                ?: throw IllegalStateException("classifiedAssets lieferte keine Klassifikationen")
            return raw.map { row ->
                val asset = row as? CoreClassifiedAsset
                    ?: throw IllegalStateException("classifiedAssets lieferte einen ungültigen Eintrag")
                HoldingClassificationRow(
                    holdingIsin = asset.holding.isin,
                    holdingWkn = asset.holding.wkn,
                    holdingName = asset.holding.name,
                    securityKey = asset.classification.securityKey,
                    assetClass = asset.classification.assetClass.name,
                    assetClassSource = asset.classification.assetClassSource.name,
                    instrument = asset.classification.instrument.name,
                    instrumentSource = asset.classification.instrumentSource.name,
                )
            }
        }

        override fun wealthHistory(
            cashIds: List<Long>,
            depotIds: List<Long>,
            itemIds: List<Long>,
            liabilityIds: List<Long>,
            days: Int,
        ): List<WealthHistoryPointRow> {
            val raw = callWith("wealthHistory", cashIds, depotIds, itemIds, liabilityIds, days)
                as? List<*> ?: throw IllegalStateException("wealthHistory lieferte keine Historie")
            return raw.map { row ->
                val p = row as? CoreWealthHistoryPoint
                    ?: throw IllegalStateException("wealthHistory lieferte einen ungültigen Punkt")
                WealthHistoryPointRow(date = p.date, grossCents = p.grossCents, netCents = p.netCents)
            }
        }

        override fun wealthHistoryOtherCurrencies(
            cashIds: List<Long>,
            depotIds: List<Long>,
            itemIds: List<Long>,
            liabilityIds: List<Long>,
            days: Int,
        ): List<CurrencyWealthHistoryRow> {
            val raw = callWith("wealthHistoryOtherCurrencies", cashIds, depotIds, itemIds, liabilityIds, days)
                as? List<*> ?: return emptyList()
            return raw.map { row ->
                val c = row as? CoreCurrencyWealthHistory
                    ?: throw IllegalStateException("wealthHistoryOtherCurrencies lieferte eine ungültige Reihe")
                CurrencyWealthHistoryRow(
                    currency = c.currency,
                    points = c.points.map { p ->
                        WealthHistoryPointRow(date = p.date, grossCents = p.grossCents, netCents = p.netCents)
                    },
                )
            }
        }

        override fun listSecurityTransactions(accountId: Long): List<SecurityTransactionRow> {
            val raw = callWith("listSecurityTransactions", accountId) as? List<*>
                ?: throw IllegalStateException("listSecurityTransactions lieferte keine Aktivitäten")
            return raw.map { row ->
                val tx = row as? CoreSecurityTransaction
                    ?: throw IllegalStateException("listSecurityTransactions lieferte einen ungültigen Eintrag")
                SecurityTransactionRow(
                    id = tx.id.toString(),
                    date = tx.bookingDate,
                    name = tx.name,
                    direction = when (tx.direction) {
                        CoreSecurityDirection.BUY -> "Kauf"
                        CoreSecurityDirection.SELL -> "Verkauf"
                        CoreSecurityDirection.DIVIDEND -> "Dividende"
                        CoreSecurityDirection.FEE -> "Gebühr"
                        CoreSecurityDirection.TAX -> "Steuer"
                        CoreSecurityDirection.TAX_REFUND -> "Steuererstattung"
                        CoreSecurityDirection.OTHER -> "Sonstiges"
                    },
                    quantity = tx.quantity,
                    valueCents = tx.valueCents,
                    currency = tx.currency.ifBlank { "EUR" },
                )
            }
        }

        override fun saveCryptoPosition(
            accountId: Long,
            previousSymbol: String?,
            symbol: String,
            quantity: Double,
            purchasePriceEur: Double?,
        ) {
            callWith("saveCryptoPosition", accountId, previousSymbol, symbol, quantity, purchasePriceEur)
        }

        override fun deleteCryptoPosition(accountId: Long, symbol: String) {
            callWith("deleteCryptoPosition", accountId, symbol)
        }

        override suspend fun refreshCryptoPrices(): CryptoRefreshResult {
            val value = callSuspendWith("refreshCryptoPrices") as? CoreCryptoPriceRefresh
                ?: throw IllegalStateException("refreshCryptoPrices lieferte kein Ergebnis")
            return CryptoRefreshResult(
                updated = value.updated.toInt(),
                unknown = value.unknown,
                error = value.error,
            )
        }
        @Suppress("UNCHECKED_CAST")
        override fun assetItemHistory(itemId: Long): List<AssetHistoryPoint> {
            // Der Dialog zeigt nur die letzten 90 Tage; der Kern baut deshalb auch nur diese.
            val raw = callWith("assetItemHistoryLast", itemId, 90) as? List<*>
                ?: throw IllegalStateException("assetItemHistory lieferte keine Historie")
            return raw.map { row ->
                val point = row as? CoreDailyBalance
                    ?: throw IllegalStateException("assetItemHistory lieferte einen ungültigen Punkt")
                AssetHistoryPoint(date = point.date, valueCents = point.balanceCents)
            }
        }

        override fun depotValuePositions(accountId: Long): List<ValuePositionRow> {
            val raw = callWith("depotValuePositions", accountId) as? List<*>
                ?: throw IllegalStateException("depotValuePositions lieferte keine Positionen")
            return raw.map { row ->
                val p = row as? CoreValuePosition
                    ?: throw IllegalStateException("depotValuePositions lieferte eine ungültige Position")
                ValuePositionRow(
                    id = p.position,
                    name = p.name,
                    currency = p.currency.ifBlank { "EUR" },
                    firstDate = p.firstDate,
                    lastDate = p.lastDate,
                    lastValueCents = p.lastValueCents,
                    held = p.held,
                )
            }
        }

        override fun depotSavingsPlans(accountId: Long, months: Int, endOffsetMonths: Int): List<SavingsPlanRow> {
            val dashboard = callWith("depotSavingsPlans", accountId, months, endOffsetMonths)
                as? CoreInvestmentDashboard
                ?: return emptyList()
            return dashboard.plans.map { plan ->
                SavingsPlanRow(
                    id = plan.merchant.key.ifBlank { plan.merchant.name },
                    merchant = plan.merchant.name.ifBlank { plan.merchant.key },
                    monthlyCents = plan.monthlyCents,
                    active = plan.active,
                    lastDate = plan.lastDate,
                    totalInvestedCents = plan.totalInvestedCents,
                )
            }
        }

        override fun listTangibleAccountIds(): List<Long> {
            val raw = callWith("listTangibleAccountIds") as? List<*> ?: return emptyList()
            return raw.mapNotNull { (it as? Number)?.toLong() }
        }

        override fun createTangibleAccount(name: String): Long =
            (callWith("createTangibleAccount", name) as? Number)?.toLong()
                ?: throw IllegalStateException("createTangibleAccount did not return an id")

        override fun assetItemPointDates(itemId: Long): List<String> {
            val assets = callNoArgs("listAllAssetItems") as? List<CoreAssetItem> ?: return emptyList()
            val item = assets.firstOrNull { it.id == itemId } ?: return emptyList()
            return (item.quantities.map { it.date } + item.values.map { it.date }).distinct()
        }

        override fun saveAssetItem(asset: TangibleAsset): Long {
            val accountId = asset.accountId.toLongOrNull()
                ?: throw IllegalStateException("Sachwert hat kein gültiges Konto.")
            val setup = CoreAssetItemSetup(
                name = asset.name,
                priceSource = asset.priceSource,
                weightGrams = asset.weightGrams,
                purityPermille = asset.purityPermille,
                interpolation = if (asset.interpolation == "STEP") {
                    CoreAssetInterpolation.STEP
                } else {
                    CoreAssetInterpolation.LINEAR
                },
                purchaseDate = asset.acquiredDate.toString(),
                quantity = asset.quantity,
                purchasePriceCents = asset.purchasePriceCents,
                startValueCents = asset.startValueCents,
                note = asset.note,
                symbol = asset.symbol,
            )
            val itemId = asset.id.toLongOrNull()
            val result = callWith("saveAssetItem", accountId, itemId, setup) as? Number
                ?: throw IllegalStateException("saveAssetItem did not return an id")
            return result.toLong()
        }

        override fun setAssetValue(itemId: Long, date: String, valueCents: Long) {
            callWith("setAssetValue", itemId, date, valueCents)
        }

        override fun deleteAssetItem(itemId: Long) {
            callWith("deleteAssetItem", itemId)
        }

        override fun setAssetClassOverride(securityKey: String, value: String?) {
            val core = value?.let { CoreAssetClass.valueOf(it) }
            callWith("setAssetClassOverride", securityKey, core)
        }

        override fun setInstrumentOverride(securityKey: String, value: String?) {
            val core = value?.let { CoreInstrumentKind.valueOf(it) }
            callWith("setInstrumentOverride", securityKey, core)
        }

        override suspend fun fetchLogo(domain: String): ByteArray? =
            callSuspendWith("fetchLogo", domain) as? ByteArray

        override suspend fun refreshAssetPrices(force: Boolean): AssetPriceRefresh {
            val raw = callSuspendWith("refreshAssetPrices", force) as? CoreAssetPriceRefresh
                ?: throw IllegalStateException("refreshAssetPrices did not return a result")
            return AssetPriceRefresh(
                requested = raw.requested,
                pricesStored = raw.pricesStored.toInt(),
                error = raw.error,
            )
        }

        override fun listAllDocuments(filter: DocumentFilter): List<DocumentInfo> {
            val coreFilter = CoreDocumentFilter(
                accountId = filter.accountId,
                docType = filter.docType,
                search = filter.search,
                unlinkedOnly = filter.unlinkedOnly,
                connectionId = filter.connectionId,
            )
            val raw = callWith("listAllDocuments", coreFilter) as? List<*>
                ?: throw IllegalStateException("listAllDocuments did not return a list")
            return raw.map { row ->
                val doc = row as? CoreDocumentInfo
                    ?: throw IllegalStateException("listAllDocuments returned a non-document")
                DocumentInfo(
                    id = doc.id,
                    bookingId = doc.bookingId,
                    accountId = doc.accountId,
                    title = doc.title,
                    docType = doc.docType,
                    mimeType = doc.mimeType,
                    fileName = doc.fileName,
                    sizeBytes = doc.sizeBytes.toLong(),
                    sourceUrl = doc.sourceUrl,
                    linkUrl = doc.linkUrl,
                    docDate = doc.docDate,
                    createdAt = doc.createdAt,
                    bookingLabel = doc.bookingLabel,
                    accountName = doc.accountName,
                    seen = doc.seen,
                )
            }
        }

        override fun getDocumentBytes(docId: Long): ByteArray =
            callWith("getDocumentBytes", docId) as? ByteArray
                ?: throw IllegalStateException("getDocumentBytes did not return bytes")

        override fun markDocumentsSeen(docIds: List<Long>, seen: Boolean): Int =
            count(callWith("markDocumentsSeen", docIds, seen), "markDocumentsSeen")

        override fun markAllDocumentsSeen(accountId: Long?): Int =
            count(callWith("markAllDocumentsSeen", accountId), "markAllDocumentsSeen")

        override fun unseenDocumentCount(): Int =
            count(callNoArgs("unseenDocumentCount"), "unseenDocumentCount")

        override fun documentAccountIds(): List<Long> =
            (callNoArgs("documentAccountIds") as? List<*>)
                ?.map { raw ->
                    (raw as? Number)?.toLong()
                        ?: throw IllegalStateException("documentAccountIds returned a non-number")
                }
                ?: throw IllegalStateException("documentAccountIds did not return a list")

        override fun documentConnectionAccountIds(connectionId: Long): List<Long> =
            (callWith("documentConnectionAccountIds", connectionId) as? List<*>)
                ?.map { raw ->
                    (raw as? Number)?.toLong()
                        ?: throw IllegalStateException(
                            "documentConnectionAccountIds returned a non-number",
                        )
                }
                ?: throw IllegalStateException("documentConnectionAccountIds did not return a list")

        override fun attachDocumentToBooking(
            bookingId: Long,
            fileName: String,
            bytes: ByteArray,
        ): Long {
            val raw = callWith("attachDocumentToBooking", bookingId, fileName, bytes)
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("attachDocumentToBooking did not return an id")
        }

        override fun attachDocumentToAccount(
            accountId: Long,
            title: String,
            fileName: String,
            bytes: ByteArray,
            docType: String,
        ): Long {
            val raw = callWith(
                "attachDocumentToAccount",
                accountId,
                title,
                fileName,
                bytes,
                docType,
            )
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("attachDocumentToAccount did not return an id")
        }

        override fun linkDocument(docId: Long, bookingId: Long?) {
            callWith("linkDocument", docId, bookingId)
        }

        override fun setDocumentAccount(docId: Long, accountId: Long?) {
            callWith("setDocumentAccount", docId, accountId)
        }

        override fun deleteDocument(docId: Long) {
            callWith("deleteDocument", docId)
        }

        override fun exportDocuments(destDir: String, docIds: List<Long>, subfolder: String): Long {
            val raw = callWith("exportDocuments", destDir, docIds, subfolder)
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("exportDocuments did not return a count")
        }

        override fun autoMatchDocumentForAccount(
            fileName: String,
            bytes: ByteArray,
            textHint: String?,
            accountId: Long?,
        ): String? = callWith(
            "autoMatchDocumentForAccount",
            fileName,
            bytes,
            textHint,
            accountId,
        ) as? String

        @Suppress("UNCHECKED_CAST")
        override fun listSettings(): List<CoreSettingEntry> =
            callWith("listSettings") as? List<CoreSettingEntry>
                ?: throw IllegalStateException("listSettings did not return a list")

        @Suppress("UNCHECKED_CAST")
        override fun listSyncLog(filter: CoreSyncLogFilter): List<CoreSyncLogEntry> =
            callWith("listSyncLog", filter) as? List<CoreSyncLogEntry>
                ?: throw IllegalStateException("listSyncLog did not return a list")

        override fun clearSyncLog() {
            callWith("clearSyncLog")
        }

        override fun logSync(
            connectionId: Long, source: CoreSyncLogSource, outcome: CoreSyncLogOutcome,
            message: String, imported: Int,
        ) {
            // Boxed UInt lehnt die Reflection ab; der Kern nimmt ein plain int (#3581 review).
            callWith("logSync", connectionId, source, outcome, message, imported)
        }

        override fun getSetting(key: String): String? = callWith("getSetting", key) as? String

        override fun fintsProductIdMode(): String =
            callWith("fintsProductIdMode") as? String
                ?: throw IllegalStateException("fintsProductIdMode did not return a string")

        override fun fintsProductIdSource(): String =
            callWith("fintsProductIdSource") as? String
                ?: throw IllegalStateException("fintsProductIdSource did not return a string")

        override fun createTag(name: String, colorHex: String) {
            callWith("createTag", name, colorHex)
        }

        override fun deleteTag(tagId: Long) {
            callWith("deleteTag", tagId)
        }

        override fun renameTag(tagId: Long, name: String) {
            callWith("renameTag", tagId, name)
        }

        override fun mergeTagInto(sourceId: Long, targetId: Long) {
            callWith("mergeTagInto", sourceId, targetId)
        }

        override fun setTagColor(tagId: Long, colorHex: String) {
            callWith("setTagColor", tagId, colorHex)
        }

        override fun reorderTags(ids: List<Long>) {
            callWith("reorderTags", ids)
        }

        override fun reorderCategories(parentId: Long?, ids: List<Long>) {
            callWith("reorderCategories", parentId, ids)
        }

        override fun createCategory(
            name: String,
            parentId: Long?,
            sfSymbol: String,
            colorHex: String,
        ): Long {
            val raw = callWith("createCategory", name, parentId, sfSymbol, colorHex)
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("createCategory did not return an id")
        }

        override fun deleteCategory(categoryId: Long) {
            callWith("deleteCategory", categoryId)
        }

        override fun categoryRoleChoices(
            role: CategoryRole?,
            inheritedRole: CategoryRole,
            hasParent: Boolean,
        ): List<CategoryRoleChoice> = uniffi.girocrab_core.categoryRoleChoices(
            role?.let { VaultSnapshotMapper.coreRole(it) },
            VaultSnapshotMapper.coreRole(inheritedRole),
            hasParent,
        ).map { choice ->
            CategoryRoleChoice(
                role = choice.role?.let { VaultSnapshotMapper.role(it) },
                label = choice.label,
                selected = choice.selected,
            )
        }

        override fun setCategoryRole(categoryId: Long, role: CategoryRole?) {
            callWith("setCategoryRole", categoryId, role?.let { VaultSnapshotMapper.coreRole(it) })
        }

        override fun beginTransfer(
            request: TransferRequest,
            secret: String,
            demo: Boolean,
        ): TransferRun {
            // before bank contact: the current banking policy (the demo bank contacts nobody)
            if (!demo) BankingPolicy.refresh()
            // The request is a generated record, so it is built typed instead of assembled by
            // reflection: a wrong order of `i64`/`Option` arguments would otherwise only show up as a
            // `IllegalArgumentException` from `Method.invoke` at the worst possible moment.
            val coreRequest = CoreTransferRequest(
                accountId = request.accountId,
                recipientName = request.recipientName,
                recipientIban = request.recipientIban,
                recipientBic = request.recipientBic,
                amountCents = request.amountCents,
                purpose = request.purpose,
                instant = request.instant,
                executionDate = request.executionDate,
            )
            val session = callWith("beginTransfer", coreRequest, secret, demo)
                ?: throw IllegalStateException("beginTransfer did not return a session")
            return CoreTransferRun(session as CoreTransferSession)
        }

        @Suppress("UNCHECKED_CAST")
        override fun listTransferTemplates(): List<TransferTemplate> =
            (callWith("listTransferTemplates") as? List<CoreTransferTemplate>
                ?: throw IllegalStateException("listTransferTemplates did not return a list"))
                .map { row ->
                    TransferTemplate(
                        id = row.id,
                        name = row.name,
                        recipientName = row.recipientName,
                        recipientIban = row.recipientIban,
                        recipientBic = row.recipientBic,
                        defaultAmountCents = row.defaultAmountCents,
                        defaultPurpose = row.defaultPurpose,
                    )
                }

        override fun saveTransferTemplate(template: TransferTemplate): Long {
            // The record is built typed, like the transfer request: a wrong argument order inside
            // the generated constructor would otherwise only fail as a reflection error.
            val coreTemplate = CoreTransferTemplate(
                id = template.id,
                name = template.name,
                recipientName = template.recipientName,
                recipientIban = template.recipientIban,
                recipientBic = template.recipientBic,
                defaultAmountCents = template.defaultAmountCents,
                defaultPurpose = template.defaultPurpose,
            )
            val raw = callWith("saveTransferTemplate", coreTemplate)
            return (raw as? Number)?.toLong()
                ?: throw IllegalStateException("saveTransferTemplate did not return an id")
        }

        override fun deleteTransferTemplate(id: Long) {
            callWith("deleteTransferTemplate", id)
        }

        override fun beginStandingOrder(
            request: StandingOrderRequest,
            secret: String,
            demo: Boolean,
        ): TransferRun {
            if (!demo) BankingPolicy.refresh()
            val coreRequest = CoreStandingOrderRequest(
                accountId = request.accountId,
                action = when (request.action) {
                    StandingOrderAction.CREATE -> CoreStandingOrderAction.CREATE
                    StandingOrderAction.CHANGE -> CoreStandingOrderAction.CHANGE
                    StandingOrderAction.DELETE -> CoreStandingOrderAction.DELETE
                },
                orderRowId = request.orderRowId,
                recipientName = request.recipientName,
                recipientIban = request.recipientIban,
                recipientBic = request.recipientBic,
                amountCents = request.amountCents,
                purpose = request.purpose,
                firstDate = request.firstDate,
                lastDate = request.lastDate,
                timeUnit = request.timeUnit,
                interval = request.interval.toUInt(),
                execDay = request.execDay.toUInt(),
            )
            val session = callWith("beginStandingOrder", coreRequest, secret, demo)
                ?: throw IllegalStateException("beginStandingOrder did not return a session")
            return CoreTransferRun(session as CoreTransferSession)
        }

        override fun beginBatchTransfer(
            request: BatchTransferRequest,
            secret: String,
            demo: Boolean,
        ): TransferRun {
            if (!demo) BankingPolicy.refresh()
            val payments = request.payments.map {
                CoreBatchPaymentInput(
                    name = it.name,
                    iban = it.iban,
                    bic = it.bic,
                    amountCents = it.amountCents,
                    purpose = it.purpose,
                )
            }
            val coreRequest = CoreBatchTransferRequest(
                accountId = request.accountId,
                payments = payments,
                batchBooking = request.batchBooking,
                executionDate = request.executionDate,
            )
            val session = callWith("beginBatchTransfer", coreRequest, secret, demo)
                ?: throw IllegalStateException("beginBatchTransfer did not return a session")
            return CoreTransferRun(session as CoreTransferSession)
        }

        override fun buildCollectionFiles(
            accountId: Long,
            items: List<CollectionItem>,
            collectionDate: String,
        ): List<DebitFile> {
            val coreItems = items.map {
                CoreCollectionItem(
                    mandateId = it.mandateId,
                    amountCents = it.amountCents,
                    purpose = it.purpose,
                    lastCollection = it.lastCollection,
                )
            }
            val raw = callWith("buildCollectionFiles", accountId, coreItems, collectionDate)
                ?: throw IllegalStateException("buildCollectionFiles returned no files")
            return (raw as List<*>).map { entry ->
                val file = entry as CoreDebitFile
                DebitFile(
                    fileName = file.fileName,
                    scheme = when (file.scheme) {
                        CoreMandateScheme.CORE -> MandateScheme.Core
                        CoreMandateScheme.COR1 -> MandateScheme.Cor1
                        CoreMandateScheme.B2B -> MandateScheme.B2b
                    },
                    sequence = file.sequence,
                    count = file.count.toInt(),
                    totalCents = file.totalCents,
                    xml = file.xml,
                    mandateIds = file.mandateIds,
                )
            }
        }

        override fun beginDirectDebit(
            request: DirectDebitRequest,
            secret: String,
            demo: Boolean,
        ): TransferRun {
            if (!demo) BankingPolicy.refresh()
            val coreItems = request.items.map {
                CoreCollectionItem(
                    mandateId = it.mandateId,
                    amountCents = it.amountCents,
                    purpose = it.purpose,
                    lastCollection = it.lastCollection,
                )
            }
            val coreRequest = CoreDirectDebitRequest(
                accountId = request.accountId,
                items = coreItems,
                collectionDate = request.collectionDate,
                sequence = request.sequence,
                b2bConfirmed = request.b2bConfirmed,
                batchBooking = request.batchBooking,
            )
            val session = callWith("beginDirectDebit", coreRequest, secret, demo)
                ?: throw IllegalStateException("beginDirectDebit did not return a session")
            return CoreTransferRun(session as CoreTransferSession)
        }

        override fun creditorId(accountId: Long): String =
            // The core returns null while no creditor id is stored for the account; that is the
            // documented empty string, not a failed read. Dispatch failures still throw in callWith.
            callWith("creditorId", accountId) as? String ?: ""

        override fun setCreditorId(accountId: Long, creditorId: String) {
            callWith("setCreditorId", accountId, creditorId)
        }

        override fun markFilesCollected(files: List<DebitFile>, dueDate: String) {
            val coreFiles = files.map {
                CoreDebitFile(
                    fileName = it.fileName,
                    scheme = when (it.scheme) {
                        MandateScheme.Core -> CoreMandateScheme.CORE
                        MandateScheme.Cor1 -> CoreMandateScheme.COR1
                        MandateScheme.B2b -> CoreMandateScheme.B2B
                    },
                    sequence = it.sequence,
                    count = it.count.toUInt(),
                    totalCents = it.totalCents,
                    xml = it.xml,
                    mandateIds = it.mandateIds,
                )
            }
            callWith("markFilesCollected", coreFiles, dueDate)
        }

        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun {
            // before bank contact: the current banking policy (the demo bank contacts nobody)
            if (!demo) BankingPolicy.refresh()
            val session = callWith("beginSync", connectionId, secret, demo)
                ?: throw IllegalStateException("beginSync did not return a session")
            return CoreSyncRun(session as CoreSyncSession)
        }

        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun {
            // before bank contact: the current banking policy (the demo bank contacts nobody)
            if (!demo) BankingPolicy.refresh()
            val session = callWith("beginQuietSync", connectionId, secret, demo)
                ?: throw IllegalStateException("beginQuietSync did not return a session")
            return CoreSyncRun(session as CoreSyncSession)
        }

        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun {
            // before bank contact: the current banking policy (the demo bank contacts nobody)
            if (!demo) BankingPolicy.refresh()
            val session = callWith("beginAccountSync", accountId, secret, demo)
                ?: throw IllegalStateException("beginAccountSync did not return a session")
            return CoreSyncRun(session as CoreSyncSession)
        }

        private fun callNoArgs(name: String): Any? = callWith(name)

        /**
         * Resolves by name and argument count; `Class.getMethods` has no defined order, so the
         * exact name is tried first and the mangled `name-<hash>` form only as a fallback.
         */
        private fun callWith(name: String, vararg args: Any?): Any? {
            val candidates = vault.javaClass.methods.filter { it.parameterCount == args.size }
            val method = candidates.firstOrNull { it.name == name }
                ?: candidates.firstOrNull { it.name.startsWith("$name-") }
                ?: throw IllegalStateException(
                    "generated binding has no '$name' with ${args.size} arguments " +
                        "(found ${candidates.joinToString { it.name }}); a value-class return can mangle the JVM name",
                )
            return invoke(method, vault, *args)
        }

        /**
         * Resolves a `suspend` binding by reflection: the generated Kotlin method takes a
         * [Continuation] as its last JVM argument and returns either the value or
         * [COROUTINE_SUSPENDED]. The binding resumes the same continuation from its callback; a
         * later failure arrives as an exception there and propagates to the caller.
         *
         * A [kotlinx.coroutines.CancellableContinuation] is passed down so cancelling the caller
         * (e.g. when the view-model scope is cleared) cancels the generated future instead of
         * leaving it running against the captured vault handle until the core answers (#936).
         */
        private suspend fun callSuspendWith(name: String, vararg args: Any?): Any? =
            suspendCancellableCoroutine<Any?> { cont ->
                val candidates = vault.javaClass.methods.filter {
                    it.parameterCount == args.size + 1 &&
                        (it.name == name || it.name.startsWith("$name-"))
                }
                val method = candidates.firstOrNull { it.name == name } ?: candidates.firstOrNull()
                    ?: throw IllegalStateException(
                        "generated binding has no suspend '$name' with ${args.size} arguments",
                    )
                val callArgs: Array<Any?> = Array(args.size + 1) { i ->
                    if (i < args.size) args[i] else cont
                }
                val result = invoke(method, vault, *callArgs)
                if (result !== COROUTINE_SUSPENDED) cont.resume(result)
            }
    }

    /**
     * The generated session behind [TransferRun].
     *
     * `start`/`submitCode`/`poll`/`confirmPayee`/`cancel` are `suspend` in the bindings; on the JVM
     * they are Java methods with a `Continuation`, which the reflection layer cannot drive. They are
     * therefore called directly on the typed session — the bindings are compiled in either way, the
     * reflection is only how the *vault* is opened.
     */
    private class CoreTransferRun(private val session: CoreTransferSession) : TransferRun {

        override fun awaitsOrderApproval(): Boolean = session.awaitsOrderApproval()

        override suspend fun start(): TransferStep = session.start().toApp()

        override suspend fun submitCode(code: String): TransferStep = session.submitCode(code).toApp()

        override suspend fun poll(): TransferStep = session.poll().toApp()

        override suspend fun confirmPayee(): TransferStep = session.confirmPayee().toApp()

        override suspend fun cancel(): TransferCancel = session.cancel().toApp()

        override fun close() {
            // UniFFI objects implement AutoCloseable; older bindings only had `destroy`.
            val close = runCatching { session.javaClass.getMethod("close") }.getOrNull()
            if (close != null) {
                invoke(close, session)
            } else {
                runCatching { session.javaClass.getMethod("destroy").invoke(session) }
                    .getOrElse { throw it.cause ?: it }
            }
        }
    }

    /**
     * The generated session behind [SyncRun]. Same split as [CoreTransferRun]: the step methods are
     * `suspend` and run on the typed session, only the vault itself is reached by reflection.
     */
    private class CoreSyncRun(private val session: CoreSyncSession) : SyncRun {

        override fun isFetching(): Boolean = session.isFetching()

        override suspend fun start(): SyncStep = session.start().toApp()

        override suspend fun submitCode(code: String): SyncStep = session.submitCode(code).toApp()

        override suspend fun poll(): SyncStep = session.poll().toApp()

        override suspend fun skip(): SyncStep = session.skip().toApp()

        override suspend fun cancel() {
            session.cancel()
        }

        override fun close() {
            // UniFFI objects implement AutoCloseable; older bindings only had `destroy`.
            val close = runCatching { session.javaClass.getMethod("close") }.getOrNull()
            if (close != null) {
                invoke(close, session)
            } else {
                runCatching { session.javaClass.getMethod("destroy").invoke(session) }
                    .getOrElse { throw it.cause ?: it }
            }
        }
    }

    companion object {
        /** Matches `Vault::open`: the raw master key is 32 bytes and wiped by the core. */
        const val MASTER_KEY_BYTES = 32
        private const val VAULT_CLASS = "uniffi.girocrab_core.Vault"
        private const val ACCOUNT_KIND_CLASS = "uniffi.girocrab_core.AccountKind"

        /** Planned-payment window a snapshot carries: the app's longest horizon plus a month. */
        const val PLANNED_WINDOW_DAYS = 400L

        private fun invoke(method: Method, receiver: Any?, vararg args: Any?): Any? =
            try {
                method.invoke(receiver, *args)
            } catch (e: InvocationTargetException) {
                throw e.targetException ?: e
            }
    }
}

// --- core transfer types → app types --------------------------------------------------------
//
// One `when` per type with every variant spelled out: a new step in the core is a compile error here
// rather than a state the app silently ignores.

private fun CoreTransferStep.toApp(): TransferStep = when (this) {
    is CoreTransferStep.NeedsChallenge -> TransferStep.NeedsChallenge(challenge.toApp())
    is CoreTransferStep.StillWaiting -> TransferStep.StillWaiting(challenge.toApp())
    is CoreTransferStep.NeedsPayeeConfirmation -> TransferStep.NeedsPayeeConfirmation(check.toApp())
    is CoreTransferStep.Finished -> TransferStep.Finished(outcome.toApp())
    is CoreTransferStep.InstantDeclined -> TransferStep.InstantDeclined(reason)
    is CoreTransferStep.OutcomeUnknown -> TransferStep.OutcomeUnknown(reason, endToEndId)
}

private fun CoreChallenge.toApp(): TransferChallenge = TransferChallenge(
    kind = when (kind) {
        CoreChallengeKind.DECOUPLED_PUSH -> ChallengeKind.PUSH
        CoreChallengeKind.CODE -> ChallengeKind.CODE
        CoreChallengeKind.IMAGE_CODE -> ChallengeKind.IMAGE_CODE
        CoreChallengeKind.REDIRECT -> ChallengeKind.REDIRECT
        CoreChallengeKind.PROGRESS -> ChallengeKind.PROGRESS
    },
    title = title,
    message = message,
    methodName = methodName,
    redirectUrl = redirectUrl,
    image = image,
    expiresInSeconds = expiresInSeconds?.toInt(),
    pollIntervalSeconds = pollIntervalSeconds.toInt(),
)

private fun CorePayeeCheck.toApp(): PayeeCheck = PayeeCheck(
    result = when (result) {
        CorePayeeMatch.MATCH -> PayeeMatch.MATCH
        CorePayeeMatch.CLOSE_MATCH -> PayeeMatch.CLOSE_MATCH
        CorePayeeMatch.NO_MATCH -> PayeeMatch.NO_MATCH
        CorePayeeMatch.NOT_POSSIBLE -> PayeeMatch.NOT_POSSIBLE
    },
    enteredName = enteredName,
    iban = iban,
    bankName = bankName,
    reason = reason,
    notice = notice,
)

private fun CoreTransferOutcome.toApp(): TransferOutcome = TransferOutcome(
    instant = instant,
    endToEndId = endToEndId,
    recordError = recordError,
)

private fun CoreCancelOutcome.toApp(): TransferCancel = when (this) {
    is CoreCancelOutcome.Cancelled -> TransferCancel.Cancelled
    is CoreCancelOutcome.CancellationPending -> TransferCancel.Pending(reason)
    is CoreCancelOutcome.CancellationUnknown -> TransferCancel.Unknown(reason)
    is CoreCancelOutcome.CancellationFailed -> TransferCancel.Failed(reason)
}

// --- core sync types → app types ------------------------------------------------------------

private fun CoreSyncStep.toApp(): SyncStep = when (this) {
    is CoreSyncStep.NeedsChallenge -> SyncStep.NeedsChallenge(challenge.toApp())
    is CoreSyncStep.StillWaiting -> SyncStep.StillWaiting(challenge.toApp())
    is CoreSyncStep.Finished -> SyncStep.Finished(summary.toApp())
}

private fun CoreSyncSummary.toApp(): SyncSummary = SyncSummary(
    accountsUpdated = accountsUpdated.toInt(),
    transactionsImported = transactionsImported.toInt(),
    transactionsCategorized = transactionsCategorized.toInt(),
    transactionsSkippedArchived = transactionsSkippedArchived.toInt(),
    documentsImported = documentsImported.toInt(),
    documentsDuplicate = documentsDuplicate.toInt(),
    securityTransactions = securityTransactions.toInt(),
    holdings = holdings.toInt(),
    newAccounts = newAccounts,
    revokedAccounts = revokedAccounts,
    postboxDocuments = postboxDocuments?.toInt(),
    warnings = warnings,
    hints = hints,
    historyIncomplete = historyIncomplete,
    approvalSkipped = approvalSkipped,
)
