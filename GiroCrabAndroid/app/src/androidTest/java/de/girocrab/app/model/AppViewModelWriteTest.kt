package de.girocrab.app.model

import android.content.Intent
import android.net.Uri
import androidx.lifecycle.ViewModelProvider
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import android.os.Looper
import de.girocrab.app.MainActivity
import de.girocrab.app.security.CoreRecurringSeries
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.StandingOrderRequest
import de.girocrab.app.security.CoreTagTotal
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferTemplate
import java.io.File
import de.girocrab.app.model.Category
import de.girocrab.app.model.CategoryRole
import de.girocrab.app.model.CategoryRoleChoice
import de.girocrab.app.security.ChallengeKind
import de.girocrab.app.security.SyncChallenge
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.SyncStep
import de.girocrab.app.security.SyncSummary
import java.time.LocalDate
import java.time.YearMonth
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlin.coroutines.CoroutineContext
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.TransactionSplit as CoreSplit
import uniffi.girocrab_core.TransactionSplitInput as CoreSplitInput
import uniffi.girocrab_core.ManualBookingSetup as CoreManualBookingSetup
import uniffi.girocrab_core.LoanSetup as CoreLoanSetup
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/**
 * The write path of #1430: the editor's calls go to the core, and what the screen shows afterwards
 * is the vault's own answer, not an optimistic copy — the Apple client does the same and reloads
 * after every edit (`AppModel+Editing.swift`, `reloadAll`).
 *
 * The fake answers every write with a snapshot that differs from what the ViewModel would have
 * shown on its own, so a test can tell "the reload was adopted" from "the local edit stayed".
 */
/** Ein Kern-Bankzugang für die Fakes; auf Dateiebene, damit auch die verschachtelte `RecordingVault` ihn nutzt. */
private fun coreBank(id: Long, loginName: String, displayName: String) =
    uniffi.girocrab_core.BankConnection(
        id = id,
        connector = uniffi.girocrab_core.ConnectorKind.FIN_TS_GENERIC,
        displayName = displayName,
        loginName = loginName,
        bankCode = "",
        sfSymbol = "",
        lastSyncUnix = null,
        allAccountsArchived = false,
    )

/** Eine Bankfrage für die Abruf-Tests; auf Dateiebene, damit der Fake sie nicht braucht. */
private fun syncChallenge(kind: ChallengeKind, pollSeconds: Int = 1) = SyncChallenge(
    kind = kind,
    title = "Bitte bestätigen",
    message = "Demo: Eine Push-Nachricht wurde gesendet.",
    methodName = "pushTAN",
    redirectUrl = null,
    image = null,
    expiresInSeconds = 300,
    pollIntervalSeconds = pollSeconds,
)

/** Test-Dispatcher: Aufgaben bleiben liegen, bis der Test sie in gewählter Reihenfolge fährt. */
private class ManualDispatcher : CoroutineDispatcher() {
    private val queue = java.util.concurrent.ConcurrentLinkedQueue<Runnable>()

    override fun dispatch(context: CoroutineContext, block: Runnable) {
        queue.add(block)
    }

    /** Nimmt alle wartenden Aufgaben heraus — der Aufrufer bestimmt ihre Ausführungsreihenfolge. */
    fun takeAll(): List<Runnable> {
        val result = mutableListOf<Runnable>()
        while (true) result += queue.poll() ?: break
        return result
    }

    /**
     * Führt alles aus, bis nichts mehr nachkommt. Manche Ladevorgänge stellen erst über den
     * Main-Thread ihren nächsten IO-Auftrag ein; ein einzelnes [takeAll] übersieht ihn.
     */
    fun runUntilIdle() {
        while (true) {
            InstrumentationRegistry.getInstrumentation().waitForIdleSync()
            val tasks = takeAll()
            if (tasks.isEmpty()) return
            tasks.forEach { it.run() }
        }
    }
}

@RunWith(AndroidJUnit4::class)
class AppViewModelWriteTest {

    /** Keeps draining the manual dispatcher until the bank load finishes, with a finite wait. */
    private fun awaitBanksLoad(vm: AppViewModel, dispatcher: ManualDispatcher) {
        val deadline = System.currentTimeMillis() + 5_000
        while (System.currentTimeMillis() < deadline) {
            dispatcher.runUntilIdle()
            val load = vm.banksLoad
            if (load == null || load.isCompleted) {
                dispatcher.runUntilIdle()
                return
            }
            Thread.sleep(10)
        }
        throw AssertionError("banksLoad did not finish within 5000 ms")
    }

    /** Records the calls, applies [answer] to the stored snapshot and reports a failure on [failOn]. */
    private class RecordingVault(
        private val answer: (String) -> VaultSnapshot = { VaultSnapshot() },
        private val failOn: String? = null,
        private val beforeWriteBackup: () -> Unit = {},
    ) : OwnVault {
        val calls = mutableListOf<String>()
        /** selection_flow is a read on the IO dispatcher; keep it out of write-only assertions. */
        val flowCalls = java.util.Collections.synchronizedList(mutableListOf<String>())
        /** Kern-Reads für Auswertung und Monatskopf/Top-Kategorien; `calls` bleibt write-only. */
        val coreReadCalls = java.util.Collections.synchronizedList(mutableListOf<String>())
        var reloads = 0
            private set
        private var stored = VaultSnapshot()

        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")

        override val accountCount: Int get() = 0
        override val accountNames: List<String> get() = emptyList()
        var backupPath: String? = null
        var backupPassword: String? = null
        var restorePath: String? = null
        var restorePassword: String? = null

        override fun writeBackup(destPath: String, password: String) {
            if (failOn == "writeBackup") throw IllegalStateException("Schreibfehler im Test")
            backupPath = destPath
            backupPassword = password
            beforeWriteBackup()
            File(destPath).writeText("Test-Sicherung")
        }

        var preview = RestorePreview(state = "leer")
        var onPreview: () -> Unit = {}
        override fun restorePreview() = preview.also { onPreview() }
        override fun restoreConfirmedBackup(backupPath: String, password: String, expectedState: String): Boolean {
            if (expectedState != preview.state) return false
            restorePath = backupPath
            restorePassword = password
            return true
        }
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long) = 0L

        private fun loanSetupText(setup: CoreLoanSetup) =
            "${setup.name}, ${setup.originalCents}, ${setup.anchorDate}, ${setup.anchorBalanceCents}, " +
                "${setup.interestRatePpm}, ${setup.matchExpr}"

        override fun createManualLoan(setup: CoreLoanSetup): Long {
            write("createManualLoan(${loanSetupText(setup)})")
            return 77L
        }

        override fun updateManualLoan(accountId: Long, setup: CoreLoanSetup) =
            write("updateManualLoan($accountId, ${loanSetupText(setup)})")

        override fun deleteAccount(accountId: Long) = write("deleteAccount($accountId)")
        override fun renameAccount(accountId: Long, name: String) = write("renameAccount($accountId, $name)")
        override fun setAccountOwner(accountId: Long, owner: String) = write("setAccountOwner($accountId, $owner)")
        override fun setAccountIban(accountId: Long, iban: String) = write("setAccountIban($accountId, $iban)")
        override fun setAccountIncludeInTotal(accountId: Long, include: Boolean) =
            write("setAccountIncludeInTotal($accountId, $include)")
        override fun setAccountNote(accountId: Long, note: String) = write("setAccountNote($accountId, $note)")
        override fun setAccountColor(accountId: Long, colorHex: String?) = write("setAccountColor($accountId, $colorHex)")
        override fun setAccountArchived(accountId: Long, archived: Boolean) = write("setAccountArchived($accountId, $archived)")
        override fun setAccountKind(accountId: Long, kind: uniffi.girocrab_core.AccountKind) =
            write("setAccountKind($accountId, $kind)")
        override fun setAccountOpeningBalance(accountId: Long, cents: Long?, date: String) =
            write("setAccountOpeningBalance($accountId, $cents, $date)")
        override fun correctOfflineBalance(accountId: Long, targetCents: Long): Long? {
            write("correctOfflineBalance($accountId, $targetCents)")
            return 7L
        }

        // 4.5b: manuelle Buchungen. Die Argumente landen vollständig im Aufrufprotokoll.
        var offlineIds: List<Long> = emptyList()

        override fun listOfflineAccountIds(): List<Long> = offlineIds

        override fun saveManualBooking(
            accountId: Long,
            bookingId: Long?,
            setup: CoreManualBookingSetup,
        ): Long {
            val args = listOf(
                accountId.toString(),
                bookingId?.toString() ?: "null",
                setup.bookingDate,
                setup.amountCents.toString(),
                setup.counterparty,
                setup.purpose,
                setup.categoryId?.toString() ?: "null",
                setup.note,
            )
            write("saveManualBooking(" + args.joinToString(", ") + ")")
            return 99L
        }

        override fun deleteManualBooking(bookingId: Long) =
            write("deleteManualBooking($bookingId)")
        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun =
            throw UnsupportedOperationException("Überweisungen laufen hier nicht über den Kern")

        override fun listTransferTemplates(): List<TransferTemplate> = emptyList()
        override fun saveTransferTemplate(template: TransferTemplate): Long =
            throw UnsupportedOperationException("Vorlagen laufen hier nicht über den Kern")
        override fun deleteTransferTemplate(id: Long) =
            throw UnsupportedOperationException("Vorlagen laufen hier nicht über den Kern")
        override fun beginStandingOrder(request: StandingOrderRequest, secret: String, demo: Boolean): TransferRun =
            throw UnsupportedOperationException("Daueraufträge laufen hier nicht über den Kern")

        override fun checkpoint() = Unit
        override fun close() = Unit

        override fun snapshot(): VaultSnapshot {
            reloads++
            return stored
        }

        private fun write(call: String) {
            calls += call
            if (failOn != null && call.startsWith(failOn)) throw IllegalStateException("Schreibfehler im Test")
            stored = answer(call)
            afterSuccessfulWrite?.invoke(call)
        }
        /** Für Batches mit Teilfehlern: Kern-Aggregate nach einem gelungenen Write umschalten. */
        var afterSuccessfulWrite: ((String) -> Unit)? = null

        override fun seedDemoData(): Int = 0
        override fun setTransactionCategory(bookingId: Long, categoryId: Long?) {
            if (failCategoryWriteOn == bookingId) throw IllegalStateException("Schreibfehler im Test")
            write("setTransactionCategory($bookingId, ${categoryId ?: "null"})")
        }
        override fun replaceSplitWithCategory(bookingId: Long, categoryId: Long?) =
            write("replaceSplitWithCategory($bookingId, ${categoryId ?: "null"})")
        override fun updateTransactionNote(bookingId: Long, note: String) = write("updateTransactionNote($bookingId, $note)")
        override fun setTransactionChecked(bookingId: Long, checked: Boolean) =
            write("setTransactionChecked($bookingId, $checked)")
        override fun updateTransactionText(bookingId: Long, counterparty: String, purpose: String) =
            write("updateTransactionText($bookingId, $counterparty, $purpose)")
        override fun setCheckedForIds(ids: List<Long>, checked: Boolean) =
            write("setCheckedForIds(${ids.joinToString()}, $checked)")
        override fun setCheckedForFilter(
            filter: uniffi.girocrab_core.BookingFilter,
            checked: Boolean,
        ): List<Long> {
            write("setCheckedForFilter($checked)")
            return emptyList()
        }
        override fun setBookingTags(bookingId: Long, tagIds: List<Long>) =
            write("setBookingTags($bookingId, ${tagIds.joinToString()})")

        override fun setTransactionSplits(bookingId: Long, splits: List<CoreSplitInput>) =
            write(
                "setTransactionSplits($bookingId, " + splits.joinToString {
                    "${it.amountCents}${it.uuid?.let { uuid -> ":$uuid" } ?: ""}"
                } + ")",
            )

        var splitRows: List<CoreSplit> = emptyList()
        override fun listTransactionSplits(bookingId: Long): List<CoreSplit> = splitRows

        // Der Analyse-Ladepfad fragt auch Tag-Summen ab (#3148); der Fake liefert bewusst keine,
        // damit die Cashflow-/Kategorie-Assertions unabhängig davon bleiben.
        override fun tagTotals(from: String?, to: String?, accountIds: List<Long>): List<CoreTagTotal> =
            emptyList()
        override fun createTag(name: String, colorHex: String) = write("createTag($name, $colorHex)")
        override fun deleteTag(tagId: Long) = write("deleteTag($tagId)")

        override fun renameTag(tagId: Long, name: String) = write("renameTag($tagId, $name)")

        override fun mergeTagInto(sourceId: Long, targetId: Long) = write("mergeTagInto($sourceId, $targetId)")

        override fun setTagColor(tagId: Long, colorHex: String) = write("setTagColor($tagId, $colorHex)")

        override fun reorderTags(ids: List<Long>) = write("reorderTags(${ids.joinToString()})")

        override fun reorderCategories(parentId: Long?, ids: List<Long>) =
            write("reorderCategories(${parentId ?: "null"}, ${ids.joinToString()})")

        override fun ignoreRecurring(seriesKey: String) = write("ignoreRecurring($seriesKey)")

        override fun resetRecurring(seriesKey: String) = write("resetRecurring($seriesKey)")

        override fun markBookingRecurring(
            bookingId: Long,
            interval: RecurrenceInterval,
            customDates: List<String>,
        ) = write(
            "markBookingRecurring($bookingId, ${interval.coreName}, ${customDates.joinToString(",")})",
        )

