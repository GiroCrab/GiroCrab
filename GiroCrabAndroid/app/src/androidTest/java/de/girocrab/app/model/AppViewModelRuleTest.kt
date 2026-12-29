package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.StandingOrderRequest
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferTemplate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import uniffi.girocrab_core.Booking as CoreBooking
import uniffi.girocrab_core.BookingDirection as CoreBookingDirection
import uniffi.girocrab_core.Category as CoreCategory
import uniffi.girocrab_core.KnownRecipient as CoreKnownRecipient
import uniffi.girocrab_core.PeriodCashflow as CorePeriodCashflow
import uniffi.girocrab_core.PeriodGranularity as CorePeriodGranularity
import uniffi.girocrab_core.Rule as CoreRule
import uniffi.girocrab_core.RuleSkips as CoreRuleSkips

/**
 * The rule editor goes through the core (#1880): `save_rule` → `apply_rule` → reload, `delete_rule`
 * and `preview_rule` the same way, exactly the three steps the Apple client takes after an edit
 * (`AppModel+Editing.swift`). Nothing is matched in Kotlin any more, so the tests here check the
 * calls and what the reload shows — not the matching itself, which the core owns.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelRuleTest {

    /** Records every rule call with the fields the app mapped, and answers like the vault would. */
    private class RuleVault(
        private val savedId: Long = 77L,
        private val appliedCount: Int = 3,
        private val reloaded: (String) -> VaultSnapshot = { VaultSnapshot() },
        private val failOn: String? = null,
        private val previewFails: Boolean = false,
        private val failApplyOnCall: Int? = null,
        private val snapshotFails: Boolean = false,
        private val skips: CoreRuleSkips = CoreRuleSkips(0u, 0u, 0u, 0u, 0u),
    ) : OwnVault {
        val calls = mutableListOf<String>()
        var reloads = 0
            private set
        private var applies = 0
        private var stored = VaultSnapshot()

        override fun listVaults(): List<de.girocrab.app.security.ManagedVault> = emptyList()
        override fun createVault(name: String): de.girocrab.app.security.ManagedVault =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")
        override fun deleteVault(id: String): Unit =
            throw UnsupportedOperationException("Tresorverwaltung läuft hier nicht über den Kern")

        override val accountCount: Int get() = 0
        override val accountNames: List<String> get() = emptyList()
        override fun writeBackup(destPath: String, password: String) = Unit

        override fun restoreBackup(backupPath: String, password: String) = Unit
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long) = 0L
        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun =
            throw UnsupportedOperationException("Überweisungen laufen hier nicht über den Kern")

        override fun listTransferTemplates(): List<TransferTemplate> = emptyList()
        override fun saveTransferTemplate(template: TransferTemplate): Long =
            throw UnsupportedOperationException("Vorlagen laufen hier nicht über den Kern")
        override fun deleteTransferTemplate(id: Long) =
            throw UnsupportedOperationException("Vorlagen laufen hier nicht über den Kern")
        override fun beginStandingOrder(request: StandingOrderRequest, secret: String, demo: Boolean): TransferRun =
            throw UnsupportedOperationException("Daueraufträge laufen hier nicht über den Kern")

        override fun setTransactionSplits(
            bookingId: Long,
            splits: List<uniffi.girocrab_core.TransactionSplitInput>,
        ): Unit = throw UnsupportedOperationException("Splits laufen hier nicht über den Kern")

        override fun listTransactionSplits(bookingId: Long): List<uniffi.girocrab_core.TransactionSplit> =
            throw UnsupportedOperationException("Splits laufen hier nicht über den Kern")
        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
            throw UnsupportedOperationException("Abrufe laufen hier nicht über den Kern")
        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun =
            throw UnsupportedOperationException("Stillabgleich läuft hier nicht über den Kern")

        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun =
            throw UnsupportedOperationException("Konto-Abruf läuft hier nicht über den Kern")

        override fun checkpoint() = Unit

        // Bankzugänge führt der Kern; hier ist die Liste leer, damit das Öffnen keinen Fehler setzt.
        override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> = emptyList()
        // Einstellungen haben ihren eigenen Test (`AppViewModelWriteTest`); hier ist der Katalog
        // leer, damit das Lesen beim Öffnen des Tresors keinen Fehler setzt.
        override fun listSettings(): List<uniffi.girocrab_core.SettingEntry> = emptyList()
        override fun getSetting(key: String): String? = null
        override fun setSetting(key: String, value: String) = Unit
        override fun fintsProductIdMode(): String = ""
        override fun setFintsProductIdMode(mode: String) = Unit
        override fun fintsProductIdSource(): String = ""
        override fun close() = Unit
        override fun seedDemoData(): Int = 0

        override fun snapshot(): VaultSnapshot {
            reloads++
            // The core committed, the reload does not: "saved, list stale" (#2311 review).
            if (snapshotFails) throw IllegalStateException("Snapshot nicht lesbar")
            return stored
        }

        private fun record(call: String) {
            calls += call
            if (failOn != null && call.startsWith(failOn)) throw IllegalStateException("Regelfehler im Test")
            stored = reloaded(call)
        }

        override fun saveRule(rule: CoreRule): Long {
            record("saveRule(id=${rule.id}, ${rule.name}, p${rule.priority}, ${rule.field}, ${rule.matchKind}, " +
                "c${rule.categoryId}, t${rule.tagIds}, ${rule.pattern})")
            return savedId
        }

        override fun deleteRule(ruleId: Long) = record("deleteRule($ruleId)")
        override fun applyRules(onlyUncategorized: Boolean): Int {
            record("applyRules($onlyUncategorized)")
            return appliedCount
        }

        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int {
            applies++
            if (failApplyOnCall == applies) throw IllegalStateException("Regelfehler im Test")
            record("applyRule($ruleId, $onlyUncategorized)")
            return appliedCount
        }

        override fun ruleSkippedMatches(ruleId: Long, onlyUncategorized: Boolean): CoreRuleSkips = skips

        override fun previewRule(rule: CoreRule, limit: Int): List<CoreBooking> {
            record("previewRule(${rule.pattern}, $limit)")
            if (previewFails) throw IllegalStateException("RegEx nicht fertig")
            return emptyList()
        }

        // #2401: die Empfängerliste kommt aus dem Kern; dieser Test handelt von Regeln.
        override fun knownRecipients(): List<CoreKnownRecipient> = emptyList()

        override fun setMerchantDomain(merchantKey: String, domain: String?): String? = notWired()
        override suspend fun fetchLogo(domain: String): ByteArray? = null

        // Not part of this test: the write path of #1430 has its own.
        override fun setTransactionCategory(bookingId: Long, categoryId: Long?) = notWired()
        override fun updateTransactionNote(bookingId: Long, note: String) = notWired()
        override fun setTransactionChecked(bookingId: Long, checked: Boolean) = notWired()
        override fun updateTransactionText(bookingId: Long, counterparty: String, purpose: String) = notWired()
        override fun setCheckedForIds(ids: List<Long>, checked: Boolean) = notWired()
        override fun setCheckedForFilter(
            filter: uniffi.girocrab_core.BookingFilter,
            checked: Boolean,
        ): List<Long> = notWired()
        override fun setBookingTags(bookingId: Long, tagIds: List<Long>) = notWired()
        override fun createTag(name: String, colorHex: String) = notWired()
        override fun deleteTag(tagId: Long) = notWired()
        override fun createCategory(name: String, parentId: Long?, sfSymbol: String, colorHex: String): Long = notWired()
        override fun deleteCategory(categoryId: Long) = notWired()

        // 3.4 (#3148): die Auswertung hat ihren eigenen Test (`AppViewModelWriteTest`).
        override fun cashflowByPeriod(
            granularity: CorePeriodGranularity,
            count: Int,
            accountIds: List<Long>?,
            respectInTotal: Boolean,
        ): List<CorePeriodCashflow> = notWired()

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
        ): List<CoreCategory> = notWired()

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
        ): Long = notWired()

        override fun setCategoryBudget(categoryId: Long, budgetCents: Long?) = notWired()

        // 3.4 (#3148): Budgetfortschritt und KPI-Shares haben ihren Test in AppViewModelWriteTest.
        override fun listCategoryBudgetProgress(
            year: Int,
            month: Int,
        ): List<de.girocrab.app.model.CoreCategoryBudgetProgress> = emptyList()

        override fun bookingKpiShares(ids: List<Long>): List<de.girocrab.app.model.CoreKpiShare> = emptyList()

        override fun markBookingRecurring(
            bookingId: Long,
            interval: RecurrenceInterval,
            customDates: List<String>,
        ) = notWired()

        private fun notWired(): Nothing = throw UnsupportedOperationException("not part of this test")
    }

    @Test
    fun aNewRuleIsSavedAndAppliedInOneGo() {
        val vm = AppViewModel()
        val vault = RuleVault()
        vm.adoptOwnVault(VaultSnapshot(rules = listOf(rule(id = "5", priority = 30))), vault)

        vm.saveRule(rule(id = "0", priority = 0))
        await(vm)

        assertEquals(
            "save first, then apply the id the core returned, then reload",
            listOf(
                "saveRule(id=0, REWE-Regel, p40, ANY, KEYWORD, c0, t[], REWE)",
                "applyRule(77, false)",
            ),
            vault.calls,
        )
        assertEquals("one reload after the write", 1, vault.reloads)
        assertNull(vm.state.value.error)
        assertFalse(vm.state.value.saving)
    }

    /** An edit must not move the rule to the back of the evaluation order. */
    @Test
    fun editingKeepsTheStoredPriority() {
        val vm = AppViewModel()
        val vault = RuleVault()
        vm.adoptOwnVault(VaultSnapshot(rules = listOf(rule(id = "42", priority = 5))), vault)

        vm.saveRule(rule(id = "42", priority = 5))
        await(vm)

        assertTrue("unexpected call: ${vault.calls}", vault.calls.first().startsWith("saveRule(id=42, "))
        assertTrue("priority 5 is passed through, got ${vault.calls}", vault.calls.first().contains("p5,"))
    }

    @Test
    fun applyingToUncategorizedSavesFirstAndReportsTheCount() {
        val vm = AppViewModel()
        val vault = RuleVault(appliedCount = 4)
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.applyRuleToUncategorized(rule(id = "9", priority = 10))
        await(vm)

        assertEquals(
            listOf(
                "saveRule(id=9, REWE-Regel, p10, ANY, KEYWORD, c0, t[], REWE)",
                "applyRule(77, true)",
            ),
            vault.calls,
        )
        assertEquals("the core's count reaches the editor", 4, vm.state.value.ruleApplied)
    }

    @Test
    fun anApplyThatChangedNothingNamesWhyTheHitsWereSkipped() {
        val vm = AppViewModel()
        val vault = RuleVault(appliedCount = 0, skips = CoreRuleSkips(0u, 3u, 0u, 0u, 12u))
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.applyRuleToUncategorized(rule(id = "9"))
        await(vm)

        assertEquals(0, vm.state.value.ruleApplied)
        assertEquals("3 gesplittet, 12 durch eine Regel mit höherer Priorität", vm.state.value.ruleSkipped)
    }

    @Test
    fun anApplyThatChangedSomethingDoesNotAskWhyAndKeepsNoReason() {
        val vm = AppViewModel()
        val vault = RuleVault(appliedCount = 2, skips = CoreRuleSkips(0u, 3u, 0u, 0u, 0u))
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.applyRuleToUncategorized(rule(id = "9"))
        await(vm)

        assertEquals(2, vm.state.value.ruleApplied)
        assertNull(vm.state.value.ruleSkipped)
    }

    @Test
    fun deletingARuleGoesThroughTheCore() {
        val vm = AppViewModel()
        val vault = RuleVault()
        vm.adoptOwnVault(VaultSnapshot(rules = listOf(rule(id = "42", priority = 5))), vault)

        vm.deleteRule("42")
        await(vm)

        assertEquals(listOf("deleteRule(42)"), vault.calls)
        assertEquals("the list comes from the reload, not from the local edit", 1, vault.reloads)
    }

    @Test
    fun thePreviewIsTheCoresAnswer() {
        val vm = AppViewModel()
        val vault = RuleVault()
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.previewRule(rule())
        awaitPreview(vm)

        assertEquals(
            "the core answers the draft, not a Kotlin matcher, and gets the editor's limit",
            listOf("previewRule(REWE, ${AppViewModel.PREVIEW_LIMIT})"),
            vault.calls,
        )
        assertFalse("the preview finishes", vm.state.value.rulePreviewLoading)
        assertNull(vm.state.value.error)
    }

    @Test
    fun aFailedSaveIsReported() {
        val vm = AppViewModel()
        val vault = RuleVault(failOn = "saveRule")
        vm.adoptOwnVault(VaultSnapshot(rules = listOf(rule(id = "42", priority = 5))), vault)

        vm.saveRule(rule(id = "42", priority = 5))
        await(vm)

        val error = vm.state.value.error
        assertNotNull("a rejected rule write must not stay silent", error)
        assertTrue("unexpected message: $error", error!!.contains("Regel speichern fehlgeschlagen"))
        assertTrue("the core's reason is part of it: $error", error.contains("Regelfehler im Test"))
        assertEquals("nothing was applied", 1, vault.calls.size)
        assertEquals("and nothing was reloaded", 0, vault.reloads)
    }

    /** Without a handle (the demo snapshot) rules stay in memory, as before. */
    @Test
    fun withoutAHandleTheRuleStaysLocal() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault = null)

        vm.saveRule(rule(id = "0", priority = 0))
        await(vm)

        val stored = vm.state.value.data.rules.single()
        assertEquals("a demo rule gets a local id", "r_", stored.id.take(2))
        assertEquals("and keeps what the editor entered", "REWE", stored.pattern)
        assertNull(vm.state.value.error)
    }

    /** The editor's apply button needs a core; the demo has none. */
    @Test
    fun applyingWithoutAHandleSaysSo() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault = null)

        vm.applyRuleToUncategorized(rule())

        assertEquals(
            "Regeln anwenden braucht den eigenen Tresor",
            vm.state.value.error,
        )
        assertNull(vm.state.value.ruleApplied)
    }

    /**
     * A failed apply must not hide the rule: the core committed the save on its own, so the reload
     * still runs and the message says what did not happen. "Speichern" closes the editor before the
     * write returns, so the id goes to nobody — only the apply failure is reported (`2e23e979`).
     */
    @Test
    fun aFailedApplyStillShowsTheSavedRule() {
        val vm = AppViewModel()
        val vault = RuleVault(failOn = "applyRule")
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.saveRule(rule(id = "0", priority = 0))
        await(vm)

        assertEquals(
            "the save committed first, the apply failed on top of it",
            listOf(
                "saveRule(id=0, REWE-Regel, p10, ANY, KEYWORD, c0, t[], REWE)",
                "applyRule(77, false)",
            ),
            vault.calls,
        )
        assertEquals("the save happened, the reload too", 1, vault.reloads)
        assertNull(
            "saving closes the editor, so the id has nobody to go to",
            vm.state.value.ruleSavedId,
        )
        val error = vm.state.value.error
        assertNotNull("the failed apply is reported", error)
        assertTrue("unexpected message: $error", error!!.contains("Regel anwenden fehlgeschlagen"))
        assertTrue("the core's reason is part of it: $error", error.contains("Regelfehler im Test"))
    }

    /**
     * The review on #2309: after "Anwenden" the draft used to keep id 0, so a second click created a
     * second rule. The editor adopts the id, and the next call edits that rule.
     */
    @Test
    fun aSecondApplyEditsTheSavedRuleInsteadOfAddingOne() {
        val vm = AppViewModel()
        val vault = RuleVault(appliedCount = 2)
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.applyRuleToUncategorized(rule(id = "0"))
        await(vm)
        assertEquals("the core's id goes back to the editor", "77", vm.state.value.ruleSavedId)

        // What the editor does next: it builds its draft from the adopted id.
        vm.applyRuleToUncategorized(rule(id = vm.state.value.ruleSavedId!!))
        await(vm)

        assertEquals(
            listOf(
                "saveRule(id=0, REWE-Regel, p10, ANY, KEYWORD, c0, t[], REWE)",
                "applyRule(77, true)",
                // The second draft carries id 77, so its priority is passed through — 0 is a valid
                // value here, and the rule must not be pushed to the back of the order.
                "saveRule(id=77, REWE-Regel, p0, ANY, KEYWORD, c0, t[], REWE)",
                "applyRule(77, true)",
            ),
            vault.calls,
        )
    }

    /** A half-typed regex is not an app failure; the editor says why, the snackbar stays quiet. */
    @Test
    fun previewErrorsStayInTheEditor() {
        val vm = AppViewModel()
        val vault = RuleVault(previewFails = true)
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.previewRule(rule())
        awaitPreview(vm)

        assertNull("no global error for a preview", vm.state.value.error)
        val message = vm.state.value.rulePreviewError
        assertNotNull("the editor gets the reason", message)
        assertTrue("unexpected message: $message", message!!.contains("Vorschau fehlgeschlagen"))
        assertFalse("and no spinner is left", vm.state.value.rulePreviewLoading)
    }

    /** "Alle anwenden" needs a core; the demo vault has none and has to say so. */
    @Test
    fun applyingAllRulesWithoutAHandleSaysSo() {
        val vm = AppViewModel()
        vm.adoptOwnVault(VaultSnapshot(), vault = null)

        vm.applyRules()

        assertEquals("Regeln anwenden braucht den eigenen Tresor", vm.state.value.error)
    }

    /**
     * #2311 review: two new rules queued before the first reload both read the same maximum and land
     * on the same priority. The allocation belongs inside the write lock.
     */
    @Test
    fun twoQueuedNewRulesGetDifferentPriorities() {
        val vm = AppViewModel()
        val saved = rule(id = "77", priority = 10)
        // Every reload answers with the saved rule — also the one after `apply_rule`, or the fake
        // would hand back an empty vault and the second draft would look like the first.
        val vault = RuleVault(reloaded = { VaultSnapshot(rules = listOf(saved)) })
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.saveRule(rule(id = "0"))
        vm.saveRule(rule(id = "0"))
        await(vm)

        val saves = vault.calls.filter { it.startsWith("saveRule") }
        assertEquals("both drafts reached the core: $saves", 2, saves.size)
        assertTrue("the first new rule starts at 10: $saves", saves[0].contains(", p10,"))
        assertTrue("the second must not reuse 10: $saves", saves[1].contains(", p20,"))
    }

    /**
     * #2311 review: after a successful apply the count stayed on screen while the next attempt
     * failed, so the old number described the wrong action.
     */
    @Test
    fun aFailedSecondApplyDropsTheOldCount() {
        val vm = AppViewModel()
        val vault = RuleVault(appliedCount = 2, failApplyOnCall = 2)
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.applyRuleToUncategorized(rule(id = "0"))
        await(vm)
        assertEquals("the first attempt reports its count", 2, vm.state.value.ruleApplied ?: -1)

        vm.applyRuleToUncategorized(rule(id = vm.state.value.ruleSavedId!!))
        await(vm)

        assertNull("the old count must not sit next to the new error", vm.state.value.ruleApplied)
        assertNotNull("the failed apply is reported", vm.state.value.error)
    }

    /**
     * #2311 review: a failed reload after a committed save used to read as "save failed" — and a
     * retry then wrote the rule a second time. Now it says what is true: saved, list stale.
     */
    @Test
    fun aStaleSnapshotSaysSavedNotFailed() {
        val vm = AppViewModel()
        val vault = RuleVault(snapshotFails = true)
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.saveRule(rule(id = "0"))
        await(vm)

        val error = vm.state.value.error
        assertNotNull("the stale list is reported", error)
        assertFalse("a committed save must not read as failed: $error", error!!.contains("fehlgeschlagen"))
        assertTrue("unexpected message: $error", error.contains("gespeichert, aber die Liste ist veraltet"))
        assertEquals("the rule did reach the core", 1, vault.calls.count { it.startsWith("saveRule") })
    }

    /** The same for the editor's apply: the id still comes back, so no second rule is created. */
    @Test
    fun aStaleSnapshotStillHandsTheIdToTheEditor() {
        val vm = AppViewModel()
        val vault = RuleVault(snapshotFails = true)
        vm.adoptOwnVault(VaultSnapshot(), vault)

        vm.applyRuleToUncategorized(rule(id = "0"))
        await(vm)

        assertEquals("the editor can edit the saved rule", "77", vm.state.value.ruleSavedId)
    }

    /**
     * #2311 review: the core refuses a blank pattern for every kind (`vault/rules.rs`), so the editor
     * must not enable "Speichern" for a regex of spaces.
     */
    @Test
    fun aWhitespaceOnlyRegexIsNoCondition() {
        assertFalse(
            "a blank pattern is no condition, also for regex",
            rule(id = "0").copy(matchKind = MatchKind.Regex, pattern = "   ").hasCondition,
        )
        assertTrue(
            "whitespace inside a pattern stays meaningful",
            rule(id = "0").copy(matchKind = MatchKind.Regex, pattern = "a b").hasCondition,
        )
    }

    private fun rule(id: String = "0", priority: Int = 0) = Rule(
        id = id,
        name = "REWE-Regel",
        field = RuleField.Any,
        matchKind = MatchKind.Keyword,
        pattern = "REWE",
        categoryId = null,
        priority = priority,
    )

    private fun await(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.lastWrite?.isCompleted != false) return
            Thread.sleep(10)
        }
        throw AssertionError("the write did not finish within $timeoutMs ms")
    }

    private fun awaitPreview(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (!vm.state.value.rulePreviewLoading) return
            Thread.sleep(10)
        }
        throw AssertionError("the preview did not finish within $timeoutMs ms")
    }
}