        override fun listRecurring(accountIds: List<Long>): List<CoreRecurringSeries> = emptyList()
        override fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String) =
            write("createCategory($name, ${parentId ?: "null"}, $sfSymbol, $colorHex)").let { 1L }
        override fun deleteCategory(categoryId: Long) = write("deleteCategory($categoryId)")

        // Bankzugänge (Stufe 3): der Kern führt sie; hier hält der Fake eine kleine Liste.
        var banks: MutableList<uniffi.girocrab_core.BankConnection> = mutableListOf()
        var nextBankId = 1L

        /** Bankleitzahl, die der Schreibpfad mitgegeben hat — leer, wenn er keine kannte. */
        var lastBankCode: String? = null

        override fun addBankConnection(
            connector: String,
            displayName: String,
            loginName: String,
            bankCode: String,
        ): Long {
            lastBankCode = bankCode
            write("addBankConnection($connector, $displayName, $loginName, $bankCode)")
            val id = nextBankId++
            banks.add(coreBank(id, loginName, displayName))
            return id
        }

        override fun addBankConnection(connector: String, displayName: String, loginName: String): Long {
            write("addBankConnection($connector, $displayName, $loginName)")
            val id = nextBankId++
            banks.add(coreBank(id, loginName, displayName))
            return id
        }

        override fun deleteBankConnection(connectionId: Long) {
            write("deleteBankConnection($connectionId)")
            banks.removeAll { it.id == connectionId }
        }

        /** PIN-Werte werden absichtlich nicht in [calls] protokolliert. */
        val pins = mutableMapOf<Long, String?>()

        override fun updateBankConnection(connectionId: Long, displayName: String, loginName: String) {
            write("updateBankConnection($connectionId, $displayName, $loginName)")
            val i = banks.indexOfFirst { it.id == connectionId }
            if (i >= 0) banks[i] = coreBank(connectionId, loginName, displayName)
        }

        override fun setConnectionPin(connectionId: Long, pin: String?) {
            write("setConnectionPin($connectionId, ${if (pin == null) "null" else "gesetzt"})")
            pins[connectionId] = pin
        }

        /** Harmlos und ohne Protokoll: der Auto-Sync-Pfad liest das nur als Vorbedingung. */
        var onConnectionStatus: ((Long) -> Unit)? = null

        override fun connectionStatus(connectionId: Long): ConnectionStatus {
            onConnectionStatus?.invoke(connectionId)
            return ConnectionStatus(
                hasPin = pins[connectionId] != null,
                hasSession = false,
                sessionSavedUnix = null,
                consentValidUntil = null,
            )
        }
        /** Was der Kern zu einer Rollenauswahl gefragt wurde, in Reihenfolge. */
        val roleQuestions = mutableListOf<String>()

        /** Die Einträge, die dieser Fake als "vom Kern beschriftet" zurückgibt. */
        var roleChoices: List<CategoryRoleChoice> = emptyList()

        override fun categoryRoleChoices(
            role: CategoryRole?,
            inheritedRole: CategoryRole,
            hasParent: Boolean,
        ): List<CategoryRoleChoice> {
            roleQuestions += "${role ?: "null"}, $inheritedRole, $hasParent"
            return roleChoices
        }

        override fun setCategoryRole(categoryId: Long, role: CategoryRole?) =
            write("setCategoryRole($categoryId, ${role ?: "null"})")

        // Stufe 3, Schritt 2: der Abruf. Der Fake spielt die Schritte aus `syncSteps` ab, damit die
        // Zustandsmaschine des ViewModels ohne native Bibliothek prüfbar ist.
        val syncSteps = mutableListOf<SyncStep>()
        var syncCodes = mutableListOf<String>()
        var syncSkipped = false
            private set
        var syncCancelled = false
            private set
        /** Wie im UniFFI-Binding: ein Aufruf nach `close()` wirft. */
        var throwAfterClose = false
        /** `cancel`/`close` in der Reihenfolge, in der der Fake sie gesehen hat. */
        val syncRunCalls = mutableListOf<String>()

        /** The Looper every fake bridge step ran on — the dispatcher rule is part of the contract (#3075). */
        var stepLoopers = mutableListOf<Looper?>()
            private set

        /** When set, the next bridge step blocks until it is released (completion-while-blocked). */
        var stepGate: CountDownLatch? = null
        var syncClosed = false
            private set
        var syncFetching = false
        var bankListCalls = 0
            private set

        override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> {
            bankListCalls++
            return banks.toList()
        }

        /** Fails the next `beginSync` once — a retry that the bank refuses before it succeeds. */
        var failNextBeginSync = false

        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun {
            if (failNextBeginSync) {
                failNextBeginSync = false
                throw IllegalStateException("Bank-Fehler im Test")
            }
            write("beginSync($connectionId, $secret, $demo)")
            return object : SyncRun {
                private var index = 0

                private fun next(): SyncStep {
                    stepLoopers.add(Looper.myLooper())
                    stepGate?.await()
                    return syncSteps.getOrElse(index++) { SyncStep.Finished(SyncSummary()) }
                }

                override fun isFetching(): Boolean = syncFetching

                override suspend fun start(): SyncStep = next()

                override suspend fun submitCode(code: String): SyncStep {
                    syncCodes += code
                    return next()
                }

                override suspend fun poll(): SyncStep = next()

                override suspend fun skip(): SyncStep {
                    syncSkipped = true
                    return next()
                }

                override suspend fun cancel() {
                    if (throwAfterClose && syncClosed) {
                        throw IllegalStateException("SyncSession object has already been destroyed")
                    }
                    syncRunCalls += "cancel"
                    syncCancelled = true
                }

                override fun close() {
                    syncRunCalls += "close"
                    syncClosed = true
                }
            }
        }
        // Einstellungen (#1430): der Katalog ist im Test klein und wird vorgegeben.
        var settings: List<uniffi.girocrab_core.SettingEntry> = emptyList()
        var fintsMode = ""

        override fun listSettings(): List<uniffi.girocrab_core.SettingEntry> = settings
        override fun getSetting(key: String): String? = tanStored[key] ?: "geheim:$key"
        override fun setSetting(key: String, value: String) {
            write("setSetting($key, $value)")
            tanStored[key] = value
        }

        // „TAN-Verfahren" (#2047): die Verfahren des letzten Abrufs, die gespeicherte Wahl, der Schlüssel.
        var tanMethods: List<TanMethod> = emptyList()
        val tanStored = mutableMapOf<String, String>()
        var connectionKeys: Map<Long, String> = emptyMap()

        override fun fintsTanFunctions(connectionId: Long): List<TanMethod> = tanMethods
        override fun connectionKey(connectionId: Long): String = connectionKeys[connectionId] ?: "fints:12345678"
        override fun fintsProductIdMode(): String = fintsMode
        override fun setFintsProductIdMode(mode: String) {
            fintsMode = mode
            write("setFintsProductIdMode($mode)")
        }
        override fun fintsProductIdSource(): String = if (fintsMode == "own") "own" else ""

        /**
         * Stufe 3, Rest: Stillabgleich und Konto-Abruf. Die Schritte stehen je Lauf in
         * [quietSteps] / [accountSteps]; der gemeinsame `SyncRun`-Nachbau wie oben.
         */
        val quietSteps = mutableListOf<SyncStep>()
        val quietSecrets = mutableListOf<String>()
        /** Wirft beim `start()` des nächsten stillen Laufs (ein direkter Bankfehler statt eines Schritts). */
        var quietStartError: Throwable? = null
        /** Geteilter Zeiger: der zweite Zugang läuft in [quietSteps] hinter dem ersten weiter. */
        private var quietIndex = 0
        val accountSteps = mutableListOf<SyncStep>()
        val accountCalls = mutableListOf<String>()

        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun {
            if (failOn != null && failOn.startsWith("beginQuietSync")) throw IllegalStateException("Schreibfehler im Test")
            quietSecrets += secret
            // Sichtbarkeits-Marke statt gepolltem Feld (Review #2809): der Test wartet auf dieses
            // Latch, bevor er die Sperre auslöst — der Schreibzugriff auf [quietSecrets] ist damit
            // unter dem happens-before des Latches sicher angekommen.
            quietSyncEntered.countDown()
            // Der Test kann den Kernaufruf hier anhalten: der Zeitraum, in dem ein Abbruch
            // (Sperre, Abriss) zwischen Kernaufruf und Übergabe an [activeSync] liegt.
            beginQuietSyncGate?.await()
            return quietRun()
        }

        /** Blockiert [beginQuietSync], bis der Test die Sperre öffnet — für den Abbruch-Wettlauf. */
        var beginQuietSyncGate: java.util.concurrent.CountDownLatch? = null

        /** Bestätigt: der Kernaufruf ist da (happens-before statt Überkreuz-Poll). */
        var quietSyncEntered: java.util.concurrent.CountDownLatch = java.util.concurrent.CountDownLatch(1)

        /** Bestätigt: der Lauf ist geschlossen — [close] zählt es runter, Überkreuz-Poll fällt weg. */
        var syncClosedSignal: java.util.concurrent.CountDownLatch = java.util.concurrent.CountDownLatch(1)

        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun {
            accountCalls += "beginAccountSync($accountId, $secret, $demo)"
            return quietRun(fresh = true, steps = accountSteps)
        }

        /** Baut denselben Schrittmotor nach wie [beginSync] — die Tests fahren ihn ohne Bank. */
        private fun quietRun(
            fresh: Boolean = false,
            steps: MutableList<SyncStep> = quietSteps,
        ): SyncRun {
            var index = if (fresh) 0 else quietIndex
            return object : SyncRun {
                private fun next(): SyncStep {
                    val step = steps.getOrElse(index) { SyncStep.Finished(SyncSummary()) }
                    if (!fresh) quietIndex = index + 1
                    index++
                    return step
                }

                override fun isFetching(): Boolean = syncFetching
                override suspend fun start(): SyncStep {
                    quietStartError?.let { val error = it; quietStartError = null; throw error }
                    return next()
                }
                override suspend fun submitCode(code: String): SyncStep {
                    syncCodes += code
                    return next()
                }
                override suspend fun poll(): SyncStep = next()
                override suspend fun skip(): SyncStep {
                    syncSkipped = true
                    return next()
                }
                override suspend fun cancel() {
                    syncCancelled = true
                }
                override fun close() {
                    syncClosed = true
                    syncClosedSignal.countDown()
                }
            }
        }

        // The rules belong to their own test; a fake that silently accepted them would hide wiring.
        override fun saveRule(rule: uniffi.girocrab_core.Rule): Long = notWired()
        override fun deleteRule(ruleId: Long) = notWired()
        override fun applyRules(onlyUncategorized: Boolean): Int = notWired()
        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = notWired()
        override fun previewRule(rule: uniffi.girocrab_core.Rule, limit: Int): List<uniffi.girocrab_core.Booking> =
            notWired()

        // #2401: der Tresor dieses Tests kennt keine Empfänger; ein Fehler hier würde als
        // Fehlermeldung im Zustand landen und die Schreibprüfungen darunter stören.
        override fun knownRecipients(): List<uniffi.girocrab_core.KnownRecipient> = emptyList()

        // 4.8b: Händler-Domain schreibt wie der Kern und merkt den Aufruf; Logo holt kein Test hier.
        override fun setMerchantDomain(merchantKey: String, domain: String?): String? {
            write("setMerchantDomain($merchantKey, $domain)")
            return domain?.trim()?.takeIf { it.contains('.') }
        }
        override suspend fun fetchLogo(domain: String): ByteArray? = null

        // 3.4 (#3148): die Auswertung liest die Summen aus dem Kern; der Fake hält beide Listen bereit.
        /** #4102 review: gezielter Fehler für eine ID in einem teilweise gelungenen Batch. */
        var failCategoryWriteOn: Long? = null
        var analyticsCashflow: List<CorePeriodCashflow> = emptyList()
        var analyticsCategories: List<CoreCategory> = emptyList()
        // Monatsaggregat für die Budgetnutzung (# CodeRabbit #3189 review).
        var analyticsCategoriesMonth: List<CoreCategory> = emptyList()
        /** #4102 review: der Kern liefert „Ohne Kategorie“ als Aggregat, nie als ID-0-Zeile. */
        var analyticsUncategorizedCents: Long = 0L
        /** Simuliert einen Kern-Lesefehler für Auswertung/Monatskopf, ohne einen Write zu beeinflussen. */
        var failCoreRead: String? = null

        var flowResult: FlowTotals? = null
        override fun selectionFlow(
            accountIds: List<Long>,
            dateFrom: String?,
            dateTo: String?,
        ): FlowTotals? {
            flowCalls += "selectionFlow($accountIds, $dateFrom, $dateTo)"
            return flowResult
        }

        /** Kategorie-/tag-gefilterte Kernabfrage für die Teilbetragsanzeige der Splitbuchung (#3148); Lesepfad, eigene Liste. */
        val shownQueries = java.util.Collections.synchronizedList(mutableListOf<String>())
        var shownResult: Map<Long, Long> = emptyMap()
        override fun splitShownCents(
            accountIds: List<Long>,
            categoryId: Long?,
            tagId: Long?,
        ): Map<Long, Long> {
            shownQueries += "splitShownCents($accountIds, $categoryId, $tagId)"
            return shownResult
        }

        override fun cashflowByPeriod(
            granularity: CorePeriodGranularity,
            count: Int,
            accountIds: List<Long>?,
            respectInTotal: Boolean,
        ): List<CorePeriodCashflow> {
            coreReadCalls += "cashflowByPeriod($granularity, $count, $accountIds, $respectInTotal)"
            if (failCoreRead == "cashflowByPeriod") throw IllegalStateException("Kern-Lesefehler im Test")
            return analyticsCashflow
        }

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
        ): List<CoreCategory> {
            coreReadCalls += "listCategoriesFilteredAmount($dateFrom, $dateTo, $accountIds, $checked, $direction, untaggedOnly=$untaggedOnly)"
            if (failCoreRead == "listCategoriesFilteredAmount") throw IllegalStateException("Kern-Lesefehler im Test")
            // Die Monats-Query beginnt am ersten des laufenden Monats (# CodeRabbit #3189 review).
            val monthList = dateFrom != null && dateFrom == LocalDate.now().withDayOfMonth(1).toString()
            return if (monthList) analyticsCategoriesMonth else analyticsCategories
        }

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
        ): Long {
            coreReadCalls += "uncategorizedFilteredAmount($dateFrom, $dateTo, $accountIds, $checked, $direction, $tagIds, untaggedOnly=$untaggedOnly)"
            if (failCoreRead == "uncategorizedFilteredAmount") throw IllegalStateException("Kern-Lesefehler im Test")
            return analyticsUncategorizedCents
        }

        override fun setCategoryBudget(categoryId: Long, budgetCents: Long?) =
            write("setCategoryBudget($categoryId, ${budgetCents ?: "null"})")

        // 3.4 (#3148): Budgetfortschritt und KPI-Shares lesen aus dem Kern; der Fake hält steuerbare
        // Ergebnisse und getrennte Aufruflisten (nicht in `calls`, das bleibt write-only).
        var budgetProgress: List<CoreCategoryBudgetProgress> = emptyList()
        var kpiShares: List<CoreKpiShare> = emptyList()
        val budgetProgressCalls = java.util.Collections.synchronizedList(mutableListOf<String>())
        val kpiCalls = java.util.Collections.synchronizedList(mutableListOf<String>())
        var budgetProgressGate: CountDownLatch? = null
        val budgetProgressEntered = CountDownLatch(1)
        val budgetProgressDone = CountDownLatch(1)
        var kpiGate: CountDownLatch? = null
        val kpiEntered = CountDownLatch(1)
        val kpiDone = CountDownLatch(1)

        override fun listCategoryBudgetProgress(year: Int, month: Int): List<CoreCategoryBudgetProgress> {
            budgetProgressCalls += "listCategoryBudgetProgress($year, $month)"
            budgetProgressEntered.countDown()
            budgetProgressGate?.await(5, TimeUnit.SECONDS)
            try {
                return budgetProgress
            } finally {
                budgetProgressDone.countDown()
            }
        }

        override fun bookingKpiShares(ids: List<Long>): List<CoreKpiShare> {
            kpiCalls += "bookingKpiShares(${ids.joinToString(",")})"
            kpiEntered.countDown()
            kpiGate?.await(5, TimeUnit.SECONDS)
            try {
                return kpiShares
            } finally {
                kpiDone.countDown()
            }
        }

        private fun notWired(): Nothing = throw UnsupportedOperationException("not part of this test")
    }

    /**
     * Dieselbe Wahl erneut schreibt nichts (#931, ADR 0003): `set_category_role` stempelt `role_ms`,
     * und eine nie gewählte Rolle gilt danach als gewählt — Importe und Updates fassen die
     * Kategorie dann nicht mehr an.
     */
    @Test
    fun choosingTheStoredRoleAgainWritesNothing() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        val stored = Category(id = "7", name = "Wohnen", role = CategoryRole.Investment)
        vm.adoptOwnVault(VaultSnapshot(categories = listOf(stored)), vault)

        vm.setCategoryRole("7", CategoryRole.Investment)
        await(vm)

        assertEquals("gleiche Wahl: kein Schreibzugriff auf den Kern", emptyList<String>(), vault.calls)
        assertEquals("gelesen wird trotzdem", 1, vault.reloads)
    }

    /** Eine andere Wahl geht an den Kern — auch das Zurücksetzen auf „erben" (`null`). */
    @Test
    fun aDifferentRoleReachesTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        val stored = Category(id = "7", name = "Wohnen", role = CategoryRole.Investment)
        vm.adoptOwnVault(VaultSnapshot(categories = listOf(stored)), vault)

        vm.setCategoryRole("7", null)
        await(vm)

        assertEquals(listOf("setCategoryRole(7, null)"), vault.calls)
    }

    /** iOS `OwnProductIDField.commit`: der Eintrag wird gespeichert und auf `own` geschaltet. */
    @Test
    fun theOwnFintsRegistrationReachesTheCoreAsSettingAndMode() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.setFintsProductId(" 12AB-3 ")
        vm.commitFintsProductId()
        await(vm)

        assertEquals(
            listOf("setSetting(fints.product_id, 12AB-3)", "setFintsProductIdMode(own)"),
            vault.calls,
        )
    }

    /** Ein leerer Eintrag ändert nichts — die gespeicherte Nummer wird nie versehentlich gelöscht. */
    @Test
    fun anEmptyRegistrationChangesNothing() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.setFintsProductId("   ")
        vm.commitFintsProductId()
        await(vm)

        assertEquals("leerer Eintrag: kein Schreibzugriff", emptyList<String>(), vault.calls)
    }

    /** Nach dem Sperren bleibt die Build-Eigenschaft bestehen: Einstellungen zeigen keine falsche Warnung. */
    @Test
    fun theBuildAvailabilitySurvivesALock() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        val before = vm.state.value.fintsBuiltinAvailable

        vm.lock(); await(vm)

        assertEquals("gesperrt: der Status bleibt", before, vm.state.value.fintsBuiltinAvailable)
    }

    /** Nach dem Speichern ist der getippte Entwurf weg — die Nummer wird nie im Klartext angezeigt. */
    @Test
    fun aCommittedRegistrationLeavesTheDraft() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.setFintsProductId("12AB-3")
        vm.commitFintsProductId()
        await(vm)

        assertEquals("der Entwurf ist nach dem Speichern geleert", "", vm.state.value.fintsProductId)
    }

    @Test
    fun theRoleChoicesComeFromTheCoreUnchanged() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        val choices = listOf(
            CategoryRoleChoice(role = null, label = "Standard (Konsum)", selected = true),
            CategoryRoleChoice(role = CategoryRole.Income, label = "Einkommen", selected = false),
        )
        vault.roleChoices = choices
        val category = Category(id = "7", name = "Wohnen", inheritedRole = CategoryRole.Consumption)
        vm.adoptOwnVault(VaultSnapshot(categories = listOf(category)), vault)

        assertEquals(choices, vm.categoryRoleChoices(category))
        assertEquals(
            "die Frage geht genau so an den Kern, wie die Auswahl sie braucht",
            listOf("null, Consumption, false"),
            vault.roleQuestions,
        )
    }

    /** Ohne Kern-Handle (Demo) gibt es keine Beschriftung: der Kern liefert sie, nicht Kotlin. */
    @Test
    fun withoutAHandleThereAreNoRoleChoices() {
        val vm = AppViewModel()
        val category = Category(id = "c_1", name = "Wohnen")

        assertNull(vm.categoryRoleChoices(category))
    }

    @Test
    fun aCategoryWriteReachesTheCoreAndTheScreenShowsTheCore() {
        val vm = AppViewModel()
        // The core on the other side of the call stores category 9, not the 3 that was asked for.
        val vault = RecordingVault(answer = { VaultSnapshot(bookings = listOf(booking(categoryId = "9"))) })
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setCategory("7", "3")
        await(vm)

        assertEquals(listOf("setTransactionCategory(7, 3)"), vault.calls)
        assertEquals("one reload after the write", 1, vault.reloads)
        assertEquals(
            "the reloaded value, not the one the screen would have guessed",
            "9",
            vm.state.value.data.bookings.single().categoryId,
        )
        assertNull(vm.state.value.error)
        assertFalse("nothing is left in flight", vm.state.value.saving)
    }

    @Test
    fun aFailedWriteShowsTheMessageAndKeepsTheStoredData() {
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "setTransactionCategory")
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setCategory("7", "3")
        await(vm)

        assertNull(
            "nothing was written, so nothing may be shown either",
            vm.state.value.data.bookings.single().categoryId,
        )
        val error = vm.state.value.error
        assertNotNull("a rejected write must not stay silent", error)
        assertTrue("unexpected message: $error", error!!.contains("Kategorie speichern fehlgeschlagen"))
        assertTrue("the core's reason is part of the message: $error", error.contains("Schreibfehler im Test"))
        assertEquals("no reload after a failed write", 0, vault.reloads)
        assertFalse(vm.state.value.saving)
    }

    /** 4.5a, iOS `updateText`: Gegenpartei und Verwendungszweck gehen an den Kern, nicht in den Snapshot. */
    @Test
    fun theTextCorrectionReachesTheCoreAndTheScreenShowsTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault(
            answer = {
                VaultSnapshot(
                    bookings = listOf(booking().copy(counterparty = "Kern", purpose = "Kern-Zweck")),
                )
            },
        )
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.updateTransactionText("7", "Korrektur", "Neuer Zweck")
        await(vm)

        assertEquals(listOf("updateTransactionText(7, Korrektur, Neuer Zweck)"), vault.calls)
        assertEquals("one reload after the write", 1, vault.reloads)
        val stored = vm.state.value.data.bookings.single()
        assertEquals("the core's answer, not the local edit", "Kern", stored.counterparty)
        assertEquals("Kern-Zweck", stored.purpose)
        assertNull(vm.state.value.error)
        assertFalse(vm.state.value.saving)
    }

    /** 4.5a: „Alle als gelesen“ schreibt genau die sichtbaren Ids; die Rücknahme dieselben wieder auf ungeprüft. */
    @Test
    fun markAllCheckedWritesTheVisibleIdsAndUndoRestoresThem() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(
            VaultSnapshot(
                bookings = listOf(
                    booking(id = "7", checked = false),
                    booking(id = "9", checked = false),
                ),
            ),
            vault,
        )

        vm.markAllChecked(listOf("7", "9"))
        await(vm)

        assertEquals(listOf("setCheckedForIds(7, 9, true)"), vault.calls)
        assertEquals("die Snackbar merkt sich die geänderten Ids", listOf("7", "9"), vm.state.value.undoCheckedIds)
        assertEquals("one reload after the write", 1, vault.reloads)

        vm.undoMarkAllChecked()
        await(vm)

        assertEquals(
            listOf("setCheckedForIds(7, 9, true)", "setCheckedForIds(7, 9, false)"),
            vault.calls,
        )
        assertTrue("nach der Rücknahme nichts mehr zurückzunehmen", vm.state.value.undoCheckedIds.isEmpty())
        assertEquals("auch die Rücknahme liest den Kern neu", 2, vault.reloads)
    }

    /**
     * #1430: die Teile gehen an den Kern (`set_transaction_splits`, vorher nur in den Speicherabzug).
     * Die vorhandene Identität eines Teils muss mit — ohne sie bekäme bei jedem Speichern jeder Teil
     * eine neue, und eine Verknüpfung daran (Erstattung) wäre weg.
     */
    @Test
    fun aSplitWriteReachesTheCoreWithThePartIdentities() {
        val kept = SplitPart(categoryId = "3", amountCents = -4_00, note = "A", uuid = "teil-a")
        val fresh = SplitPart(categoryId = null, amountCents = -8_34, note = "B")
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { VaultSnapshot(bookings = listOf(booking(splits = listOf(kept, fresh)))) })
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setSplits("7", listOf(kept, fresh))
        await(vm)

        assertEquals(listOf("setTransactionSplits(7, -400:teil-a, -834)"), vault.calls)
        assertEquals("one reload after the write", 1, vault.reloads)
        assertEquals("the core's answer, not the local edit", 2, vm.state.value.data.bookings.single().splits.size)
        assertNull(vm.state.value.error)
    }

    /** Stufe 3, Schritt 1: ein Bankzugang wird im Tresor angelegt, nicht im Zustand der App. */
    @Test
    fun aBankConnectionGoesToTheCoreAndComesBack() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.addBankConnection(ConnectorKind.FinTS, "Testbank", "demo")
        await(vm)

        assertEquals(listOf("addBankConnection(FinTS, Testbank, demo)"), vault.calls)
        assertEquals("die Liste kommt aus dem Kern", 1, vm.state.value.bankConnections.size)
        val row = vm.state.value.bankConnections.single()
        assertEquals("Testbank", row.displayName)
        assertEquals("demo", row.loginName)
        assertEquals(ConnectorKind.FinTS, row.connector)
        assertNull(vm.state.value.error)
    }

/** #1430: eine Einstellung liegt im Tresor, nicht im Zustand der App. */
    @Test
    fun aVaultSettingGoesToTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setVaultSetting("comdirect.client_id", "kunden-id")
        await(vm)

        assertEquals(listOf("setSetting(comdirect.client_id, kunden-id)"), vault.calls)
        assertNull(vm.state.value.error)
        assertFalse("nichts bleibt in Arbeit", vm.state.value.saving)
    }

/**
     * iOS startet nach dem Anlegen den ersten Abruf (`AppModel+Connections.swift`,
     * `addConnectionStored` → `requestSync`): die Oberfläche fragt dann frisch nach der PIN.
     * Android durfte den Zugang nicht still stehen lassen — „hinzugefügt, aber nichts passiert".
     */
    @Test
    fun afterAddingABankTheFirstSyncIsAskedFor() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.addBankConnection(ConnectorKind.FinTS, "Testbank", "demo")
        await(vm)

        val askedFor = vm.state.value.syncPinFor
        assertNotNull("nach dem Anlegen wartet die PIN-Abfrage", askedFor)
        assertEquals("Testbank", askedFor!!.displayName)
        assertNull(vm.state.value.error)
    }

    /**
     * Die im Anlege-Dialog eingegebene PIN geht an den ersten Abruf: sie wird nicht weggeworfen
     * und nicht gleich noch einmal abgefragt. Gespeichert wird sie nicht — der Kern bekommt sie
     * nur mit diesem einen `beginSync`.
     */
    @Test
    fun aPinFromTheAddDialogStartsTheFirstSyncWithoutAskingAgain() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.addBankConnection(ConnectorKind.FinTS, "Testbank", "demo", pin = "12345")
        await(vm)
        runBlocking { vm.lastSync?.join() }

        assertNull("keine zweite PIN-Abfrage", vm.state.value.syncPinFor)
        assertTrue(
            "der Abruf bekommt die PIN aus dem Dialog: ${vault.calls}",
            vault.calls.contains("beginSync(1, 12345, false)"),
        )
        assertNull(vm.state.value.error)
    }

    @Test
    fun aSecondBankWithTheSameLoginIsRefused() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(3, "demo", "Alte Bank"))
            nextBankId = 4
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.addBankConnection(ConnectorKind.FinTS, "Neue Bank", "demo")
        await(vm)

        assertEquals("nichts geschrieben", emptyList<String>(), vault.calls)
        val error = vm.state.value.error.orEmpty()
        assertTrue("die Meldung nennt den bestehenden Zugang: $error", error.contains("Alte Bank"))
        assertEquals("die Liste bleibt, wie sie war", 1, vm.state.value.bankConnections.size)
    }

    /**
     * Ein offener Fehler bleibt stehen, bis er geschlossen oder ersetzt wird: ein neuer Abruf
     * darf die Meldung nicht wegziehen, solange der Nutzer sie liest (Review zu #2862).
     */
    @Test
    fun aNewRetrievalKeepsTheOldError() {
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "beginSync")
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.startSync(6, "")
        // The sync runs on lastSync, not lastWrite: `await` would return at once and read the
        // state before failSync set the message (found by the first instrumented CI run).
        runBlocking { vm.lastSync?.join() }
        val before = vm.state.value.error
        assertNotNull("der Abruf ist mit einer Meldung gescheitert", before)

        vm.requestSync(
            BankConnection(id = 6, connector = ConnectorKind.FinTS, connectorLabel = "FinTS", displayName = "Testbank", loginName = "demo"),
        )
        runBlocking { vm.lastSync?.join() }

        assertEquals("ein neuer Abruf löscht die alte Meldung nicht", before, vm.state.value.error)
    }

    /**
     * A retry that the bank first refuses and then completes must not wipe the message of the
     * failed attempt: the reload behind the finished run (`finishSync` → `runBankWrite`) keeps an
     * undismissed error until the user closes it or a newer error replaces it (review #2862).
     */
    @Test
    fun aCompletedRetryKeepsTheOldError() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(6, "demo", "Testbank"))
            syncSteps += SyncStep.Finished(SyncSummary(transactionsImported = 4))
            failNextBeginSync = true
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startSync(6, "")
        runBlocking { vm.lastSync?.join() }
        val before = vm.state.value.error
        assertNotNull("der erste Abruf scheitert sichtbar", before)
        assertTrue("unexpected message: $before", before!!.contains("Abruf fehlgeschlagen"))

        vm.startSync(6, "")
        runBlocking { vm.lastSync?.join() }

        assertEquals(
            "der geglückte Retry löscht die alte Meldung nicht",
            before,
            vm.state.value.error,
        )
        assertEquals("der Retry selbst ist durch", "4 neue Buchungen", vm.state.value.syncNotice)
        vm.clearError()
        assertNull("der Schließen-Knopf räumt die Meldung ab", vm.state.value.error)
    }

    /**
     * #2660-Review: die Prüfung auf gleiche Anmeldenamen lief im Aufrufer gegen `_state`. Zwei
     * Anfragen kurz hintereinander sahen dort beide eine leere Liste und legten den Zugang doppelt
     * an. Jetzt wird im Schreibzugriff gegen den Tresor geprüft.
     */
    @Test
    fun twoAddsInARowCannotBothCreateTheSameLogin() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.addBankConnection(ConnectorKind.FinTS, "Erste Bank", "demo")
        vm.addBankConnection(ConnectorKind.FinTS, "Zweite Bank", "demo")
        await(vm)

        assertEquals(
            "nur der erste Zugang erreicht den Kern",
            listOf("addBankConnection(FinTS, Erste Bank, demo)"),
            vault.calls,
        )
        assertNotNull("die zweite Anfrage wird abgelehnt", vm.state.value.error)
        assertEquals("ein Zugang", 1, vm.state.value.bankConnections.size)
    }

    /** Die FinTS-Wahl ist ein Kern-Schluessel (`fints_product_id_mode`), kein App-Feld: der
     *  Commit schreibt Nummer und Modus zusammen (`commitFintsProductId`, #1430). */
    @Test
    fun theFintsChoiceGoesToTheCoreAsMode() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        // Der Reload aus dem Annehmen liest den Fake VOR dem Commit (Modus "") und würde
        // `useOwnFintsId` sonst nach dem Commit wieder auf false ziehen — erst auswarten.
        runBlocking { vm.settingsLoad?.join() }

        vm.setOwnFintsId(true)
        vm.setFintsProductId("0987654321")
        vm.commitFintsProductId()
        await(vm)

        assertEquals(
            listOf("setSetting(fints.product_id, 0987654321)", "setFintsProductIdMode(own)"),
            vault.calls,
        )
        assertEquals("own", vault.fintsMode)
        assertTrue(vm.state.value.useOwnFintsId)
    }

/** Beim Oeffnen kommen die Einstellungen aus dem Tresor - Geheimnisse ohne Wert. */
    @Test
    fun openingTheVaultReadsTheSettingsFromIt() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            fintsMode = "own"
            settings = listOf(
                setting(key = "fints.product_id", secret = true, hasValue = true),
                setting(key = "comdirect.client_id", secret = false, hasValue = false),
            )
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        runBlocking { vm.settingsLoad?.join() }

        assertEquals("beide Eintraege", 2, vm.state.value.settings.size)
        val secret = vm.state.value.settings.single { it.key == "fints.product_id" }
        assertTrue("als Geheimnis gekennzeichnet", secret.isSecret)
        assertEquals("ohne Wert in der Liste", "", secret.value)
        assertTrue("gesetzt", secret.hasValue)
        assertTrue("die Registrierung kommt aus dem Tresor", vm.state.value.useOwnFintsId)
    }

    private fun setting(key: String, secret: Boolean, hasValue: Boolean) =
        uniffi.girocrab_core.SettingEntry(
            key = key,
            label = key,
            help = "",
            group = "Test",
            groupTitle = "Test",
            value = if (secret) "" else "wert",
            isSecret = secret,
            hasValue = hasValue,
        )

    /**
     * Die Bankleitzahl gehört zum Zugang (#2660 review): der Kern schlüsselt FinTS-Zugänge als
     * `fints:<blz>` und findet darüber die FinTS-URL des Instituts. Ohne sie fielen zwei Banken
     * mit demselben Login zusammen.
     */
    @Test
    fun theBankCodeReachesTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.addBankConnection(ConnectorKind.FinTS, "DKB", "demo", bankCode = "12030000")
        await(vm)

        assertEquals(
            listOf("addBankConnection(FinTS, DKB, demo, 12030000)"),
            vault.calls,
        )
        assertEquals("12030000", vault.lastBankCode)
    }

    /** Ein leerer Anmeldename ist ein Eingabefehler und erreicht den Kern nicht. */
    @Test
    fun aBlankLoginNeverReachesTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.addBankConnection(ConnectorKind.FinTS, "Testbank", "   ")
        await(vm)

        assertEquals("kein Schreibzugriff", emptyList<String>(), vault.calls)
        assertNotNull("aber eine Meldung", vm.state.value.error)
    }

    /** Löschen geht über den Kern; die Liste danach ist die des Tresors. */
    @Test
    fun deletingABankConnectionReloadsTheListFromTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Testbank"))
            nextBankId = 8
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }
        assertEquals("gelesen beim Öffnen", 1, vm.state.value.bankConnections.size)

        vm.deleteBankConnection(7)
        await(vm)

        assertEquals(listOf("deleteBankConnection(7)"), vault.calls)
        assertEquals("die Liste ist leer", 0, vm.state.value.bankConnections.size)
    }

    /** Stufe 3: Name und Anmeldename eines Zugangs — und die PIN — gehen über den Kern. */
    @Test
    fun aBankConnectionCanBeRenamedAndGivenAPinThroughTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply { banks.add(coreBank(7, "alt", "Alte Bank")) }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.updateBankConnection(7, "  Neue Bank  ", "  neu  ", pin = "1234")
        await(vm)

        val relevant = vault.calls.filter {
            it.startsWith("updateBankConnection") || it.startsWith("setConnectionPin")
        }
        assertEquals(
            listOf("updateBankConnection(7, Neue Bank, neu)", "setConnectionPin(7, gesetzt)"),
            relevant,
        )
        assertEquals("1234", vault.pins[7])
        assertEquals("Neue Bank", vm.state.value.bankConnections.first().displayName)
        assertEquals("neu", vm.state.value.bankConnections.first().loginName)
    }

    /** Ein Namenswechsel, der den Kern zum Zusammenführen zweier Zugänge zwingt, wird abgelehnt. */
    @Test
    fun aCollidingBankConnectionRenameIsRejectedBeforeThePinWrite() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "alpha", "Erste Bank"))
            banks.add(coreBank(8, "beta", "Zweite Bank"))
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.updateBankConnection(8, "Zweite Bank", "alpha", pin = "1234")
        await(vm)

        assertTrue(
            "weder Umbenennen noch PIN-Schreiben",
            vault.calls.none {
                it.startsWith("updateBankConnection") || it.startsWith("setConnectionPin")
            },
        )
        assertNotNull(vm.state.value.error)
    }

    /** Eine gespeicherte PIN lässt sich entfernen, ohne den Zugang zu löschen. */
    @Test
    fun aStoredPinCanBeRemovedThroughTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Testbank"))
            pins[7] = "1234"
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.updateBankConnection(7, "Testbank", "demo", clearPin = true)
        await(vm)

        assertEquals(
            listOf("updateBankConnection(7, Testbank, demo)", "setConnectionPin(7, null)"),
            vault.calls.filter {
                it.startsWith("updateBankConnection") || it.startsWith("setConnectionPin")
            },
        )
        assertTrue(vault.pins.getValue(7) == null)
    }

    /**
     * „TAN-Verfahren" (#2047): eine Wahl, die die Bank nicht mehr anbietet, zeigt der Dialog als
     * „Automatisch" — so wählt auch der Kern beim nächsten Abruf.
     */
    @Test
    fun aTanChoiceTheBankNoLongerOffersShowsAsAutomatic() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            tanMethods = listOf(TanMethod("921", "pushTAN"))
            tanStored[TanChoice.key(7)] = "942"
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.openTanChoice(finTsLogin(lastSyncUnix = 1))
        runBlocking { vm.tanLoad?.join() }

        val choice = vm.state.value.tanChoice
        assertNotNull("der Dialog ist offen", choice)
        assertEquals("", choice!!.stored)
        assertEquals(listOf(TanMethod("921", "pushTAN")), choice.offered)
        assertFalse(choice.keyFile)
    }

    /** Speichern schreibt `fints.tan_function.<id>` und schließt den Dialog erst danach. */
    @Test
    fun savingATanChoiceWritesTheSettingAndCloses() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply { tanMethods = listOf(TanMethod("921", "pushTAN")) }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        vm.openTanChoice(finTsLogin())
        runBlocking { vm.tanLoad?.join() }

        vm.saveTanChoice("921")
        await(vm)

        assertEquals(listOf("setSetting(fints.tan_function.7, 921)"), vault.calls)
        assertNull("der Dialog ist zu", vm.state.value.tanChoice)
        assertNull(vm.state.value.error)
    }

    /** Scheitert das Schreiben, bleibt der Dialog mit der Meldung offen. */
    @Test
    fun aFailedTanChoiceKeepsTheDialogOpen() {
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "setSetting").apply { tanMethods = listOf(TanMethod("921", "pushTAN")) }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        vm.openTanChoice(finTsLogin())
        runBlocking { vm.tanLoad?.join() }

        vm.saveTanChoice("921")
        await(vm)

        assertNotNull("der Dialog bleibt offen", vm.state.value.tanChoice)
        assertNotNull("mit einer Meldung", vm.state.value.error)
        assertFalse(vm.state.value.saving)
    }

    /** Ein Zugang mit Schlüsseldatei (RAH-10) braucht keine TAN; der Dialog sagt das. */
    @Test
    fun aKeyFileLoginHasNoTanChoice() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply { connectionKeys = mapOf(7L to "fints:12345678:rah10") }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.openTanChoice(finTsLogin())
        runBlocking { vm.tanLoad?.join() }

        assertTrue(vm.state.value.tanChoice!!.keyFile)
    }

    private fun finTsLogin(lastSyncUnix: Long? = null) = BankConnection(
        id = 7, connector = ConnectorKind.FinTS, connectorLabel = "FinTS", displayName = "Testbank",
        loginName = "demo", lastSyncUnix = lastSyncUnix,
    )

    /** A demo id must not be coerced into a number: it would write to a different row. */
    @Test
    fun aDemoIdFailsLoudlyInsteadOfWritingSomewhereElse() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking(id = "b_tr_1"))), vault)

        vm.setCategory("b_tr_1", "3")
        await(vm)

        val error = vm.state.value.error
        assertNotNull(error)
        assertTrue("unexpected message: $error", error!!.contains("keine Kern-Id"))
        assertTrue("nothing reached the core", vault.calls.isEmpty())
    }

    /** Without a handle (the demo snapshot) the local edit stays the only truth, as before. */
    @Test
    fun withoutAHandleTheEditStaysLocal() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault = null)

        vm.setCategory("7", "3")
        await(vm)

        assertEquals("3", vm.state.value.data.bookings.single().categoryId)
        assertNull(vm.state.value.error)
        assertFalse(vm.state.value.saving)
    }

    /**
     * The sheet saves the note when the field is left (`NoteField`), so the write goes straight
     * through — no delay, nothing to lose on a lock.
     */
    @Test
    fun aNoteGoesStraightThrough() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setNote("7", "Notiz")
        await(vm)

        assertEquals(listOf("updateTransactionNote(7, Notiz)"), vault.calls)
        assertEquals(1, vault.reloads)
    }

    /**
     * Two quick taps: the second write must see what the first one stored, otherwise it repeats the
     * first value instead of toggling back (review on this PR).
     */
    @Test
    fun twoQuickTapsToggleBackInsteadOfWritingTheSameValueTwice() {
        var stored = true
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { call ->
            if (call.startsWith("setTransactionChecked")) {
                stored = call.substringAfter(", ").removeSuffix(")").toBoolean()
            }
            VaultSnapshot(bookings = listOf(booking(checked = stored)))
        })
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking(checked = true))), vault)

        vm.toggleBookingChecked("7")
        vm.toggleBookingChecked("7")
        await(vm)

        assertEquals(listOf("setTransactionChecked(7, false)", "setTransactionChecked(7, true)"), vault.calls)
        assertTrue("the screen ends on the second tap", vm.state.value.data.bookings.single().checked)
    }

    /** Same for tags: `set_booking_tags` replaces the whole set, so the second tap must include the first. */
    @Test
    fun twoQuickTagTapsKeepBothTags() {
        var stored: Set<String> = emptySet()
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { call ->
            if (call.startsWith("setBookingTags")) {
                stored = call.removePrefix("setBookingTags(7, ").removeSuffix(")")
                    .split(",").map { it.trim() }.filter { it.isNotEmpty() }.toSet()
            }
            VaultSnapshot(bookings = listOf(booking().copy(tagIds = stored)))
        })
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.toggleTag("7", "1")
        vm.toggleTag("7", "2")
        await(vm)

        assertEquals(listOf("setBookingTags(7, 1)", "setBookingTags(7, 1, 2)"), vault.calls)
    }

    @Test
    fun writesKeepTheOrderTheyWereMadeIn() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)

        vm.setCategory("7", "3")
        vm.addTag("Spende", 0xFF00FF00)

        await(vm)
        assertEquals(
            listOf("setTransactionCategory(7, 3)", "createTag(Spende, #00FF00)"),
            vault.calls,
        )
    }

    @Test
    fun exportSurvivesRecreationBeforeTheResultAndDuringTheWrite() {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val destination = File.createTempFile("test-export-", ".girocrab-backup", app.cacheDir)
        val writeStarted = CountDownLatch(1)
        val allowFinish = CountDownLatch(1)
        val vault = RecordingVault(beforeWriteBackup = {
            writeStarted.countDown()
            check(allowFinish.await(15, TimeUnit.SECONDS)) { "Export was not released" }
        })
        val intent = Intent(app, MainActivity::class.java).putExtra("skip_intro", true)
        try {
            ActivityScenario.launch<MainActivity>(intent).use { scenario ->
                try {
                    lateinit var vm: AppViewModel
                    lateinit var job: Job
                    scenario.onActivity { activity ->
                        vm = ViewModelProvider(activity)[AppViewModel::class.java]
                        vm.adoptOwnVault(VaultSnapshot(), vault)
                        assertTrue(vm.prepareBackupExport("geheim1234"))
                    }

                    scenario.recreate()
                    scenario.onActivity { activity ->
                        assertSame(vm, ViewModelProvider(activity)[AppViewModel::class.java])
                        job = checkNotNull(vm.finishBackupExport(Uri.fromFile(destination), app))
                    }
                    assertTrue("the first writer entered the core", writeStarted.await(5, TimeUnit.SECONDS))

                    scenario.recreate()
                    scenario.onActivity { activity ->
                        val retained = ViewModelProvider(activity)[AppViewModel::class.java]
                        assertSame(vm, retained)
                        assertTrue(retained.backup.value.busy)
                        assertFalse(retained.prepareBackupExport("anderes1234"))
                        assertFalse(retained.prepareBackupRestore())
                        assertTrue(retained.backup.value.problem.orEmpty().contains("bereits"))
                    }

                    allowFinish.countDown()
                    runBlocking { job.join() }
                    assertFalse(vm.backup.value.busy)
                    assertTrue(vm.backup.value.problem.orEmpty().contains("bereits"))
                    assertEquals("geheim1234", vault.backupPassword)
                    assertEquals("Test-Sicherung", destination.readText())
                    assertFalse(File(checkNotNull(vault.backupPath)).exists())
                } finally {
                    allowFinish.countDown()
                }
            }
        } finally {
            destination.delete()
        }
    }

    @Test
    fun aFailedBackupReportsTheCoresReason() = runBlocking {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val destination = File.createTempFile("test-export-", ".girocrab-backup", app.cacheDir)
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "writeBackup")
        try {
            withContext(Dispatchers.Main) {
                vm.adoptOwnVault(VaultSnapshot(), vault)
                assertTrue(vm.prepareBackupExport("geheim1234"))
                checkNotNull(vm.finishBackupExport(Uri.fromFile(destination), app))
            }.join()

            assertFalse(vm.backup.value.busy)
            assertTrue(vm.backup.value.problem.orEmpty().contains("Schreibfehler im Test"))
            assertEquals(0L, destination.length())
        } finally {
            destination.delete()
        }
    }

    @Test
    fun cancellingTheDestinationPickerLetsASecondExportStart() = runBlocking(Dispatchers.Main) {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val vm = AppViewModel()
        assertTrue(vm.prepareBackupExport("geheim1234"))
        assertNull(vm.finishBackupExport(null, app))
        assertFalse(vm.backup.value.busy)
        assertTrue(vm.prepareBackupExport("anderes1234"))
        assertNull(vm.finishBackupExport(null, app))
    }

    @Test
    fun aRestoreHandsThePasswordToTheCoreAndLocksTheVault() = runBlocking {
        val vault = RecordingVault()
        val vm = AppViewModel()
        withContext(Dispatchers.Main) { vm.adoptOwnVault(VaultSnapshot(), vault) }
        stageAndRestore(vm)
        assertNull(vm.backup.value.problem)
        assertEquals("geheim1234", vault.restorePassword)
        assertFalse(File(checkNotNull(vault.restorePath)).exists())
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
    }

    @Test
    fun restoringNeedsAnOpenVaultAndSaysSo() = runBlocking {
        val vm = AppViewModel()
        stageAndRestore(vm)
        assertTrue(vm.backup.value.problem.orEmpty().contains("Kein Tresor geöffnet"))
    }

    /** #4049: own data is named first and stays until the user confirms exactly what was shown. */
    @Test
    fun aRestoreAsksBeforeItReplacesOwnData() = runBlocking {
        val vault = RecordingVault()
        vault.preview = RestorePreview(needsConfirmation = true, tags = 2, state = "a")
        val vm = AppViewModel()
        withContext(Dispatchers.Main) { vm.adoptOwnVault(VaultSnapshot(), vault) }
        stageAndRestore(vm, asks = true)
        assertEquals(RestoreQuestion(vault.preview), vm.backup.value.restoreQuestion)
        assertNull(vault.restorePath)
        assertTrue("asking must not lock", vm.state.value.vaultState != VaultState.Locked)

        // changed while the question was open: nothing is replaced, it asks again
        vault.preview = vault.preview.copy(tags = 3, state = "b")
        withContext(Dispatchers.Main) { checkNotNull(vm.confirmRestore()) }.join()
        assertEquals(RestoreQuestion(vault.preview, changed = true), vm.backup.value.restoreQuestion)
        assertNull(vault.restorePath)

        withContext(Dispatchers.Main) { checkNotNull(vm.confirmRestore()) }.join()
        assertNull(vm.backup.value.restoreQuestion)
        assertFalse(vm.backup.value.busy)
        assertEquals("geheim1234", vault.restorePassword)
        assertFalse(File(checkNotNull(vault.restorePath)).exists())
        assertEquals(VaultState.Locked, vm.state.value.vaultState)
    }

    /** Cancelling or locking drops the question; the vault keeps its data. */
    @Test
    fun cancellingOrLockingDropsTheRestoreQuestion() = runBlocking {
        for (answer in listOf<(AppViewModel) -> Unit>(
            { it.cancelBackupRestore() },
            { it.lock() },
            { it.lockForBackground() },
        )) {
            val vault = RecordingVault()
            vault.preview = RestorePreview(needsConfirmation = true, rules = 1, state = "a")
            val vm = AppViewModel()
            withContext(Dispatchers.Main) { vm.adoptOwnVault(VaultSnapshot(), vault) }
            stageAndRestore(vm, asks = true)
            withContext(Dispatchers.Main) {
                answer(vm)
                assertNull(vm.confirmRestore())
            }
            assertNull(vm.backup.value.restoreQuestion)
            assertFalse(vm.backup.value.busy)
            assertNull(vault.restorePath)
        }
    }

    /** The lock arrives while the core still looks: the question must not appear above it. */
    @Test
    fun aBackgroundLockDuringTheCheckKeepsTheQuestionAway() = runBlocking {
        val vault = RecordingVault()
        vault.preview = RestorePreview(needsConfirmation = true, rules = 1, state = "a")
        val vm = AppViewModel()
        withContext(Dispatchers.Main) { vm.adoptOwnVault(VaultSnapshot(), vault) }
        for (unlockedAgain in listOf(false, true)) {
            vault.onPreview = {
                InstrumentationRegistry.getInstrumentation().runOnMainSync {
                    vm.lockForBackground()
                    if (unlockedAgain) vm.clearBackgroundLock()
                }
            }
            stageAndRestore(vm)
            assertEquals(!unlockedAgain, vm.state.value.backgroundLocked)
            assertNull(vm.backup.value.restoreQuestion)
            assertFalse(vm.backup.value.busy)
            withContext(Dispatchers.Main) { assertNull(vm.confirmRestore()) }
            assertNull(vault.restorePath)
        }
    }

    private suspend fun stageAndRestore(vm: AppViewModel, asks: Boolean = false) {
        val app = InstrumentationRegistry.getInstrumentation().targetContext
        val source = File.createTempFile("test-restore-", ".girocrab-backup", app.cacheDir)
        try {
            source.writeText("Test-Sicherung")
            withContext(Dispatchers.Main) {
                assertTrue(vm.prepareBackupRestore())
                checkNotNull(vm.stageBackupRestore(Uri.fromFile(source), app))
            }.join()
            assertTrue(vm.backup.value.busy)
            assertEquals(source.name, vm.backup.value.restoreFileName)
            withContext(Dispatchers.Main) {
                checkNotNull(vm.restoreBackup("geheim1234"))
            }.join()
            // an open question keeps other backups from starting
            assertEquals(asks, vm.backup.value.busy)
        } finally {
            source.delete()
        }
    }

    /** 4.6: Tag-Pflege geht über den Kern und nimmt die abhängigen Buchungen/Regeln mit. */
    @Test
    fun aTagCanBeRenamedMergedAndRecolouredThroughTheCore() {
        val vm = AppViewModel()
        val source = Tag("5", "Alt")
        val target = Tag("9", "Ziel")
        var stored = VaultSnapshot(
            tags = listOf(source, target),
            bookings = listOf(booking().copy(tagIds = setOf("5"))),
            rules = listOf(
                Rule(
                    id = "3", name = "Regel", field = RuleField.Counterparty,
                    matchKind = MatchKind.Keyword, pattern = "Kiosk", categoryId = null,
                    tagIds = setOf("5"),
                ),
            ),
        )
        val vault = RecordingVault(answer = { call ->
            stored = when {
                call.startsWith("renameTag") -> stored.copy(
                    tags = stored.tags.map { if (it.id == "5") it.copy(name = "Neu") else it },
                )
                call.startsWith("mergeTagInto") -> stored.copy(
                    tags = stored.tags.filterNot { it.id == "5" },
                    bookings = stored.bookings.map { b ->
                        if ("5" in b.tagIds) b.copy(tagIds = (b.tagIds - "5" + "9").toSet()) else b
                    },
                    rules = stored.rules.map { r ->
                        if ("5" in r.tagIds) r.copy(tagIds = (r.tagIds - "5" + "9").toSet()) else r
                    },
                )
                call.startsWith("setTagColor") -> stored.copy(
                    tags = stored.tags.map { if (it.id == "9") it.copy(colorHex = 0xFFD32F2F) else it },
                )
                else -> stored
            }
            stored
        })
        vm.adoptOwnVault(stored, vault)

        vm.renameTag("5", " Neu ")
        await(vm)
        assertEquals("Neu", vm.state.value.data.tags.first { it.id == "5" }.name)

        vm.mergeTagInto("5", "9")
        await(vm)
        assertEquals(setOf("9"), vm.state.value.data.bookings.first().tagIds)
        assertEquals(setOf("9"), vm.state.value.data.rules.first().tagIds)
        assertFalse(vm.state.value.data.tags.any { it.id == "5" })

        vm.setTagColor("9", 0xFFD32F2F)
        await(vm)
        assertEquals(0xFFD32F2F, vm.state.value.data.tags.first { it.id == "9" }.colorHex)
        assertEquals(
            listOf("renameTag(5, Neu)", "mergeTagInto(5, 9)", "setTagColor(9, #D32F2F)"),
            vault.calls.filter {
                it.startsWith("renameTag") || it.startsWith("mergeTagInto") || it.startsWith("setTagColor")
            },
        )
    }

    /** 4.5: „Nicht wiederkehrend" und „Automatisch erkennen" erreichen den Kern. */
    @Test
    fun aRecurringSeriesCanBeIgnoredAndRestoredThroughTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.ignoreRecurring("serie-1")
        await(vm)
        vm.resetRecurring("serie-1")
        await(vm)

        assertEquals(
            listOf("ignoreRecurring(serie-1)", "resetRecurring(serie-1)"),
            vault.calls.filter { it.startsWith("ignoreRecurring") || it.startsWith("resetRecurring") },
        )
    }

    /** 4.5: markieren und Custom-Daten laufen über `mark_booking_recurring`, danach Snapshot-Reload. */
    @Test
    fun aBookingIsMarkedRecurringThroughTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.markBookingRecurring("42", RecurrenceInterval.Quarterly)
        await(vm)
        vm.markBookingRecurring("42", RecurrenceInterval.Custom, listOf("03-15", "08-15"))
        await(vm)

        assertEquals(
            listOf(
                "markBookingRecurring(42, QUARTERLY, )",
                "markBookingRecurring(42, CUSTOM, 03-15,08-15)",
            ),
            vault.calls.filter { it.startsWith("markBookingRecurring") },
        )
        assertEquals("the snapshot is re-read after every write", 2, vault.reloads)
        assertNull(vm.state.value.error)
    }

    /** Apple `setRecurringInterval`: die letzte Buchung der Serie trägt den neuen Turnus. */
    @Test
    fun changingASeriesIntervalUsesItsLatestBooking() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        val series = CoreRecurringSeries(
            seriesKey = "s1",
            name = "Miete",
            categoryName = "Wohnen",
            categorySymbol = "house",
            accountId = 7,
            interval = "MONTHLY",
            amountCents = -90_000,
            lastDate = "2026-12-01",
            nextDue = "2027-01-01",
            occurrences = 3,
            source = "MANUAL",
            baseKey = "k1",
            lastBookingId = 88,
        )

        vm.setRecurringInterval(series, RecurrenceInterval.Quarterly)
        await(vm)
        // Der gleiche Turnus ist ein No-Op (Apple guarded `s.interval != interval`).
        vm.setRecurringInterval(series, RecurrenceInterval.Monthly)
        await(vm)

        assertEquals(
            listOf("markBookingRecurring(88, QUARTERLY, )"),
            vault.calls.filter { it.startsWith("markBookingRecurring") },
        )
    }

    /** Ohne eigenen Tresor bleibt der Schreibwunsch nicht still: er erscheint als Fehler. */
    @Test
    fun markingRecurringWithoutAVaultReportsAVisibleError() {
        val vm = AppViewModel()

        vm.markBookingRecurring("42", RecurrenceInterval.Monthly)

        val error = vm.state.value.error
        assertNotNull("a missing vault must not fail silently", error)
        assertTrue("unexpected message: $error", error!!.contains("nicht geöffnet"))
    }

    /** Ein abgelehnter Kern-Schreibzugriff ist sichtbar; die Buchung gilt nicht als gespeichert. */
    @Test
    fun aRejectedRecurringMarkShowsTheCoresError() {
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "markBookingRecurring")
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.markBookingRecurring("42", RecurrenceInterval.Monthly)
        await(vm)

        val error = vm.state.value.error
        assertNotNull("the rejected write has to surface", error)
        assertTrue(
            "unexpected message: $error",
            error!!.startsWith("Als wiederkehrend markieren fehlgeschlagen"),
        )
        assertEquals(0, vault.reloads)
    }

    /** #3148: Einnahmen/Ausgaben einer Ansicht kommen vom Kern, nicht aus Vorzeichen der Liste. */
    @Test
    fun theBookingsViewShowsTheCoreClassificationForTheCurrentScope() {
        val vm = AppViewModel()
        val account = Account(
            id = "7", groupId = "g", bankName = "Bank", name = "Giro", iban = null,
            kind = AccountKind.Giro, balanceCents = 10_000,
        )
        val snapshot = VaultSnapshot(accounts = listOf(account), bookings = listOf(booking()))
        val vault = RecordingVault().apply { flowResult = FlowTotals(incomeCents = 250_00, expenseCents = 40_00) }
        vm.adoptOwnVault(snapshot, vault)

        vm.setFilter(BookingFilter(from = LocalDate.parse("2026-11-01")))

        val wanted = "selectionFlow([7], 2026-11-01, null)"
        val deadline = System.currentTimeMillis() + 5_000
        while (!vault.flowCalls.contains(wanted) && System.currentTimeMillis() < deadline) {
            Thread.sleep(10)
        }
        assertTrue("the core saw the scoped account and the filter's date", vault.flowCalls.contains(wanted))
        while (vm.state.value.flowTotals == null && System.currentTimeMillis() < deadline) {
            Thread.sleep(10)
        }
        assertEquals(FlowTotals(incomeCents = 250_00, expenseCents = 40_00), vm.state.value.flowTotals)
    }

    /** #3148: eine Kategorieabfrage an den Kern liefert den `shown_cents`-Betrag des Splitteils. */
    @Test
    fun aCategoryFilteredCoreQuerySuppliesTheShownCentsOfTheMatchingPart() {
        val vm = AppViewModel()
        val account = Account(
            id = "1", groupId = "g", bankName = "Bank", name = "Giro", iban = null,
            kind = AccountKind.Giro, balanceCents = 10_000,
        )
        val split = Booking(
            id = "7", accountId = "1", bookingDate = LocalDate.parse("2026-11-02"),
            amountCents = -15_000, counterparty = "Markt", purpose = "Einkauf",
            splits = listOf(
                SplitPart(categoryId = "5", amountCents = -5_000),
                SplitPart(categoryId = "6", amountCents = -10_000),
            ),
        )
        val snapshot = VaultSnapshot(accounts = listOf(account), bookings = listOf(split))
        val vault = RecordingVault().apply { shownResult = mapOf(7L to -5_000L) }
        vm.adoptOwnVault(snapshot, vault)

        vm.setFilter(BookingFilter(categoryId = "5"))
        runBlocking { vm.splitShownLoad?.join() }

        assertEquals(
            "the core saw the scoped account and the category",
            listOf("splitShownCents([1], 5, null)"),
            vault.shownQueries.toList(),
        )
        assertEquals(mapOf("7" to -5_000L), vm.state.value.splitShownCents)
        assertEquals(-5_000L, AppViewModel.filterBookings(vm.state.value).single().shownCents)
    }

    /** #3148: auch ein Tag-Filter grenzt die Teile im Kern ein und trägt dessen `shown_cents`. */
    @Test
    fun aTagFilteredCoreQuerySuppliesTheShownCentsOfTheMatchingPart() {
        val vm = AppViewModel()
        val account = Account(
            id = "1", groupId = "g", bankName = "Bank", name = "Giro", iban = null,
            kind = AccountKind.Giro, balanceCents = 10_000,
        )
        val split = Booking(
            id = "7", accountId = "1", bookingDate = LocalDate.parse("2026-11-02"),
            amountCents = -15_000, counterparty = "Markt", purpose = "Einkauf",
            tagIds = setOf("9"),
            splits = listOf(
                SplitPart(categoryId = "5", amountCents = -5_000),
                SplitPart(categoryId = "6", amountCents = -10_000),
            ),
        )
        val snapshot = VaultSnapshot(accounts = listOf(account), bookings = listOf(split))
        val vault = RecordingVault().apply { shownResult = mapOf(7L to -10_000L) }
        vm.adoptOwnVault(snapshot, vault)

        vm.setFilter(BookingFilter(tagId = "9"))
        runBlocking { vm.splitShownLoad?.join() }

        assertEquals(
            "the core saw the scoped account and the tag",
            listOf("splitShownCents([1], null, 9)"),
            vault.shownQueries.toList(),
        )
        assertEquals(-10_000L, AppViewModel.filterBookings(vm.state.value).single().shownCents)
    }

    /** #3148: ohne Kategorie/Tag fragt die App nicht, und ein Reset leert den Kernwert wieder. */
    @Test
    fun withoutCategoryOrTagFilterNoSplitBadgeQueryRuns() {
        val vm = AppViewModel()
        val account = Account(
            id = "1", groupId = "g", bankName = "Bank", name = "Giro", iban = null,
            kind = AccountKind.Giro, balanceCents = 10_000,
        )
        val split = Booking(
            id = "7", accountId = "1", bookingDate = LocalDate.parse("2026-11-02"),
            amountCents = -15_000, counterparty = "Markt", purpose = "Einkauf",
            splits = listOf(
                SplitPart(categoryId = "5", amountCents = -5_000),
                SplitPart(categoryId = "6", amountCents = -10_000),
            ),
        )
        val snapshot = VaultSnapshot(accounts = listOf(account), bookings = listOf(split))
        val vault = RecordingVault().apply { shownResult = mapOf(7L to -5_000L) }
        vm.adoptOwnVault(snapshot, vault)

        vm.setFilter(BookingFilter(from = LocalDate.parse("2026-11-01")))
        runBlocking { vm.splitShownLoad?.join() }
        assertTrue("a date filter alone leaves the split parts untouched", vault.shownQueries.isEmpty())
        assertNull(vm.state.value.splitShownCents)

        vm.setFilter(BookingFilter(categoryId = "5"))
        runBlocking { vm.splitShownLoad?.join() }
        assertEquals(mapOf("7" to -5_000L), vm.state.value.splitShownCents)

        vm.resetFilter()
        runBlocking { vm.splitShownLoad?.join() }
        assertEquals(1, vault.shownQueries.size)
        assertNull(vm.state.value.splitShownCents)
        assertNull(AppViewModel.filterBookings(vm.state.value).single().shownCents)
    }

    // ---- 4.5b: manuelle Buchungen auf Offline-Konten -------------------------------------------

    private fun offlineAccount(id: String = "7", name: String = "Kasse", archived: Boolean = false) =
        Account(
            id = id, groupId = "g", bankName = "", name = name, iban = null,
            kind = AccountKind.Cash, balanceCents = 10_000, archived = archived,
        )

    /** Eine neue Buchung geht mit `booking_id = None`, Datum und vorzeichenbehaftetem Cent-Betrag an den Kern. */
    @Test
    fun manualBookingIsCreatedThroughTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply { offlineIds = listOf(7) }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(offlineAccount())), vault)
        runBlocking { vm.offlineAccountsLoad?.join() }

        vm.saveManualBooking("7", null, "2026-12-01", -12_50, "Bäcker", "Brötchen", "5", "Notiz")
        await(vm)

        assertEquals(
            listOf("saveManualBooking(7, null, 2026-12-01, -1250, Bäcker, Brötchen, 5, Notiz)"),
            vault.calls,
        )
    }

    /** Bearbeiten schickt die Buchungs-Id als `Some(id)` und einen positiven Betrag unverändert durch. */
    @Test
    fun manualBookingEditSendsTheBookingId() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply { offlineIds = listOf(7) }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(offlineAccount())), vault)
        runBlocking { vm.offlineAccountsLoad?.join() }

        vm.saveManualBooking("7", "42", "2026-12-02", 50_00, "Arbeitgeber", "Lohn", null, "Danke")
        await(vm)

        assertEquals(
            listOf("saveManualBooking(7, 42, 2026-12-02, 5000, Arbeitgeber, Lohn, null, Danke)"),
            vault.calls,
        )
    }

    /** Löschen geht an `delete_manual_booking`; der Kern rechnet den Saldo danach selbst neu. */
    @Test
    fun manualBookingDeleteGoesThroughTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply { offlineIds = listOf(7) }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(offlineAccount())), vault)
        runBlocking { vm.offlineAccountsLoad?.join() }

        vm.deleteManualBooking("42")
        await(vm)

        assertEquals(listOf("deleteManualBooking(42)"), vault.calls)
    }

    /** Ohne optimistischen Wert: scheitert der Kern, bleibt die Buchungsliste leer und der Fehler steht da. */
    @Test
    fun aFailedManualBookingShowsNoOptimisticEntry() {
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "saveManualBooking").apply { offlineIds = listOf(7) }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(offlineAccount())), vault)
        runBlocking { vm.offlineAccountsLoad?.join() }

        vm.saveManualBooking("7", null, "2026-12-01", -12_50, "Bäcker", "Brötchen", null, "")
        await(vm)

        assertTrue("kein optimistischer Eintrag", vm.state.value.data.bookings.isEmpty())
        assertNotNull("der Fehler des Kerns ist sichtbar", vm.state.value.error)
    }

    /** 4.5b: Nur nicht archivierte Offline-Konten bieten den Editor; Bankkonten und Archiv nicht. */
    @Test
    fun manualBookingEditorIsOfferedOnlyForLiveOfflineAccounts() {
        val online = Account(
            id = "42", groupId = "g", bankName = "Bank", name = "Giro", iban = "DE00",
            kind = AccountKind.Giro, balanceCents = 0, connectionId = 5,
        )
        val archived = offlineAccount(id = "7", archived = true)
        val live = offlineAccount(id = "8", name = "Bargeld")
        val snapshot = VaultSnapshot(accounts = listOf(online, archived, live))
        val ids = setOf(7L, 8L)

        assertEquals(
            listOf("8"),
            manualBookingAccounts(snapshot, ids).map { it.id },
        )
        assertFalse(canEditManualBooking(booking(id = "1", accountId = "42"), snapshot, ids))
        assertFalse(canEditManualBooking(booking(id = "2", accountId = "7"), snapshot, ids))
        assertTrue(canEditManualBooking(booking(id = "3", accountId = "8"), snapshot, ids))

        // Auch das ViewModel blendet den Einstieg ohne Offline-Konten aus.
        val vm = AppViewModel()
        vm.adoptOwnVault(snapshot, RecordingVault())
        runBlocking { vm.offlineAccountsLoad?.join() }
        assertFalse("ohne gelesene Offline-Ids kein Einstieg", vm.canAddManualBooking())
        assertFalse(vm.isManuallyEditable(booking(id = "3", accountId = "8")))
    }

    private fun booking(
        id: String = "7",
        accountId: String = "1",
        categoryId: String? = null,
        checked: Boolean = true,
        splits: List<SplitPart> = emptyList(),
    ) = Booking(
        id = id,
        accountId = accountId,
        bookingDate = LocalDate.parse("2026-11-02"),
        amountCents = -12_34,
        counterparty = "Kiosk",
        purpose = "",
        categoryId = categoryId,
        checked = checked,
        splits = splits,
    )

    /**
     * Waits for the queued write instead of sleeping a fixed time. The ViewModel runs its writes on
     * `Dispatchers.Main`, so polling from the instrumentation thread keeps that looper free.
     */
    private fun await(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.lastWrite?.isCompleted != false) return
            Thread.sleep(10)
        }
        throw AssertionError("the write did not finish within $timeoutMs ms")
    }

    // ------------------------------------------------------------------------------------------
    // Stufe 3, Schritt 2: der Bankabruf. Der Kern führt die Zustandsmaschine (`begin_sync` →
    // `start` → `submit_code`/`poll`/`skip`); hier wird geprüft, dass die App sie fährt, auf den
    // Nutzer nur dort wartet, wo sie muss, und als Meldung die Zahlen des Kerns zeigt.
    // ------------------------------------------------------------------------------------------

    /** Ein Code der Bank wird abgefragt, weitergegeben und die Zahlen des Kerns sind die Meldung. */
    @Test
    fun aCodeChallengeIsAnsweredAndTheFetchedNumbersAreTheNotice() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(5, "demo", "Testbank"))
            syncSteps += SyncStep.NeedsChallenge(syncChallenge(ChallengeKind.CODE))
            syncSteps += SyncStep.Finished(SyncSummary(accountsUpdated = 2, transactionsImported = 12))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        val connection = vm.state.value.bankConnections.single()
        vm.requestSync(connection)
        assertEquals("die PIN-Abfrage gehört zum Zugang", connection.id, vm.state.value.syncPinFor?.id)

        vm.startSync(connection.id, "12345")
        runBlocking { vm.lastSync?.join() }

        assertEquals("die Bank fragt nach dem Code", ChallengeKind.CODE, vm.state.value.syncChallenge?.kind)
        assertFalse("auf den Nutzer wartet die App, sie arbeitet nicht", vm.state.value.syncBusy)
        assertNull("ohne Code noch keine Meldung", vm.state.value.syncNotice)

        vm.submitSyncCode("654321")
        runBlocking { vm.lastSync?.join() }

        assertEquals(listOf("654321"), vault.syncCodes)
        assertNull("die Frage ist beantwortet", vm.state.value.syncChallenge)
        assertEquals(
            "die Meldung sind die Zahlen des Kerns, keine eigene Zählung",
            "2 Konten aktualisiert, 12 neue Buchungen",
            vm.state.value.syncNotice,
        )
        assertTrue("der Lauf ist geschlossen", vault.syncClosed)
        assertTrue("Bankliste nach dem Abruf neu gelesen", vault.bankListCalls >= 2)
        assertNull(vm.state.value.error)
    }

    /** Eine Freigabe in der Bank-App fragt niemanden: die App fragt selbst weiter, bis der Kern fertig ist. */
    @Test
    fun aPushApprovalIsPolledWithoutAskingTheUser() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(6, "demo", "Testbank"))
            syncSteps += SyncStep.NeedsChallenge(syncChallenge(ChallengeKind.PUSH))
            syncSteps += SyncStep.StillWaiting(syncChallenge(ChallengeKind.PUSH))
            syncSteps += SyncStep.Finished(SyncSummary(transactionsImported = 3))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startSync(6, "")
        runBlocking { vm.lastSync?.join() }

        assertEquals("nur die Zahlen des Kerns", "3 neue Buchungen", vm.state.value.syncNotice)
        assertTrue("ohne Eingabe des Nutzers", vault.syncCodes.isEmpty())
        assertNull("keine offene Frage mehr", vm.state.value.syncChallenge)
        assertFalse(vm.state.value.syncBusy)
    }

    /** Der Brücken-Schritt läuft fern vom Main-Thread: der Verifier holt CRLs über HTTP (#3075). */
    @Test
    fun syncBridgeStepsRunOffTheMainThread() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(9, "demo", "Testbank"))
            syncSteps += SyncStep.Finished(SyncSummary())
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startSync(9, "")
        runBlocking { vm.lastSync?.join() }

        assertEquals("der Fake hat den Schritt gefahren", 1, vault.stepLoopers.size)
        assertTrue(
            "die Brücke lief auf dem Main-Thread: ${vault.stepLoopers.single()}",
            vault.stepLoopers.single() != Looper.getMainLooper(),
        )
        assertEquals("der Abruf endete sauber", null, vm.state.value.syncChallenge)
    }

    /** Ein blockierender Brücken-Schritt hält nur den IO-Thread: Zustand lebt weiter, Freigabe endet sauber. */
    @Test
    fun aGatedSyncStepBlocksTheRunNotTheApp() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(10, "demo", "Testbank"))
            syncSteps += SyncStep.Finished(SyncSummary(transactionsImported = 1))
            stepGate = CountDownLatch(1)
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startSync(10, "")
        val deadline = System.currentTimeMillis() + 5_000
        while (vault.stepLoopers.isEmpty() && System.currentTimeMillis() < deadline) Thread.sleep(10)
        assertEquals("der Schritt wurde erreicht, obwohl er blockiert", 1, vault.stepLoopers.size)
        assertTrue("der Lauf ist offen, solange die Brücke blockiert", vm.state.value.syncBusy)
        assertTrue(
            "die Brücke lief auf dem Main-Thread: ${vault.stepLoopers.single()}",
            vault.stepLoopers.single() != Looper.getMainLooper(),
        )

        vault.stepGate?.countDown()
        runBlocking { vm.lastSync?.join() }

        assertEquals("nach der Freigabe endet der Lauf sauber", "1 neue Buchung", vm.state.value.syncNotice)
        assertFalse(vm.state.value.syncBusy)
        assertTrue("der Handle ist zu", vault.syncClosed)
    }

    /** Abbruch sagt, was gespeichert ist, und schließt den Lauf — statt ihn stehen zu lassen. */
    @Test
    fun cancellingReportsWhatIsStoredAndClosesTheRun() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Testbank"))
            syncSteps += SyncStep.NeedsChallenge(syncChallenge(ChallengeKind.CODE))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startSync(7, "")
        runBlocking { vm.lastSync?.join() }
        assertNotNull("der Lauf wartet auf einen Code", vm.state.value.syncChallenge)

        vm.cancelSync()
        runBlocking { vm.lastSync?.join() }

        assertTrue("der Kern hat den Abbruch bekommen", vault.syncCancelled)
        assertTrue("der Handle ist zu", vault.syncClosed)
        val notice = vm.state.value.syncNotice.orEmpty()
        assertTrue("die Meldung sagt, was gespeichert ist: $notice", notice.contains("Abruf abgebrochen"))
        assertNull(vm.state.value.syncChallenge)
    }

    /**
     * Abbruch während der Warteschleife (Freigabe in der Bank-App): der Kern bekommt `cancel()`,
     * bevor die Sitzung geschlossen wird. Vorher schloss der beendete Treiber sie zuerst, und
     * `run.cancel()` lief in „SyncSession object has already been destroyed".
     */
    @Test
    fun cancellingWhileWaitingForTheBankCancelsTheRunBeforeItCloses() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(12, "demo", "Testbank"))
            syncSteps += SyncStep.NeedsChallenge(syncChallenge(ChallengeKind.PUSH))
            syncSteps += SyncStep.StillWaiting(syncChallenge(ChallengeKind.PUSH))
            throwAfterClose = true
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startSync(12, "")
        val deadline = System.currentTimeMillis() + 5_000
        while (vm.state.value.syncChallenge == null && System.currentTimeMillis() < deadline) Thread.sleep(10)
        assertNotNull("der Lauf wartet auf die Freigabe", vm.state.value.syncChallenge)

        vm.cancelSync()
        runBlocking { vm.lastSync?.join() }

        assertTrue("der Kern hat den Abbruch bekommen", vault.syncCancelled)
        assertTrue("der Handle ist zu", vault.syncClosed)
        assertEquals("erst cancel(), dann close()", listOf("cancel", "close"), vault.syncRunCalls)
        val notice = vm.state.value.syncNotice.orEmpty()
        assertTrue("die Meldung sagt, was gespeichert ist: $notice", notice.contains("Abruf abgebrochen"))
        assertNull("kein Fehler beim Abbruch: ${vm.state.value.error}", vm.state.value.error)
    }

    /** Solange ein Lauf offen ist, startet kein zweiter — sonst wäre der erste unerreichbar. */
    @Test
    fun aSecondFetchIsRefusedWhileOneIsOpen() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(8, "demo", "Testbank"))
            syncSteps += SyncStep.NeedsChallenge(syncChallenge(ChallengeKind.CODE))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startSync(8, "")
        runBlocking { vm.lastSync?.join() }
        vm.startSync(8, "")
        runBlocking { vm.lastSync?.join() }

        assertEquals(
            "nur der erste Aufruf ging an den Kern",
            1,
            vault.calls.count { it.startsWith("beginSync") },
        )
        val error = vm.state.value.error.orEmpty()
        assertTrue("die Meldung sagt, warum: $error", error.contains("bereits ein Abruf"))
    }

    // ------------------------------------------------------------------------------------------
    // Stufe 3, Rest: Stillabgleich (begin_quiet_sync) und „<Konto> abrufen" (begin_account_sync).
    // ------------------------------------------------------------------------------------------

    /** Ein Konto-Abruf geht mit leerer PIN (Tresor-PIN) an den Kern und lädt die Zahlen. */
    @Test
    fun anAccountFetchCallsTheCoreWithTheAccountAndReloads() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            accountSteps += SyncStep.Finished(SyncSummary(accountsUpdated = 1, transactionsImported = 4))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.startAccountSync("5")
        runBlocking { vm.lastSync?.join() }

        assertEquals(listOf("beginAccountSync(5, , false)"), vault.accountCalls)
        assertEquals(
            "die Meldung sind die Zahlen des Kerns",
            "1 Konto aktualisiert, 4 neue Buchungen",
            vm.state.value.syncNotice,
        )
        assertNull(vm.state.value.error)
        assertTrue("der Lauf ist geschlossen", vault.syncClosed)
    }

    /** Ein Konto ohne Kern-Id (Demo) erreicht den Kern nicht — es wird sichtbar abgelehnt. */
    @Test
    fun anAccountFetchWithADemoIdIsRefusedLoudly() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.startAccountSync("b_demo_1")
        runBlocking { vm.lastSync?.join() }

        assertEquals("nichts an den Kern", 0, vault.accountCalls.size)
        assertTrue(
            "die Meldung sagt, warum: " + vm.state.value.error.orEmpty(),
            vm.state.value.error.orEmpty().contains("keine Kern-Id"),
        )
    }

    /** Der Zeitplan startet nicht, solange die Oberfläche im Hintergrund gesperrt ist. */
    @Test
    fun autoSyncSkipsWhenBackgroundLocked() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Testbank"))
            pins[7] = "1234"
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }
        vm.setScheduleForTest(7, 6)
        vm.markBackgroundForTest()

        vm.autoSyncTick(nowUnix = 1_700_000_000L)
        runBlocking { vm.autoSyncTickJobForTest?.join() }

        assertTrue("kein stiller Abruf bei Hintergrundsperre", vault.quietSecrets.isEmpty())
    }

    /** Ein während des Lookups geöffneter Dialog verbraucht keinen Zeitplan-Timer (#3516-Review). */
    @Test
    fun autoSyncDoesNotConsumeAttemptWhenABlockerAppearsDuringLookup() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Testbank"))
            pins[7] = "1234"
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }
        vm.setScheduleForTest(7, 6)
        vault.onConnectionStatus = { vm.markBackgroundForTest() }

        vm.autoSyncTick(nowUnix = 1_700_000_000L)
        runBlocking { vm.autoSyncTickJobForTest?.join() }

        assertEquals(
            "verworfener Tick schreibt keinen attempt-Zeitstempel",
            null,
            vault.getSetting(AutoSync.attemptKey(7))?.toLongOrNull(),
        )
        assertTrue("kein stiller Abruf ohne Timer-Verbrauch", vault.quietSecrets.isEmpty())
    }

    /** Mehrere fällige Zugänge: pro Tick wird genau ein Zugang still abgerufen. */
    @Test
    fun autoSyncRunsExactlyOneDueConnectionPerTick() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "alpha", "Erste"))
            banks.add(coreBank(8, "beta", "Zweite"))
            pins[7] = "1234"
            pins[8] = "1234"
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }
        vm.setScheduleForTest(7, 6)
        vm.setScheduleForTest(8, 6)

        vm.autoSyncTick(nowUnix = 1_700_000_000L)
        runBlocking { vm.autoSyncTickJobForTest?.join() }

        assertEquals("ein Zugang pro Tick", 1, vault.quietSecrets.size)
    }

    /**
     * Verlangt die Bank beim stillen Abruf einen Code, stellt der Zeitplan den Zugang 24 h
     * zurück; danach genau ein neuer Versuch, und ein Erfolg löscht die Sperre.
     */
    @Test
    fun autoSyncBacksOff24HoursAfterScaChallengeAndRetriesAfterThat() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Fragende Bank"))
            pins[7] = "1234"
            quietSteps += SyncStep.NeedsChallenge(syncChallenge(ChallengeKind.CODE))
            quietSteps += SyncStep.Finished(SyncSummary(transactionsImported = 1))
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }
        vm.setScheduleForTest(7, 6)
        val now = 1_700_000_000L

        vm.autoSyncTick(nowUnix = now)
        runBlocking { vm.autoSyncTickJobForTest?.join() }
        assertEquals("erster Versuch", 1, vault.quietSecrets.size)
        assertEquals(
            "die SCA-Sperre trägt den Tick-Zeitpunkt",
            now.toString(),
            vault.getSetting(AutoSync.scaBlockKey(7)),
        )

        vm.autoSyncTick(nowUnix = now + 3600)
        runBlocking { vm.autoSyncTickJobForTest?.join() }
        assertEquals("innerhalb der 24-h-Sperre kein neuer Versuch", 1, vault.quietSecrets.size)

        vm.autoSyncTick(nowUnix = now + AutoSync.scaBackOffHours * 3600 + 1)
        runBlocking { vm.autoSyncTickJobForTest?.join() }
        assertEquals("nach Ablauf genau ein neuer Versuch", 2, vault.quietSecrets.size)
        assertEquals("Erfolg löscht die Sperre", "", vault.getSetting(AutoSync.scaBlockKey(7)))
    }

    /** Ein Finished-Lauf mit `approvalSkipped` setzt die 24-h-Sperre neu, statt sie zu löschen. */
    @Test
    fun autoSyncKeepsScaBlockWhenFinishedReportsApprovalSkipped() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Fragende Bank"))
            pins[7] = "1234"
            quietSteps += SyncStep.Finished(SyncSummary(approvalSkipped = true))
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }
        vm.setScheduleForTest(7, 6)
        val now = 1_700_000_000L

        vm.autoSyncTick(nowUnix = now)
        runBlocking { vm.autoSyncTickJobForTest?.join() }
        assertEquals(
            "approvalSkipped setzt die 24-h-Sperre neu",
            now.toString(),
            vault.getSetting(AutoSync.scaBlockKey(7)),
        )

        vm.autoSyncTick(nowUnix = now + 7 * 3600)
        runBlocking { vm.autoSyncTickJobForTest?.join() }
        assertEquals("innerhalb der Sperre kein neuer Versuch", 1, vault.quietSecrets.size)
    }

    /** Ein manueller Stillabgleich schreibt bei approvalSkipped keine 24-h-Sperre. */
    @Test
    fun manualQuietSyncApprovalSkippedDoesNotSetScaBlock() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Fragende Bank"))
            quietSteps += SyncStep.Finished(SyncSummary(approvalSkipped = true))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startQuietSyncAll()
        runBlocking { vm.lastSync?.join() }

        assertNull(
            "nur der geplante Pfad setzt die SCA-Sperre",
            vault.tanStored[AutoSync.scaBlockKey(7)],
        )
    }

    /** Ein erneutes Vorzeigen desselben Handles leert die gemerkten attempt-Fehler nicht. */
    @Test
    fun adoptOwnWithSameHandleKeepsAttemptedConnections() {
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "setSetting(autoSync.attempt").apply {
            banks.add(coreBank(7, "demo", "Testbank"))
            pins[7] = "1234"
        }
        val snapshot = VaultSnapshot(bookings = listOf(booking()))
        vm.adoptOwnVault(snapshot, vault)
        runBlocking { vm.banksLoad?.join() }
        vm.setScheduleForTest(7, 6)

        vm.autoSyncTick(nowUnix = 1_700_000_000L)
        runBlocking { vm.autoSyncTickJobForTest?.join() }
        vm.adoptOwnVault(snapshot, vault)
        vm.autoSyncTick(nowUnix = 1_700_000_000L + 7 * 3600)
        runBlocking { vm.autoSyncTickJobForTest?.join() }

        assertEquals(
            "derselbe Zugang wird in dieser Sitzung nicht erneut versucht",
            1,
            vault.calls.count { it.startsWith("setSetting(autoSync.attempt") },
        )
        assertTrue("kein stiller Abruf ohne attempt-Zeitstempel", vault.quietSecrets.isEmpty())
    }

    /** Eine SCA-Ablehnung des Kerns direkt aus dem Start (`CoreError::Bank`) sperrt im geplanten Pfad. */
    @Test
    fun autoSyncBacksOffWhenStartFailsWithScaBankError() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Fragende Bank"))
            pins[7] = "1234"
            quietStartError = uniffi.girocrab_core.CoreException.Bank(
                "SCA",
                "Automatischer Abruf ohne Freigabe",
            )
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }
        vm.setScheduleForTest(7, 6)
        val now = 1_700_000_000L

        vm.autoSyncTick(nowUnix = now)
        runBlocking { vm.autoSyncTickJobForTest?.join() }

        assertEquals(
            "CoreError::Bank SCA sperrt 24 h",
            now.toString(),
            vault.getSetting(AutoSync.scaBlockKey(7)),
        )
        assertTrue(
            "der Grund steht in den Warnungen: " + vm.state.value.syncWarnings,
            vm.state.value.syncWarnings.any { it.contains("Fragende Bank") },
        )
    }

    /** Ein manueller Erfolg hebt die SCA-Sperre des Zeitplans auf (iOS AppModel+Sync.swift). */
    @Test
    fun manualSyncSuccessClearsScaBlock() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(7, "demo", "Testbank"))
            tanStored[AutoSync.scaBlockKey(7)] = "1699999999"
            syncSteps += SyncStep.Finished(SyncSummary(transactionsImported = 1))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startSync(7, "")
        runBlocking { vm.lastSync?.join() }

        assertEquals(
            "manueller Erfolg hebt die Sperre auf",
            "",
            vault.getSetting(AutoSync.scaBlockKey(7)),
        )
    }

    /**
     * Der attempt-Zeitstempel ist Pflicht: lässt er sich nicht schreiben, startet kein stiller
     * Abruf (sonst loggt jeder Tick eine TAN-fordernde Bank erneut ein) und der Fehler steht im
     * Zustand. Ein zweiter Tick versucht denselben Zugang in dieser Tresor-Sitzung nicht wieder.
     */
    @Test
    fun autoSyncDoesNotStartWhenAttemptTimestampCannotBeWritten() {
        val vm = AppViewModel()
        val vault = RecordingVault(failOn = "setSetting(autoSync.attempt").apply {
            banks.add(coreBank(7, "demo", "Testbank"))
            pins[7] = "1234"
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking())), vault)
        runBlocking { vm.banksLoad?.join() }
        vm.setScheduleForTest(7, 6)

        vm.autoSyncTick(nowUnix = 1_700_000_000L)
        runBlocking { vm.autoSyncTickJobForTest?.join() }

        assertTrue("ohne attempt-Zeitstempel kein stiller Abruf", vault.quietSecrets.isEmpty())
        assertNotNull("der Schreibfehler ist sichtbar", vm.state.value.error)

        vm.autoSyncTick(nowUnix = 1_700_000_000L + 7 * 3600)
        runBlocking { vm.autoSyncTickJobForTest?.join() }
        assertTrue(
            "derselbe Zugang wird in dieser Sitzung nicht erneut versucht",
            vault.quietSecrets.isEmpty(),
        )
    }

    /** Der Stillabgleich fährt alle Zugänge nacheinander mit der gespeicherten PIN (leer). */
    @Test
    fun aQuietSyncRunsEveryConnectionWithTheStoredPin() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(5, "demo", "Erste Bank"))
            banks.add(coreBank(6, "demo", "Zweite Bank"))
            quietSteps += SyncStep.Finished(SyncSummary(transactionsImported = 3))
            quietSteps += SyncStep.Finished(SyncSummary(transactionsImported = 4))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startQuietSyncAll()
        runBlocking { vm.lastSync?.join() }

        assertEquals("mit leerer PIN: der Kern nimmt die gespeicherte", listOf("", ""), vault.quietSecrets)
        val notice = vm.state.value.syncNotice.orEmpty()
        assertTrue("die Meldung nennt beide Zugänge: $notice", notice.contains("Erste Bank"))
        assertTrue(notice.contains("Zweite Bank"))
        assertTrue(notice.contains("3 neue Buchungen"))
        assertTrue(notice.contains("4 neue Buchungen"))
        assertNull(vm.state.value.error)
        assertFalse(vm.state.value.syncBusy)
    }

    /**
     * Der Stillabgleich fragt niemanden: eine Bank, die trotzdem einen Code will, bricht ihren
     * Lauf sichtbar ab — als eigene Zeile mit Namen — und der Rest läuft weiter.
     */
    @Test
    fun aQuietSyncThatNeedsACodeIsReportedPerConnection() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(5, "demo", "Zickige Bank"))
            banks.add(coreBank(6, "demo", "Ruhige Bank"))
            quietSteps += SyncStep.NeedsChallenge(syncChallenge(ChallengeKind.CODE))
            quietSteps += SyncStep.Finished(SyncSummary(transactionsImported = 2))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startQuietSyncAll()
        runBlocking { vm.lastSync?.join() }

        val notice = vm.state.value.syncNotice.orEmpty()
        assertTrue("die ruhige Bank lief: $notice", notice.contains("Ruhige Bank"))
        assertFalse("die zickige Bank lief nicht", notice.contains("Zickige Bank: "))
        val problems = vm.state.value.syncWarnings
        assertTrue(
            "der Grund steht in einer eigenen Zeile: $problems",
            problems.any { it.contains("Zickige Bank") && it.contains("manuell abrufen") },
        )
        assertNull("keine offene Frage im Stillabgleich", vm.state.value.syncChallenge)
        assertFalse(vm.state.value.syncBusy)
        assertTrue("der Lauf der zickigen Bank ist geschlossen", vault.syncClosed)
    }

    /** Solange ein manueller Abruf offen ist, startet kein Stillabgleich — sonst wäre der erste unerreichbar. */
    @Test
    fun aQuietSyncIsRefusedWhileAManualFetchIsOpen() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(5, "demo", "Erste Bank"))
            banks.add(coreBank(6, "demo", "Zweite Bank"))
            syncSteps += SyncStep.NeedsChallenge(syncChallenge(ChallengeKind.CODE))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startSync(5, "")
        runBlocking { vm.lastSync?.join() }
        assertNotNull("der manuelle Lauf wartet auf einen Code", vm.state.value.syncChallenge)

        vm.startQuietSyncAll()
        runBlocking { vm.lastSync?.join() }

        assertTrue(
            "nichts gestartet, solange der andere offen ist",
            vault.quietSecrets.isEmpty(),
        )
        assertTrue(
            "die Meldung sagt, warum: " + vm.state.value.error.orEmpty(),
            vm.state.value.error.orEmpty().contains("bereits ein Abruf"),
        )
    }

    /**
     * Der Abbruch-Wettlauf (Review #2809): der Tresor geht verloren, während `beginQuietSync`
     * noch läuft — also zwischen Kernaufruf und Übergabe an den offenen Lauf. Egal, ob die
     * Coroutine dann über die Abbruch-Marke oder die Generitätsprüfung läuft: die Bank-Sitzung
     * muss geschlossen werden, nicht am Garbage Collector hängen.
     */
    @Test
    fun aVaultGoneWhileBeginQuietSyncRunsStillClosesTheSession() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            banks.add(coreBank(5, "demo", "Testbank"))
            beginQuietSyncGate = java.util.concurrent.CountDownLatch(1)
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        runBlocking { vm.banksLoad?.join() }

        vm.startQuietSyncAll()
        assertTrue(
            "der Kernaufruf ist angekommen (Latch, kein Überkreuz-Poll)",
            vault.quietSyncEntered.await(5, java.util.concurrent.TimeUnit.SECONDS),
        )

        try {
            // Der Tresor geht verloren (Sperre), während der Kernaufruf noch nicht zurück ist.
            // `lock()` ersetzt [lastSync] durch null (retireSync), also nicht darauf warten —
            // das Ende sieht man am Abschluss-Latch des Fakes.
            vm.lock()
            vault.beginQuietSyncGate!!.countDown()
            assertTrue(
                "die Bank-Sitzung ist geschlossen (Latch, kein Überkreuz-Poll)",
                vault.syncClosedSignal.await(5, java.util.concurrent.TimeUnit.SECONDS),
            )
        } finally {
            // Immer freigeben, auch wenn eine Assertion früher fiel: sonst läuft der gestoppte
            // Kernaufruf in den Waiter weiter und der Test hängt am Gate statt sauber zu enden.
            vault.beginQuietSyncGate?.countDown()
        }
        assertTrue(vault.syncClosed)
        assertFalse("kein Abruf hängt mehr", vm.state.value.syncBusy)
        assertNull("keine Frage des verlorenen Laufs", vm.state.value.syncChallenge)
    }

    /**
     * Der Konto-Abruf fährt dieselbe Code-Frage wie der Zugang-Abruf (Review #2809): die Bank
     * fragt, die Oberfläche wartet auf den Nutzer, der Code geht an denselben Lauf zurück und
     * die Zahlen des Kerns sind die Meldung.
     */
    @Test
    fun anAccountFetchAnswersItsCodeChallengeAndShowsTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            accountSteps += SyncStep.NeedsChallenge(syncChallenge(ChallengeKind.CODE))
            accountSteps += SyncStep.Finished(SyncSummary(accountsUpdated = 1, transactionsImported = 9))
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.startAccountSync("5")
        runBlocking { vm.lastSync?.join() }

        assertEquals("die Bank fragt nach dem Code", ChallengeKind.CODE, vm.state.value.syncChallenge?.kind)
        assertFalse("auf den Nutzer wartet die App, sie arbeitet nicht", vm.state.value.syncBusy)
        assertNull("ohne Code noch keine Meldung", vm.state.value.syncNotice)

        vm.submitSyncCode("112233")
        runBlocking { vm.lastSync?.join() }

        assertEquals(listOf("112233"), vault.syncCodes)
        assertNull("die Frage ist beantwortet", vm.state.value.syncChallenge)
        assertEquals(
            "die Meldung sind die Zahlen des Kerns",
            "1 Konto aktualisiert, 9 neue Buchungen",
            vm.state.value.syncNotice,
        )
        assertTrue("der Lauf ist geschlossen", vault.syncClosed)
        assertNull(vm.state.value.error)
    }

    /** 3.4 (#3148): die Auswertung liest Cashflow und Kategorie-Summen aus dem Kern, in Kern-Reihenfolge. */
    @Test
    fun theAnalyticsReadsItsSumsFromTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vault.analyticsCashflow = listOf(
            // Der Kern akkumuliert Ausgaben positiv (planning.rs, KpiSide::Expense → saturating_add).
            CorePeriodCashflow(key = "2026-11", incomeCents = 300L, expenseCents = 700L),
            CorePeriodCashflow(key = "2026-12", incomeCents = 500L, expenseCents = 900L),
        )
        vault.analyticsCategories = listOf(
            CoreCategory(
                id = 3L, parentId = null, name = "Wohnen", editName = "Wohnen", sfSymbol = "",
                colorHex = "#FF9500", sortOrder = 0, depth = 0u, path = "Wohnen",
                ownTotalCents = -12000L, totalCents = -12000L, transactionCount = 5u,
                budgetCents = 10000L, role = null,
                effectiveRole = uniffi.girocrab_core.CategoryRole.CONSUMPTION,
                inheritedRole = uniffi.girocrab_core.CategoryRole.CONSUMPTION,
            ),
        )
        vault.analyticsCategoriesMonth = listOf(
            CoreCategory(
                id = 3L, parentId = null, name = "Wohnen", editName = "Wohnen", sfSymbol = "",
                colorHex = "#FF9500", sortOrder = 0, depth = 0u, path = "Wohnen",
                ownTotalCents = -5000L, totalCents = -5000L, transactionCount = 2u,
                budgetCents = 10000L, role = null,
                effectiveRole = uniffi.girocrab_core.CategoryRole.CONSUMPTION,
                inheritedRole = uniffi.girocrab_core.CategoryRole.CONSUMPTION,
            ),
        )
        vault.budgetProgress = listOf(CoreCategoryBudgetProgress(3L, "Wohnen", 10_000L, 5_000L, 50.0))
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.reloadAnalytics(6)
        runBlocking { vm.analyticsLoad?.join() }

        assertEquals(2, vm.state.value.analyticsCashflow.size)
        assertEquals("2026-11", vm.state.value.analyticsCashflow.first().key)
        assertEquals(300L, vm.state.value.analyticsCashflow.first().incomeCents)
        // Die Testdaten ergeben kein „Ohne Kategorie": die Kategoriesumme ist größer als die Ausgaben.
        assertEquals(1, vm.state.value.analyticsCategoryAmounts.size)
        assertEquals("3", vm.state.value.analyticsCategoryAmounts.first().id)
        assertEquals(12000L, vm.state.value.analyticsCategoryAmounts.first().amountCents)
        assertEquals(10000L, vm.state.value.analyticsCategoryAmounts.first().monthlyBudgetCents)
        assertEquals(1, vm.state.value.analyticsBudgetProgress.size)
        assertEquals(5_000L, vm.state.value.analyticsBudgetProgress.single().spentCents)
        assertTrue("kein lokales Monatsaggregat im Own-Modus", vm.state.value.analyticsBudgetUsage.isEmpty())
        assertTrue(vault.coreReadCalls.any { it.startsWith("cashflowByPeriod(") })
        // „Ohne Kategorie“ kommt aus dem unterstützten Kern-Aggregat
        // uncategorized_filtered_amount (#4102 review), nicht als ID-0-Zeile und nicht als
        // Differenz zum Cashflow (# CodeRabbit #3189 review).
        assertEquals(1, vault.coreReadCalls.count { it.startsWith("listCategoriesFilteredAmount(") })
        assertEquals(1, vault.budgetProgressCalls.size)
        assertTrue(
            "Kein Tag-Filter (untaggedOnly=true) für fehlende Kategorien",
            vault.coreReadCalls.none { it.endsWith("untaggedOnly=true)") },
        )
        assertTrue(
            "Ohne-Kategorie-Aggregat aus dem Kern",
            vault.coreReadCalls.any {
                it.startsWith("uncategorizedFilteredAmount(") && it.endsWith("untaggedOnly=false)")
            },
        )
    }

    /** „Ohne Kategorie" folgt den Kernregeln: eine Erstattung im Cashflow verfälscht die Differenz. */
    @Test
    fun theUncategorizedSumUsesTheCoreNotTheCashflowDifference() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vault.analyticsCategories = listOf(
            CoreCategory(
                id = 3L, parentId = null, name = "Leben", editName = "Leben", sfSymbol = "",
                colorHex = "#FF9500", sortOrder = 0, depth = 0u, path = "Leben",
                ownTotalCents = -10_000L, totalCents = -10_000L, transactionCount = 5u,
                budgetCents = null, role = null,
                effectiveRole = uniffi.girocrab_core.CategoryRole.CONSUMPTION,
                inheritedRole = uniffi.girocrab_core.CategoryRole.CONSUMPTION,
            ),
        )
        // Kern-Antwort des NULL-Kategorie-Aggregats: 50 € unkategorisiert, obwohl
        // Cashflow(130) − Kategorien(100) = 30 ergeben würde (# CodeRabbit #3189 review,
        // #4102 review: kein erfundenes ID-0-Ergebnis einer Kategorieliste).
        vault.analyticsUncategorizedCents = -5_000L
        vm.reloadAnalytics(6)
        // Der Read-Path läuft asynchron (ioDispatcher) und setzt `analyticsLoading` erst in
        // der gestarteten Coroutine — auf das Ergebnis warten, nicht auf das Flag (#3189 CI).
        val deadline = System.currentTimeMillis() + 15_000
        while (vm.state.value.analyticsCategoryAmounts.none { it.id == "" } &&
            System.currentTimeMillis() < deadline
        ) {
            Thread.sleep(100)
        }
        val uncategorized = vm.state.value.analyticsCategoryAmounts.firstOrNull { it.id == "" }
        assertNotNull("die Kern-Antwort des NULL-Kategorie-Aggregats ergibt eine Ohne-Kategorie-Zeile", uncategorized)
        assertEquals(5000L, uncategorized!!.amountCents)
        assertTrue(
            "„Ohne Kategorie“ aus dem unterstützten Aggregat, nicht über einen Tag-Filter",
            vault.coreReadCalls.any {
                it.startsWith("uncategorizedFilteredAmount(") && it.endsWith("untaggedOnly=false)")
            },
        )
    }

    /** Die Tresorübernahme stößt den Screen-Effekt an, auch bei gleichem Modus/Scope (# CodeRabbit). */
    @Test
    fun theVaultAdoptionBumpsTheAnalyticsEpoch() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        val before = vm.state.value.analyticsEpoch
        vm.adoptOwnVault(VaultSnapshot(), vault)
        assertEquals(before + 1, vm.state.value.analyticsEpoch)
        assertTrue(vm.state.value.analyticsCashflow.isEmpty())
    }

    /** Nach einem Sync-Write lädt der Screen-Effekt die Auswertung neu (# CodeRabbit #3189 review). */
    @Test
    fun theSyncWriteBumpsTheAnalyticsEpoch() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        await(vm)
        val before = vm.state.value.analyticsEpoch
        vm.deleteBankConnection(7)
        await(vm)
        // Der Bankzugang-Löschzugriff läuft über `runBankWrite` und stößt die Auswertung an —
        // der Screen-Effekt lädt danach neu (# CodeRabbit #3189 review).
        assertEquals(before + 1, vm.state.value.analyticsEpoch)
    }

    /** 3.4 (#3148): das Budget-Speichern geht an den Kern, nicht in eine lokale Map. */
    @Test
    fun theBudgetSaveReachesTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.setCategoryBudget("7", 15000L)
        await(vm)

        // Der VM stößt danach selbst einen Read an (# CodeRabbit #3189 review).
        assertEquals(
            listOf("setCategoryBudget(7, 15000)"),
            vault.calls.filter { it.startsWith("setCategoryBudget") },
        )
    }
    /** 4.2: nur geänderte Kontostammdaten gehen zum Kern, getrimmt wie in iOS. */
    @Test
    fun accountDetailsWriteOnlyChangedFieldsToTheCore() {
        val account = Account(
            id = "42", groupId = "1", bankName = "Bank", name = "Giro",
            iban = "DE00", kind = AccountKind.Giro, balanceCents = 0,
            holder = "Hans", includeInTotal = true,
        )
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { VaultSnapshot(accounts = listOf(account)) })
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account)), vault)

        vm.saveAccountDetails(account, "  Giro neu  ", " Hans ", "DE00", false)
        await(vm)

        assertEquals(
            listOf("renameAccount(42, Giro neu)", "setAccountIncludeInTotal(42, false)"),
            vault.calls.filter {
                it.startsWith("renameAccount") || it.startsWith("setAccountOwner") ||
                    it.startsWith("setAccountIban") || it.startsWith("setAccountIncludeInTotal")
            },
        )
    }

    /** 4.2: die Demo schreibt nicht in den Kern, sondern ändert nur ihren Snapshot. */
    @Test
    fun accountDetailsInDemoStayLocal() {
        val vm = AppViewModel()
        // Der Konstruktor startet schon den Demo-Load; ein zweites showDemo() wuerde ihn ersetzen.
        runBlocking { vm.demoLoad?.join() }
        val account = vm.state.value.data.accounts.first()
        val id = account.id

        vm.saveAccountDetails(account, " neu ", account.holder, account.iban ?: "", !account.includeInTotal)

        assertEquals("neu", vm.state.value.data.accounts.first { it.id == id }.name)
    }

    /** 4.2 Rest: Notiz/Farbe/Art/Archiv gehen in einem Write, Archiv zuletzt. */
    @Test
    fun accountMoreDetailsWriteChangedFieldsInOneWrite() {
        val account = Account(
            id = "42", groupId = "1", bankName = "Bank", name = "Giro",
            iban = "DE00", kind = AccountKind.Giro, balanceCents = 0,
            holder = "Hans", includeInTotal = true, note = "alt",
        )
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { VaultSnapshot(accounts = listOf(account)) })
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account)), vault)

        vm.saveAccountAll(
            account,
            AccountEditDraft(
                name = "Giro", owner = "Hans", iban = "DE00", includeInTotal = true,
                note = "  Notiz  ", colorHex = 0xFF2563EB, archived = true,
                kind = AccountKind.Savings,
            ),
        )
        await(vm)

        assertEquals(
            listOf(
                "setAccountNote(42, Notiz)",
                "setAccountColor(42, #2563EB)",
                "setAccountKind(42, SAVINGS)",
                "setAccountArchived(42, true)",
            ),
            vault.calls.filter {
                it.startsWith("setAccountNote") || it.startsWith("setAccountColor") ||
                    it.startsWith("setAccountKind") || it.startsWith("setAccountArchived")
            },
        )
    }

    /** 4.2 Salden: das Startsaldo behält sein Datum und wird nur bei Änderung geschrieben. */
    @Test
    fun openingBalanceKeepsItsDateAndIsWrittenOnlyWhenChanged() {
        val account = Account(
            id = "42", groupId = "1", bankName = "Bank", name = "Giro",
            iban = "DE00", kind = AccountKind.Cash, balanceCents = 42_00,
            holder = "", includeInTotal = true, note = "",
            connectionId = null, balanceDerived = true,
            openingBalanceCents = 10_00, openingBalanceDate = "2026-01-01",
        )
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { VaultSnapshot(accounts = listOf(account)) })
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account)), vault)

        vm.saveAccountAll(
            account,
            AccountEditDraft(
                name = "Giro", owner = "", iban = "DE00", includeInTotal = true,
                note = "", colorHex = account.colorHex, archived = false,
                kind = AccountKind.Cash, openingCents = 25_00,
            ),
        )
        await(vm)

        assertEquals(
            listOf("setAccountOpeningBalance(42, 2500, 2026-01-01)"),
            vault.calls.filter { it.startsWith("setAccountOpeningBalance") },
        )
    }

    /** #3670 review: ein während des offenen Sheets nachgeladener Inhaber darf nicht gelöscht werden. */
    @Test
    fun saveAccountAllPreservesHolderLoadedWhileSheetWasOpen() {
        val sheetAccount = Account(
            id = "42", groupId = "1", bankName = "Bank", name = "Giro",
            iban = "DE00", kind = AccountKind.Giro, balanceCents = 0,
            holder = "", includeInTotal = true, note = "alt",
        )
        val syncedAccount = sheetAccount.copy(holder = "Bank AG")
        val vm = AppViewModel()
        val vault = RecordingVault(answer = {
            VaultSnapshot(accounts = listOf(syncedAccount.copy(note = "neu")))
        })
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(sheetAccount)), vault)
        // Bank-Sync aktualisiert den Kernstand, während der Entwurf noch den alten Inhaber hält.
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(syncedAccount)), vault)

        vm.saveAccountAll(
            sheetAccount,
            AccountEditDraft(
                name = "Giro", owner = "", iban = "DE00", includeInTotal = true,
                note = "neu", colorHex = sheetAccount.colorHex, archived = false,
                kind = AccountKind.Giro, editedFields = setOf(AccountEditField.Note),
            ),
        )
        await(vm)

        assertEquals(listOf("setAccountNote(42, neu)"), vault.calls)
        assertEquals("Bank AG", vm.state.value.data.accounts.first { it.id == "42" }.holder)
    }

    /** #3670 review: nach einem teilweise gelungenen Write bleibt die Bearbeitungsabsicht erhalten. */
    @Test
    fun saveAccountAllRetrySkipsAlreadyAppliedFieldAndRepeatsPendingOne() {
        val sheetAccount = Account(
            id = "42", groupId = "1", bankName = "Bank", name = "Giro",
            iban = "DE00", kind = AccountKind.Giro, balanceCents = 0,
            holder = "", includeInTotal = true, note = "alt",
        )
        val vm = AppViewModel()
        val vault = RecordingVault(
            answer = { call ->
                if (call == "setAccountOwner(42, Hans)") {
                    VaultSnapshot(accounts = listOf(sheetAccount.copy(holder = "Hans")))
                } else VaultSnapshot(accounts = listOf(sheetAccount.copy(holder = "Hans", note = "neu")))
            },
            failOn = "setAccountNote",
        )
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(sheetAccount)), vault)
        val draft = AccountEditDraft(
            name = "Giro", owner = "Hans", iban = "DE00", includeInTotal = true,
            note = "neu", colorHex = sheetAccount.colorHex, archived = false,
            kind = AccountKind.Giro,
            editedFields = setOf(AccountEditField.Owner, AccountEditField.Note),
        )

        vm.saveAccountAll(sheetAccount, draft)
        await(vm)
        assertTrue("Fehler blieb sichtbar", vm.state.value.error != null)
        assertEquals("Hans", vm.state.value.data.accounts.first { it.id == "42" }.holder)

        vm.clearError()
        vm.saveAccountAll(sheetAccount, draft)
        await(vm)

        assertEquals(
            listOf("setAccountOwner(42, Hans)", "setAccountNote(42, neu)", "setAccountNote(42, neu)"),
            vault.calls,
        )
    }

    /** 4.2 Salden: die Korrektur erzeugt eine Buchung und meldet das sichtbar. */
    @Test
    fun offlineCorrectionReportsTheCoreResult() {
        val account = Account(
            id = "42", groupId = "1", bankName = "Bank", name = "Bargeld",
            kind = AccountKind.Cash, balanceCents = 42_00, connectionId = null, iban = null,
        )
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { VaultSnapshot(accounts = listOf(account)) })
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account)), vault)

        vm.correctOfflineBalance(account, 50_00)
        await(vm)

        assertTrue("Korrektur ging zum Kern", "correctOfflineBalance(42, 5000)" in vault.calls)
        assertEquals("Korrekturbuchung angelegt.", vm.state.value.notice)
    }

    /** #3148: eine Kategorie auf einer Splitbuchung geht über den Kern-Stummel, nicht über den einfachen Pfad. */
    @Test
    fun theCategoryOnASplitBookingReplacesTheSplitInTheCore() {
        val vm = AppViewModel()
        val splitBooking = booking(id = "7", categoryId = null).copy(
            splits = listOf(SplitPart(categoryId = "5", amountCents = -4_00, note = "A")),
        )
        // Der Fake spiegelt den Kern: die Teile liegen noch vor, bis der Stummel sie entfernt.
        val vault = RecordingVault(answer = {
            VaultSnapshot(bookings = listOf(splitBooking.copy(categoryId = "9", splits = emptyList())))
        }).apply {
            splitRows = listOf(
                CoreSplit(1L, "teil-a", 7L, 5L, -400L, "A"),
            )
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(splitBooking)), vault)
        await(vm)

        vm.setCategory("7", "9")
        await(vm)

        assertEquals(
            listOf("replaceSplitWithCategory(7, 9)"),
            vault.calls.filter { it.startsWith("replaceSplitWithCategory") || it.startsWith("setTransactionCategory") },
        )
        assertTrue("the local projection drops the removed splits", vm.state.value.data.bookings.first().splits.isEmpty())
        assertEquals("9", vm.state.value.data.bookings.first().categoryId)
    }

    /** 3.4 (#3148): Budgetfortschritt kommt tresorweit aus dem Kern, nicht aus einer lokalen Karte. */
    @Test
    fun theBudgetProgressComesFromTheCore() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            budgetProgress = listOf(
                CoreCategoryBudgetProgress(3L, "Wohnen", 100_000L, 40_000L, 40.0),
                CoreCategoryBudgetProgress(5L, "Essen", 30_000L, 32_500L, 108.333),
            )
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.reloadAnalytics(6)
        runBlocking { vm.analyticsLoad?.join() }

        val rows = vm.state.value.analyticsBudgetProgress
        assertEquals(2, rows.size)
        assertEquals("Wohnen", rows[0].name)
        assertEquals(40_000L, rows[0].spentCents)
        assertEquals(100_000L, rows[0].budgetCents)
        assertEquals(108.333, rows[1].percent, 0.0001)
        val today = LocalDate.now()
        assertEquals(
            listOf("listCategoryBudgetProgress(${today.year}, ${today.monthValue})"),
            vault.budgetProgressCalls,
        )
        assertTrue("im Own-Modus keine lokale Budget-Map", vm.state.value.analyticsBudgetUsage.isEmpty())
    }

    /** 3.4 (#3148): die Budgets bleiben wie in iOS tresorweit, auch bei gewähltem Konto. */
    @Test
    fun theBudgetIgnoresTheAccountSelection() {
        val vm = AppViewModel()
        val progress = listOf(CoreCategoryBudgetProgress(3L, "Wohnen", 100_000L, 40_000L, 40.0))
        val vault = RecordingVault().apply { budgetProgress = progress }
        val account = Account(
            id = "1", groupId = "g", bankName = "Demo Bank", name = "Giro",
            iban = null, kind = AccountKind.Giro, balanceCents = 0,
        )
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account)), vault)
        vm.selectAccount("1")

        vm.reloadAnalytics(6)
        runBlocking { vm.analyticsLoad?.join() }

        val today = LocalDate.now()
        assertEquals(
            "die Budgetabfrage hat keine Kontoargumente, nur Jahr und Monat",
            listOf("listCategoryBudgetProgress(${today.year}, ${today.monthValue})"),
            vault.budgetProgressCalls,
        )
        assertEquals(progress, vm.state.value.analyticsBudgetProgress)
        // Die Kategoriesummen nutzen die Kontoauswahl weiterhin.
        assertTrue(vault.coreReadCalls.any { it.startsWith("listCategoriesFilteredAmount(") && it.contains("[1]") })
    }

    /** 3.4 (#3148): der KPI-Loader fragt exakt die genannten Ids und meldet unvollständige Antworten. */
    @Test
    fun theKpiLoaderUsesExactIds() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            kpiShares = listOf(
                CoreKpiShare(7L, "EUR", incomeCents = 1_000L, expenseCents = 0L),
                CoreKpiShare(9L, "USD", incomeCents = 0L, expenseCents = 4_00L),
            )
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.loadSelectionKpi(listOf(7L, 9L))
        runBlocking { vm.selectionKpiLoad?.join() }

        assertEquals(listOf("bookingKpiShares(7,9)"), vault.kpiCalls)
        val kpi = vm.state.value.selectionKpi!!
        assertTrue(kpi.complete)
        assertEquals(setOf(7L, 9L), kpi.shares.keys)
        assertEquals("EUR", kpi.shares.getValue(7L).currency)
        assertEquals(1_000L, kpi.shares.getValue(7L).incomeCents)
        assertEquals("USD", kpi.shares.getValue(9L).currency)
        assertEquals(4_00L, kpi.shares.getValue(9L).expenseCents)

        // Leere Auswahl: Zustand leeren, kein Kernaufruf.
        vm.loadSelectionKpi(emptyList())
        assertNull(vm.state.value.selectionKpi)
        assertEquals(1, vault.kpiCalls.size)

        // Fehlt eine angefragte Id in der Antwort, ist die Auswertung nicht vollständig.
        vault.kpiShares = vault.kpiShares.take(1)
        vm.loadSelectionKpi(listOf(7L, 9L))
        runBlocking { vm.selectionKpiLoad?.join() }
        assertFalse(vm.state.value.selectionKpi!!.complete)
        assertEquals(setOf(7L), vm.state.value.selectionKpi!!.shares.keys)
    }

    /** 3.4 (#3148): eine späte Budgetantwort nach dem Sperren wird nicht mehr veröffentlicht. */
    @Test
    fun theLateBudgetResultIsDiscarded() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            budgetProgress = listOf(CoreCategoryBudgetProgress(3L, "Wohnen", 100_000L, 40_000L, 40.0))
            budgetProgressGate = CountDownLatch(1)
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.reloadAnalytics(6)
        assertTrue("die Budgetabfrage läuft", vault.budgetProgressEntered.await(5, TimeUnit.SECONDS))
        vm.lock()
        vault.budgetProgressGate!!.countDown()
        runBlocking { vm.analyticsLoad?.join() }

        assertTrue(
            "das alte Ergebnis darf nach dem Sperren nicht ankommen",
            vm.state.value.analyticsBudgetProgress.isEmpty(),
        )
    }

    /**
     * Zwei schnelle Analytics-Aufrufe beanspruchen Generation, Scope und Konto-Ids in
     * Aufrufreihenfolge — auch wenn die IO-Arbeit des zweiten vor der des ersten läuft. Sonst
     * könnte der ältere Aufruf zuletzt gewinnen und dazu noch mit dem neuen Konto-Scope schreiben.
     */
    @Test
    fun theNewerAnalyticsRequestWinsEvenWhenItsIoRunsLast() {
        val dispatcher = ManualDispatcher()
        val vm = AppViewModel(ioDispatcher = dispatcher)
        val vault = RecordingVault()
        val accounts = listOf(
            Account(id = "1", groupId = "g", bankName = "Bank", name = "Giro", iban = null, kind = AccountKind.Giro, balanceCents = 0),
            Account(id = "2", groupId = "g", bankName = "Bank", name = "Spar", iban = null, kind = AccountKind.Giro, balanceCents = 0),
        )
        vm.adoptOwnVault(VaultSnapshot(accounts = accounts), vault)
        // Der Einstellungs-Ladevorgang hält den Schreib-Halter und wartet auf den manuellen
        // Dispatcher; erst dieser Auftrag gibt den Halter für die Bankabfrage frei. Die Banklesung
        // kann danach noch einen manuellen Auftrag einstellen — deshalb bis zum Abschluss leeren.
        awaitBanksLoad(vm, dispatcher)

        vm.selectAccount("1")
        dispatcher.runUntilIdle()

        vm.reloadAnalytics(6)
        vm.selectAccount("2")
        vm.reloadAnalytics(3)
        val pending = dispatcher.takeAll()
        // Zwei Auswertungen, plus Kontoauswahl: Monatskopf/Top-Kategorien und Panel-Summen
        // laufen als eigene IO-Aufträge mit je eigener Generation.
        assertEquals(
            "Analytics(6), Stream-Auswahl(2), Flow-Auswahl(2), Analytics(3)",
            4,
            pending.size,
        )
        pending.asReversed().forEach { it.run() }

        assertEquals(
            "der zuletzt gestartete Aufruf bestimmt Monate und Zustand",
            3,
            vm.state.value.analyticsMonths,
        )
        assertTrue(
            "die alte Abfrage behält die Konto-Ids ihres Aufrufs",
            vault.coreReadCalls.any { it == "cashflowByPeriod(MONTH, 6, [1], false)" },
        )
        assertTrue(
            "die neue Abfrage nutzt den neuen Konto-Scope",
            vault.coreReadCalls.any { it == "cashflowByPeriod(MONTH, 3, [2], false)" },
        )
        assertTrue(
            "auch der Monatskopf fragt den neuen Konto-Scope",
            vault.coreReadCalls.any { it == "cashflowByPeriod(MONTH, 1, [2], false)" },
        )
        assertFalse(vm.state.value.streamCoreTotalsLoading)
    }

    /**
     * Ein später KPI-Ruf aus dem alten Own-Zustand darf nach Demo → eigener Tresor nicht wieder
     * auftauchen, auch wenn derselbe Handle erneut adoptiert wird.
     */
    @Test
    fun theLateKpiResultDoesNotReappearAfterDemoAndOwn() {
        val vm = AppViewModel(core = DemoCore(VaultSnapshot()))
        val vault = RecordingVault().apply {
            kpiShares = listOf(CoreKpiShare(7L, "EUR", incomeCents = 1_000L, expenseCents = 0L))
            kpiGate = CountDownLatch(1)
        }
        vm.adoptOwnVault(VaultSnapshot(), vault)
        vm.loadSelectionKpi(listOf(7L))
        assertTrue("die KPI-Abfrage läuft", vault.kpiEntered.await(5, TimeUnit.SECONDS))

        vm.showDemo()
        runBlocking { vm.demoLoad?.join() }
        assertEquals(VaultState.Demo, vm.state.value.vaultState)
        vm.showOwnVault()
        assertEquals(VaultState.Own, vm.state.value.vaultState)
        assertNull("der Moduswechsel leert die Auswahl", vm.state.value.selectionKpi)

        vault.kpiGate!!.countDown()
        runBlocking { vm.selectionKpiLoad?.join() }
        assertNull("die späte Antwort darf nicht wieder auftauchen", vm.state.value.selectionKpi)
    }

    /** 4.6a: die Tag-Reihenfolge geht vollständig in einem Kernaufruf; unverändert schreibt nichts. */
    @Test
    fun tagOrderIsWrittenAsOneCompleteList() {
        val tags = listOf(Tag("1", "A"), Tag("2", "B"), Tag("3", "C"))
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { VaultSnapshot(tags = tags) })
        vm.adoptOwnVault(VaultSnapshot(tags = tags), vault)

        vm.reorderTags(listOf("1", "3", "2"))
        await(vm)
        assertEquals(listOf("reorderTags(1, 3, 2)"), vault.calls)

        // Die unveränderte Reihenfolge schreibt nichts (iOS: ids != tags.map(\.id)).
        vm.reorderTags(listOf("1", "2", "3"))
        await(vm)
        assertEquals(listOf("reorderTags(1, 3, 2)"), vault.calls)
    }

    /** 4.6a: Geschwister tauschen in einem Kernaufruf; der Parent wird mitgeschickt, nie geändert. */
    @Test
    fun categoryOrderSwapsSiblingsAndKeepsTheirParent() {
        val categories = listOf(
            Category(id = "1", name = "Essen", parentId = null),
            Category(id = "10", name = "Mittag", parentId = "1"),
            Category(id = "11", name = "Abend", parentId = "1"),
            Category(id = "2", name = "Reisen", parentId = null),
        )
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { VaultSnapshot(categories = categories) })
        vm.adoptOwnVault(VaultSnapshot(categories = categories), vault)

        vm.reorderCategories("1", listOf("11", "10"))
        await(vm)
        assertEquals(listOf("reorderCategories(1, 11, 10)"), vault.calls)

        vm.reorderCategories(null, listOf("2", "1"))
        await(vm)
        assertEquals(
            listOf("reorderCategories(1, 11, 10)", "reorderCategories(null, 2, 1)"),
            vault.calls,
        )
    }

    /** 4.6a: eine Liste mit fremden Geschwistern oder unveränderter Reihenfolge geht nicht zum Kern. */
    @Test
    fun categoryOrderRejectsForeignSiblingsAndUnchangedOrder() {
        val categories = listOf(
            Category(id = "1", name = "Essen", parentId = null),
            Category(id = "10", name = "Mittag", parentId = "1"),
            Category(id = "11", name = "Abend", parentId = "1"),
            Category(id = "2", name = "Reisen", parentId = null),
        )
        val vm = AppViewModel()
        val vault = RecordingVault(answer = { VaultSnapshot(categories = categories) })
        vm.adoptOwnVault(VaultSnapshot(categories = categories), vault)

        // Kategorie 2 ist keine Schwester von 1: würde sie der Kern aufnehmen, wechselte ihr Parent.
        vm.reorderCategories("1", listOf("10", "2"))
        await(vm)
        // Auch unter der obersten Ebene sind 1/2 die Geschwister, 10 gehört nicht dazu.
        vm.reorderCategories(null, listOf("1", "10"))
        await(vm)
        // Unverändert schreibt nichts.
        vm.reorderCategories("1", listOf("10", "11"))
        await(vm)
        assertTrue("kein Kernaufruf: ${vault.calls}", vault.calls.isEmpty())
    }

    /** Auswahl per Long-Press/Toggle: hinzufügen und entfernen fragen den Kern neu. */
    @Test
    fun selectionToggleAddsAndRemoves() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            kpiShares = listOf(CoreKpiShare(7L, "EUR", incomeCents = 0L, expenseCents = 1_00L))
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking("7"), booking("9"))), vault)

        vm.toggleBookingSelection("7")
        runBlocking { vm.selectionKpiLoad?.join() }
        assertEquals(setOf("7"), vm.state.value.selectedBookingIds)
        assertTrue(vm.state.value.selectionActive)
        assertFalse("einzelne Auswahl ist noch keine Mehrfachauswahl", vm.state.value.isMultiSelection)

        vm.toggleBookingSelection("9")
        runBlocking { vm.selectionKpiLoad?.join() }
        assertEquals(setOf("7", "9"), vm.state.value.selectedBookingIds)
        assertTrue(vm.state.value.isMultiSelection)
        assertEquals(listOf("bookingKpiShares(7)", "bookingKpiShares(7,9)"), vault.kpiCalls)

        vm.toggleBookingSelection("7")
        runBlocking { vm.selectionKpiLoad?.join() }
        assertEquals(setOf("9"), vm.state.value.selectedBookingIds)
        assertEquals("bookingKpiShares(9)", vault.kpiCalls.last())
    }

    /** `selectBooking` ersetzt die Auswahl; `clearSelection` leert sie ohne Kernaufruf. */
    @Test
    fun selectBookingReplacesTheSelectionAndClearEmptiesIt() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            kpiShares = listOf(
                CoreKpiShare(7L, "EUR", incomeCents = 0L, expenseCents = 1_00L),
                CoreKpiShare(9L, "EUR", incomeCents = 2_00L, expenseCents = 0L),
            )
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking("7"), booking("9"))), vault)

        vm.selectBooking("7")
        runBlocking { vm.selectionKpiLoad?.join() }
        vm.selectBooking("9")
        runBlocking { vm.selectionKpiLoad?.join() }
        assertEquals(setOf("9"), vm.state.value.selectedBookingIds)
        assertEquals(listOf("bookingKpiShares(7)", "bookingKpiShares(9)"), vault.kpiCalls)

        vm.clearSelection()
        assertTrue(vm.state.value.selectedBookingIds.isEmpty())
        assertNull(vm.state.value.selectionKpi)
        assertEquals("Leeren fragt den Kern nicht", 2, vault.kpiCalls.size)
    }

    /** Numerische Ids werden sortiert an den Kern gegeben; Demo-Ids nie. */
    @Test
    fun selectionKpiUsesSortedNumericIdsAndIgnoresDemoIds() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            kpiShares = listOf(
                CoreKpiShare(2L, "EUR", incomeCents = 0L, expenseCents = 1_00L),
                CoreKpiShare(9L, "EUR", incomeCents = 7_00L, expenseCents = 0L),
            )
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking("2"), booking("9"))), vault)

        vm.toggleBookingSelection("9")
        runBlocking { vm.selectionKpiLoad?.join() }
        vm.toggleBookingSelection("2")
        runBlocking { vm.selectionKpiLoad?.join() }
        assertEquals(listOf("bookingKpiShares(9)", "bookingKpiShares(2,9)"), vault.kpiCalls)

        val demoVault = RecordingVault()
        val demoVm = AppViewModel()
        demoVm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking("b_tr_1"))), demoVault)
        demoVm.selectBooking("b_tr_1")
        assertEquals(setOf("b_tr_1"), demoVm.state.value.selectedBookingIds)
        assertTrue("Demo-Id crasht nicht und fragt den Kern nicht", demoVault.kpiCalls.isEmpty())
        assertNull(demoVm.state.value.selectionKpi)

        demoVm.toggleBookingSelection("2")
        assertTrue("gemischte Auswahl mit Nicht-Kern-Id fragt den Kern nicht", demoVault.kpiCalls.isEmpty())
    }

    /** Filter-, Such-, Scope- und Moduswechsel leeren Auswahl und KPI. */
    @Test
    fun selectionClearsOnFilterSearchScopeLockAndDemo() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            kpiShares = listOf(CoreKpiShare(7L, "EUR", incomeCents = 0L, expenseCents = 1_00L))
        }
        val account = Account(
            id = "1", groupId = "g", bankName = "Bank", name = "Giro",
            iban = null, kind = AccountKind.Giro, balanceCents = 0,
        )
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account), bookings = listOf(booking("7"))), vault)

        fun reselect() {
            vm.toggleBookingSelection("7")
            runBlocking { vm.selectionKpiLoad?.join() }
            assertEquals(setOf("7"), vm.state.value.selectedBookingIds)
        }
        fun assertCleared() {
            assertTrue(vm.state.value.selectedBookingIds.isEmpty())
            assertNull(vm.state.value.selectionKpi)
            assertFalse(vm.state.value.selectionActive)
        }

        reselect()
        vm.setSearch("kiosk")
        assertCleared()

        reselect()
        vm.setFilter(BookingFilter(from = LocalDate.parse("2026-01-01")))
        assertCleared()

        reselect()
        vm.resetFilter()
        assertCleared()

        reselect()
        vm.selectAccount("1")
        assertCleared()

        reselect()
        vm.selectGroup("g")
        assertCleared()

        reselect()
        vm.selectAll()
        assertCleared()

        reselect()
        vm.lock()
        assertCleared()

        val demoVm = AppViewModel(core = DemoCore(VaultSnapshot(bookings = listOf(booking("7")))))
        val demoVault = RecordingVault()
        demoVm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking("7"))), demoVault)
        demoVm.toggleBookingSelection("7")
        runBlocking { demoVm.selectionKpiLoad?.join() }
        demoVm.showDemo()
        runBlocking { demoVm.demoLoad?.join() }
        assertEquals(VaultState.Demo, demoVm.state.value.vaultState)
        assertTrue(demoVm.state.value.selectedBookingIds.isEmpty())
        assertNull(demoVm.state.value.selectionKpi)
    }

    /** Eine späte KPI-Antwort nach dem Sperren darf den leeren Zustand nicht wieder füllen. */
    @Test
    fun theLateSelectionKpiResultIsDiscardedAfterLock() {
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            kpiShares = listOf(CoreKpiShare(7L, "EUR", incomeCents = 0L, expenseCents = 1_00L))
            kpiGate = CountDownLatch(1)
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking("7"))), vault)

        vm.toggleBookingSelection("7")
        assertTrue("die KPI-Abfrage läuft", vault.kpiEntered.await(5, TimeUnit.SECONDS))
        vm.lock()
        vault.kpiGate!!.countDown()
        runBlocking { vm.selectionKpiLoad?.join() }

        assertTrue(vm.state.value.selectedBookingIds.isEmpty())
        assertNull(vm.state.value.selectionKpi)
    }

    /** Nach einem Reload/Edit fallen verschwundene Ids aus Auswahl und Shares. */
    @Test
    fun reloadPrunesVanishedSelectionIdsAndShares() {
        val vm = AppViewModel()
        val vault = RecordingVault(answer = {
            VaultSnapshot(bookings = listOf(booking("9")))
        }).apply {
            kpiShares = listOf(
                CoreKpiShare(7L, "EUR", incomeCents = 0L, expenseCents = 1_00L),
                CoreKpiShare(9L, "EUR", incomeCents = 2_00L, expenseCents = 0L),
            )
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(booking("7"), booking("9"))), vault)
        vm.toggleBookingSelection("7")
        runBlocking { vm.selectionKpiLoad?.join() }
        vm.toggleBookingSelection("9")
        runBlocking { vm.selectionKpiLoad?.join() }
        assertEquals(setOf("7", "9"), vm.state.value.selectedBookingIds)

        vm.toggleBookingChecked("7")
        await(vm)
        runBlocking { vm.selectionKpiLoad?.join() }

        assertEquals(setOf("9"), vm.state.value.selectedBookingIds)
        assertEquals("bookingKpiShares(9)", vault.kpiCalls.last())
        assertEquals(setOf(9L), vm.state.value.selectionKpi!!.shares.keys)
    }

    /** Eine Splitbuchung wird mit genau einer Id angefragt; der Kern liefert alle Teile im Share. */
    @Test
    fun splitBookingIsRequestedWithOneId() {
        val vm = AppViewModel()
        val splitBooking = booking(
            id = "7",
            splits = listOf(
                SplitPart(categoryId = "5", amountCents = -4_00, note = "A"),
                SplitPart(categoryId = "6", amountCents = -8_34, note = "B"),
            ),
        )
        val vault = RecordingVault().apply {
            kpiShares = listOf(CoreKpiShare(7L, "EUR", incomeCents = 0L, expenseCents = 12_34L))
        }
        vm.adoptOwnVault(VaultSnapshot(bookings = listOf(splitBooking)), vault)

        vm.toggleBookingSelection("7")
        runBlocking { vm.selectionKpiLoad?.join() }

        assertEquals(listOf("bookingKpiShares(7)"), vault.kpiCalls)
        val kpi = vm.state.value.selectionKpi!!
        assertTrue(kpi.complete)
        assertEquals(12_34L, kpi.shares.getValue(7L).expenseCents)
    }

    /** Kern-Stummel für Demo-Tests: liefert nur den Demosnapshot (# CodeRabbit #3189 review). */
    private class DemoCore(private val snapshot: VaultSnapshot) : CoreBridge {
        override val nativeAvailable: Boolean get() = false
        override fun openOwnVault(path: String, key: ByteArray): OwnVault? = null
        override fun demoSnapshot(): VaultSnapshot = snapshot
    }

    @Test
    fun theDemoReloadComputesBudgetUsageFromDemoBookings() {
        val category = Category(id = "5", name = "Essen", role = CategoryRole.Consumption)
        val today = LocalDate.now()
        val simple = booking(id = "1", categoryId = "5").copy(bookingDate = today.withDayOfMonth(3))
        val split = booking(id = "2").copy(
            bookingDate = today.withDayOfMonth(4),
            splits = listOf(SplitPart(categoryId = "5", amountCents = -4_00, note = "A")),
        )
        // Im Vormonat: gehört nicht in die Budgetnutzung des laufenden Monats.
        val lastMonth = booking(id = "3", categoryId = "5").copy(
            bookingDate = today.minusMonths(1).withDayOfMonth(5),
        )
        val core = DemoCore(
            VaultSnapshot(
                // Der Scope-Filter ist konto-basiert (`scopedAccountIds`): ohne Konto läuft
                // `filterBookings` leer und die Budgetnutzung bliebe {}.
                accounts = listOf(
                    Account(id = "1", groupId = "g", bankName = "Demo Bank", name = "Giro",
                            iban = null, kind = AccountKind.Giro, balanceCents = 0),
                ),
                categories = listOf(category), bookings = listOf(simple, split, lastMonth),
            ),
        )
        val vm = AppViewModel(core = core)
        vm.showDemo()
        // Auf den Demo-Modus warten (läuft am Main-Dispatcher des Instrumentariums).
        val deadline = System.currentTimeMillis() + 10_000
        while (vm.state.value.vaultState != VaultState.Demo && System.currentTimeMillis() < deadline) {
            Thread.sleep(50)
        }
        vm.reloadAnalytics(6)
        val budgetDeadline = System.currentTimeMillis() + 10_000
        while (vm.state.value.analyticsBudgetUsage.isEmpty() && System.currentTimeMillis() < budgetDeadline) {
            Thread.sleep(50)
        }
        // 12,34 € einfache Ausgabe + 4,00 € Split-Teil, Vormonat ausgeschlossen.
        assertEquals(mapOf("5" to 12_34L + 4_00L), vm.state.value.analyticsBudgetUsage)
        assertTrue(
            "die Demo fragt keinen Kern-Budgetfortschritt",
            vm.state.value.analyticsBudgetProgress.isEmpty(),
        )
    }

    private fun coreCategory(id: Long, name: String, ownTotalCents: Long) = CoreCategory(
        id = id, parentId = null, name = name, editName = name, sfSymbol = "",
        colorHex = "#FF9500", sortOrder = 0, depth = 0u, path = name,
        ownTotalCents = ownTotalCents, totalCents = ownTotalCents, transactionCount = 1u,
        budgetCents = 10_000L, role = null,
        effectiveRole = uniffi.girocrab_core.CategoryRole.CONSUMPTION,
        inheritedRole = uniffi.girocrab_core.CategoryRole.CONSUMPTION,
    )

    /** #3148: Monatskopf und Top-Kategorien kommen aus dem Kern, nicht aus Rohsummen. */
    @Test
    fun streamTotalsUseCoreForMonthHeaderAndTopCategories() {
        val month = YearMonth.now()
        val account = Account(
            id = "1", groupId = "g", bankName = "Demo Bank", name = "Giro",
            iban = null, kind = AccountKind.Giro, balanceCents = 0,
        )
        val entry = booking(id = "7", accountId = "1").copy(bookingDate = month.atDay(1), amountCents = -4_20)
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            analyticsCashflow = listOf(
                CorePeriodCashflow(key = month.toString(), incomeCents = 100L, expenseCents = 420L),
            )
            analyticsCategories = listOf(coreCategory(3L, "Wohnen", -320L))
            analyticsUncategorizedCents = -100L
        }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account), bookings = listOf(entry)), vault)
        runBlocking { vm.streamTotalsLoad?.join() }

        assertFalse(vm.state.value.streamCoreTotalsLoading)
        val totals = vm.state.value.streamCoreTotals!!
        assertEquals(FlowTotals(100L, 420L), totals.monthlyFlows[month])
        assertEquals(listOf("3", ""), totals.topCategories.map { it.id })
        assertEquals(listOf(320L, 100L), totals.topCategories.map { it.amountCents })
        assertTrue(
            "Monatssummen aus dem Kern für den Konto-Scope",
            "cashflowByPeriod(MONTH, 1, [1], false)" in vault.coreReadCalls,
        )
        assertTrue(
            "Kategoriebeträge aus dem Kern",
            vault.coreReadCalls.any {
                it.startsWith("listCategoriesFilteredAmount(") && "[1]" in it && it.endsWith("untaggedOnly=false)")
            },
        )
        assertTrue(
            "„Ohne Kategorie“ aus dem unterstützten NULL-Kategorie-Aggregat",
            vault.coreReadCalls.any {
                it.startsWith("uncategorizedFilteredAmount(") && "[1]" in it && it.endsWith("untaggedOnly=false)")
            },
        )
        assertFalse(
            "untaggedOnly darf nicht für fehlende Kategorien benutzt werden",
            vault.coreReadCalls.any { it.endsWith("untaggedOnly=true)") },
        )
    }

    /** #4102 review: „ohne Kategorie“ ist kein Tag-Filter und überspringt die Kategorieliste. */
    @Test
    fun uncategorizedOnlyFilterUsesOnlyTheUncategorizedCoreAggregate() {
        val month = YearMonth.now()
        val account = Account(
            id = "1", groupId = "g", bankName = "Demo Bank", name = "Giro",
            iban = null, kind = AccountKind.Giro, balanceCents = 0,
        )
        val entry = booking(id = "7", accountId = "1").copy(bookingDate = month.atDay(1), amountCents = -4_20)
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            analyticsCategories = listOf(coreCategory(3L, "Wohnen", -320L))
            analyticsUncategorizedCents = -100L
        }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account), bookings = listOf(entry)), vault)
        runBlocking { vm.streamTotalsLoad?.join() }
        // initiale Reads verwerfen, damit die Assertion ausschließlich den Filter-Load prüft
        // (# CodeRabbit #4102 review): die Log-Zeile von listCategoriesFilteredAmount
        // enthält tagIds nicht, ein bloßes Suchen nach "[5]" wäre ein Blindflug.
        vault.coreReadCalls.clear()

        // #4102 review: der unabhängige Tag-Filter bleibt über tagId erhalten, während
        // uncategorizedOnly nicht in den Tag-Filter untaggedOnly übersetzt wird.
        vm.setFilter(BookingFilter(direction = Direction.Expense, tagId = "5", uncategorizedOnly = true))
        runBlocking { vm.streamTotalsLoad?.join() }

        val totals = vm.state.value.streamCoreTotals!!
        assertEquals(listOf(""), totals.topCategories.map { it.id })
        assertEquals(listOf(100L), totals.topCategories.map { it.amountCents })
        assertFalse(
            "bei uncategorizedOnly wird die Kategorieliste nicht abgefragt",
            vault.coreReadCalls.any { it.startsWith("listCategoriesFilteredAmount(") },
        )
        assertTrue(
            "der unabhängige Tag-Filter bleibt erhalten",
            vault.coreReadCalls.any {
                it.startsWith("uncategorizedFilteredAmount(") && "[5]" in it && it.endsWith("untaggedOnly=false)")
            },
        )
        assertFalse(vault.coreReadCalls.any { it.endsWith("untaggedOnly=true)") })
    }

    /** #4102 review: bei gewählter Kategorie darf „Ohne Kategorie“ nicht angehängt werden. */
    @Test
    fun categoryFilterSkipsTheUncategorizedCoreAggregate() {
        val month = YearMonth.now()
        val account = Account(
            id = "1", groupId = "g", bankName = "Demo Bank", name = "Giro",
            iban = null, kind = AccountKind.Giro, balanceCents = 0,
        )
        val entry = booking(id = "7", accountId = "1").copy(bookingDate = month.atDay(1), amountCents = -4_20)
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            analyticsCategories = listOf(coreCategory(3L, "Wohnen", -320L))
            analyticsUncategorizedCents = -100L
        }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account), bookings = listOf(entry)), vault)
        runBlocking { vm.streamTotalsLoad?.join() }
        vault.coreReadCalls.clear()

        vm.setFilter(BookingFilter(direction = Direction.Expense, categoryId = "3"))
        runBlocking { vm.streamTotalsLoad?.join() }

        val totals = vm.state.value.streamCoreTotals!!
        assertEquals(listOf("3"), totals.topCategories.map { it.id })
        assertEquals(listOf(320L), totals.topCategories.map { it.amountCents })
        assertFalse(
            "bei gewählter Kategorie wird das unkategorisierte Aggregat nicht abgefragt",
            vault.coreReadCalls.any { it.startsWith("uncategorizedFilteredAmount(") },
        )
        assertTrue(
            "die Kategorieliste wird weiterhin abgefragt",
            vault.coreReadCalls.any { it.startsWith("listCategoriesFilteredAmount(") },
        )
    }

    /** #3148: eine gescheiterte Kernabfrage lässt die Summen „fehlen“, nie eine Rohsumme. */
    @Test
    fun aFailedStreamTotalsReadLeavesTheTotalsMissingNotZero() {
        val month = YearMonth.now()
        val account = Account(
            id = "1", groupId = "g", bankName = "Demo Bank", name = "Giro",
            iban = null, kind = AccountKind.Giro, balanceCents = 0,
        )
        val entry = booking(id = "7", accountId = "1").copy(bookingDate = month.atDay(1), amountCents = -4_20)
        val vm = AppViewModel()
        val vault = RecordingVault().apply {
            failCoreRead = "cashflowByPeriod"
            analyticsCashflow = listOf(
                CorePeriodCashflow(key = month.toString(), incomeCents = 100L, expenseCents = 420L),
            )
        }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account), bookings = listOf(entry)), vault)
        runBlocking { vm.streamTotalsLoad?.join() }

        assertFalse(vm.state.value.streamCoreTotalsLoading)
        assertNull("kein stiller Ersatz aus Rohbeträgen", vm.state.value.streamCoreTotals)
        assertNull("der Lesefehler wird nicht als Fehlerbanner gezeigt", vm.state.value.error)
    }

    /** #3148: nach einem Write zieht der Monatskopf die neuen Kernsummen nach. */
    @Test
    fun aWriteRefreshesStreamTotalsFromTheCore() {
        val month = YearMonth.now()
        val account = offlineAccount()
        val entry = booking(id = "7", accountId = "7").copy(bookingDate = month.atDay(1), amountCents = -1_00)
        val vm = AppViewModel()
        val vault = RecordingVault(
            answer = { VaultSnapshot(accounts = listOf(account), bookings = listOf(entry)) },
        ).apply {
            offlineIds = listOf(7)
            analyticsCashflow = listOf(
                CorePeriodCashflow(key = month.toString(), incomeCents = 0L, expenseCents = 100L),
            )
        }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account), bookings = listOf(entry)), vault)
        runBlocking { vm.streamTotalsLoad?.join() }
        assertEquals(FlowTotals(0L, 100L), vm.state.value.streamCoreTotals!!.monthlyFlows[month])
        val readsBefore = vault.coreReadCalls.size

        vault.analyticsCashflow = listOf(
            CorePeriodCashflow(key = month.toString(), incomeCents = 0L, expenseCents = 900L),
        )
        vm.saveManualBooking("7", null, month.atDay(2).toString(), -8_00, "Bäcker", "Brötchen", null, "")
        await(vm)
        runBlocking { vm.streamTotalsLoad?.join() }

        assertEquals(FlowTotals(0L, 900L), vm.state.value.streamCoreTotals!!.monthlyFlows[month])
        assertTrue("der Write löst eine neue Kernabfrage aus", vault.coreReadCalls.size > readsBefore)
        assertEquals(
            listOf("saveManualBooking(7, null, ${month.atDay(2)}, -800, Bäcker, Brötchen, null, )"),
            vault.calls,
        )
    }

    /** #4102 review: ein teilweise gelungener Kategorie-Batch aktualisiert auch die Stream-Summen. */
    @Test
    fun aPartiallyFailedCategoryBatchRefreshesStreamTotalsAndKeepsTheError() {
        val month = YearMonth.now()
        val account = Account(
            id = "1", groupId = "g", bankName = "Demo Bank", name = "Giro",
            iban = null, kind = AccountKind.Giro, balanceCents = 0,
        )
        val first = booking(id = "7", accountId = "1").copy(bookingDate = month.atDay(1), amountCents = -4_20)
        val second = booking(id = "8", accountId = "1").copy(bookingDate = month.atDay(2), amountCents = -5_00)
        val vm = AppViewModel()
        val vault = RecordingVault(
            answer = {
                VaultSnapshot(
                    accounts = listOf(account),
                    bookings = listOf(first.copy(categoryId = "3"), second),
                )
            },
        ).apply {
            analyticsCashflow = listOf(
                CorePeriodCashflow(key = month.toString(), incomeCents = 0L, expenseCents = 420L),
            )
            analyticsCategories = listOf(coreCategory(3L, "Wohnen", -320L))
            analyticsUncategorizedCents = -100L
            failCategoryWriteOn = 8L
            // Sobald der erste Write des Batches gelungen ist, ändert sich das
            // Kategorie-Aggregat im Kern: -420 statt -320 für „Wohnen“, kein
            // unkategorisierter Rest mehr (# CodeRabbit #4102 review).
            afterSuccessfulWrite = { call ->
                if (call.startsWith("setTransactionCategory(7, 3)")) {
                    analyticsCategories = listOf(coreCategory(3L, "Wohnen", -420L))
                    analyticsUncategorizedCents = 0L
                }
            }
        }
        vm.adoptOwnVault(VaultSnapshot(accounts = listOf(account), bookings = listOf(first, second)), vault)
        runBlocking { vm.streamTotalsLoad?.join() }
        assertEquals(FlowTotals(0L, 420L), vm.state.value.streamCoreTotals!!.monthlyFlows[month])

        vm.setCategoryForBookings(listOf("7", "8"), "3")
        await(vm)
        runBlocking { vm.streamTotalsLoad?.join() }

        assertEquals(listOf("setTransactionCategory(7, 3)"), vault.calls)
        assertNotNull("der ursprüngliche Schreibfehler bleibt sichtbar", vm.state.value.error)
        assertTrue(vm.state.value.error!!.contains("Schreibfehler im Test"))
        assertTrue("der Snapshot mit dem erfolgreichen Write wurde übernommen", vm.state.value.data.bookings.any { it.id == "7" && it.categoryId == "3" })
        // Der automatische Refresh nach dem Teilfehler muss die neuen Kategorie-Summen
        // enthalten — ohne explizites reloadStreamTotals() (# CodeRabbit #4102 review).
        val totals = vm.state.value.streamCoreTotals!!
        assertEquals(FlowTotals(0L, 420L), totals.monthlyFlows[month])
        assertEquals(listOf("3"), totals.topCategories.map { it.id })
        assertEquals(listOf(420L), totals.topCategories.map { it.amountCents })
    }

    /** 3.2b: own-vault manual loans are written through the core and deleted like iOS. */
    @Test
    fun manualLoanWritesThroughTheCoreAndDeletesArchived() {
        val vm = AppViewModel()
        val vault = RecordingVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)
        val loan = ManualLoan(
            accountId = "",
            name = " Autokredit ",
            originalCents = 1_200_000,
            anchorDate = LocalDate.of(2026, 1, 15),
            anchorBalanceCents = 900_000,
            interestRatePpm = 49_900,
            matchExpr = " name:\"Bank\" ",
            remainingCents = 900_000,
            asOfDate = null,
            paymentCount = 0,
            paidCents = 0,
            principalCents = 0,
            interestCents = 0,
            beforeAnchorCount = 0,
            lastPaymentCents = null,
            lastPaymentDate = null,
            monthsLeft = null,
        )

        vm.upsertLoan(loan)
        await(vm)
        assertEquals(
            listOf("createManualLoan(Autokredit, 1200000, 2026-01-15, 900000, 49900, name:\"Bank\")"),
            vault.calls,
        )

        vault.calls.clear()
        vm.upsertLoan(loan.copy(accountId = "12"))
        await(vm)
        assertEquals(
            listOf("updateManualLoan(12, Autokredit, 1200000, 2026-01-15, 900000, 49900, name:\"Bank\")"),
            vault.calls,
        )

        vault.calls.clear()
        vm.deleteLoan("12")
        await(vm)
        assertEquals(listOf("setAccountArchived(12, true)", "deleteAccount(12)"), vault.calls)
    }
}
