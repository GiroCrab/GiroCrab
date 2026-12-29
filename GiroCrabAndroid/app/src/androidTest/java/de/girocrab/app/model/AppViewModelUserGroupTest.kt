package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import de.girocrab.app.security.OwnVault
import de.girocrab.app.security.StandingOrderRequest
import de.girocrab.app.security.SyncRun
import de.girocrab.app.security.TransferRequest
import de.girocrab.app.security.TransferRun
import de.girocrab.app.security.TransferTemplate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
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
 * Block 4.3: die Nutzergruppen-Methoden des ViewModels gehen über den Kern (writeThrough/queueWrite)
 * und zeigen danach nur den neu gelesenen Snapshot — nichts optimistisch. Der RecordingVault hält
 * jeden Aufruf fest; ein unveränderter Wert darf keinen erzeugen.
 */
@RunWith(AndroidJUnit4::class)
class AppViewModelUserGroupTest {

    private class RecordingVault(
        private val reloaded: (String) -> VaultSnapshot = { VaultSnapshot() },
    ) : OwnVault {
        val calls = mutableListOf<String>()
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
        override fun writeBackup(destPath: String, password: String) = Unit
        override fun restoreBackup(backupPath: String, password: String) = Unit
        override fun createOfflineAccount(name: String, kind: String, currency: String, openingCents: Long) = 0L
        override fun beginTransfer(request: TransferRequest, secret: String, demo: Boolean): TransferRun =
            notWired()
        override fun listTransferTemplates(): List<TransferTemplate> = emptyList()
        override fun saveTransferTemplate(template: TransferTemplate): Long = notWired()
        override fun deleteTransferTemplate(id: Long) = notWired()
        override fun beginStandingOrder(request: StandingOrderRequest, secret: String, demo: Boolean): TransferRun =
            notWired()
        override fun beginSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = notWired()
        override fun beginQuietSync(connectionId: Long, secret: String, demo: Boolean): SyncRun = notWired()
        override fun beginAccountSync(accountId: Long, secret: String, demo: Boolean): SyncRun = notWired()
        override fun checkpoint() = Unit
        override fun close() = Unit
        override fun setSetting(key: String, value: String) = Unit
        override fun setFintsProductIdMode(mode: String) = Unit
        override fun getSetting(key: String): String? = null
        override fun fintsProductIdMode(): String = ""
        override fun fintsProductIdSource(): String = ""
        override fun listSettings(): List<uniffi.girocrab_core.SettingEntry> = emptyList()
        override fun listBankConnections(): List<uniffi.girocrab_core.BankConnection> = emptyList()
        override fun seedDemoData(): Int = 0

        override fun snapshot(): VaultSnapshot {
            reloads++
            return stored
        }

        private fun record(call: String) {
            calls += call
            stored = reloaded(call)
        }

        private fun notWired(): Nothing = throw UnsupportedOperationException("not part of this test")

        override fun saveRule(rule: CoreRule): Long = notWired()
        override fun deleteRule(ruleId: Long) = notWired()
        override fun applyRules(onlyUncategorized: Boolean): Int = notWired()
        override fun applyRule(ruleId: Long, onlyUncategorized: Boolean): Int = notWired()
        override fun ruleSkippedMatches(ruleId: Long, onlyUncategorized: Boolean): CoreRuleSkips =
            CoreRuleSkips(0u, 0u, 0u, 0u, 0u)
        override fun previewRule(rule: CoreRule, limit: Int): List<CoreBooking> = notWired()
        override fun knownRecipients(): List<CoreKnownRecipient> = emptyList()

        override fun setMerchantDomain(merchantKey: String, domain: String?): String? = notWired()
        override suspend fun fetchLogo(domain: String): ByteArray? = null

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
        override fun setTransactionSplits(
            bookingId: Long,
            splits: List<uniffi.girocrab_core.TransactionSplitInput>,
        ) = notWired()
        override fun listTransactionSplits(bookingId: Long): List<uniffi.girocrab_core.TransactionSplit> =
            notWired()
        override fun createTag(name: String, colorHex: String) = notWired()
        override fun deleteTag(tagId: Long) = notWired()
        override fun createCategory(
            name: String,
            parentId: Long?,
            sfSymbol: String,
            colorHex: String,
        ): Long = notWired()
        override fun deleteCategory(categoryId: Long) = notWired()
        override fun setCategoryBudget(categoryId: Long, budgetCents: Long?) = notWired()
        override fun listCategoryBudgetProgress(year: Int, month: Int): List<CoreCategoryBudgetProgress> =
            emptyList()
        override fun bookingKpiShares(ids: List<Long>): List<CoreKpiShare> = emptyList()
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

        override fun listUserGroups(): List<UserGroup> = stored.userGroups

        override fun createUserGroupIn(name: String, sfSymbol: String, parentUuid: String?): String {
            record("createUserGroupIn($name, $sfSymbol, ${parentUuid ?: "null"})")
            return "new-uuid"
        }

        override fun updateUserGroup(
            uuid: String,
            name: String,
            sfSymbol: String,
            includeInTotal: Boolean,
        ) = record("updateUserGroup($uuid, $name, $sfSymbol, $includeInTotal)")

        override fun setUserGroupParent(uuid: String, parentUuid: String?) =
            record("setUserGroupParent($uuid, ${parentUuid ?: "null"})")

        override fun deleteUserGroup(uuid: String) = record("deleteUserGroup($uuid)")

        override fun mergeUserGroups(fromUuid: String, intoUuid: String) =
            record("mergeUserGroups($fromUuid, $intoUuid)")

        override fun moveAccountToGroup(accountId: Long, groupUuid: String?, index: Int?) =
            record("moveAccountToGroup($accountId, ${groupUuid ?: "null"}, ${index ?: "null"})")

        override fun setUserGroupColor(uuid: String, colorHex: String?) =
            record("setUserGroupColor($uuid, ${colorHex ?: "null"})")

        override fun reorderUserGroups(uuids: List<String>) =
            record("reorderUserGroups(${uuids.joinToString(", ")})")

        override fun reorderAccountsInGroup(groupUuid: String?, accountIds: List<Long>) =
            record("reorderAccountsInGroup(${groupUuid ?: "null"}, ${accountIds.joinToString(", ")})")

        override fun markBookingRecurring(
            bookingId: Long,
            interval: RecurrenceInterval,
            customDates: List<String>,
        ) = notWired()
    }

    private fun group(
        uuid: String,
        name: String,
        parent: String? = null,
        depth: Int = 0,
        color: String = "",
        include: Boolean = true,
        accounts: List<String> = emptyList(),
    ) = UserGroup(
        uuid = uuid,
        name = name,
        sfSymbol = "folder",
        colorHex = color,
        includeInTotal = include,
        inTotal = include,
        parentUuid = parent,
        depth = depth,
        accountIds = accounts,
    )

    private fun snapshot(vararg groups: UserGroup) = VaultSnapshot(userGroups = groups.toList())

    @Test
    fun renamingToASiblingOffersMergeAndWritesNothing() {
        val vm = AppViewModel()
        val a = group("a", "Privat")
        val b = group("b", "Geschäft")
        val vault = RecordingVault()
        vm.adoptOwnVault(snapshot(a, b), vault)

        val offered = vm.renameUserGroup(a, "  geschäft ")

        assertSame("der gleichnamige Geschwisterpartner wird angeboten", b, offered)
        await(vm)
        assertEquals("ohne Merge nichts geschrieben", emptyList<String>(), vault.calls)
    }

    @Test
    fun renamingToANewNameUpdatesNameSymbolAndTotalInOneCall() {
        val vm = AppViewModel()
        val a = group("a", "Privat")
        val vault = RecordingVault()
        vm.adoptOwnVault(snapshot(a), vault)

        assertNull(vm.renameUserGroup(a, "  Privat & Familie "))
        await(vm)

        assertEquals(
            listOf("updateUserGroup(a, Privat & Familie, folder, true)"),
            vault.calls,
        )
        assertEquals("danach einmal neu lesen", 1, vault.reloads)
    }

    @Test
    fun creatingASubgroupMovesTheChosenAccountWithIt() {
        val vm = AppViewModel()
        val parent = group("a", "Privat")
        val vault = RecordingVault()
        vm.adoptOwnVault(snapshot(parent), vault)

        vm.createUserGroup("  Familie ", sfSymbol = "house", parentUuid = "a", movingAccountId = "7")
        await(vm)

        assertEquals(
            listOf(
                "createUserGroupIn(Familie, house, a)",
                "moveAccountToGroup(7, new-uuid, null)",
            ),
            vault.calls,
        )
    }

    @Test
    fun unchangedColorParentAndTotalWriteNothing() {
        val vm = AppViewModel()
        val a = group("a", "Privat", parent = "b", color = "#2563EB", include = false)
        val b = group("b", "Geschäft")
        val vault = RecordingVault()
        vm.adoptOwnVault(snapshot(a, b), vault)

        vm.updateUserGroup(a, name = a.name, sfSymbol = a.sfSymbol, includeInTotal = false)
        vm.setUserGroupColor(a, "#2563eb")
        vm.setUserGroupParent(a, "b")
        await(vm)

        assertEquals("keine echte Änderung, kein Schreibzugriff", emptyList<String>(), vault.calls)
    }

    @Test
    fun changedColorParentAndTotalReachTheCore() {
        val vm = AppViewModel()
        val a = group("a", "Privat")
        val b = group("b", "Geschäft")
        val vault = RecordingVault()
        vm.adoptOwnVault(snapshot(a, b), vault)

        vm.setUserGroupColor(a, "#2563EB")
        vm.setUserGroupParent(a, "b")
        vm.updateUserGroup(a, includeInTotal = false)
        await(vm)

        assertEquals(
            listOf(
                "setUserGroupColor(a, #2563EB)",
                "setUserGroupParent(a, b)",
                "updateUserGroup(a, Privat, folder, false)",
            ),
            vault.calls,
        )
    }

    @Test
    fun mergeDeleteAndReorderUseTheCore() {
        val vm = AppViewModel()
        val a = group("a", "Privat", accounts = listOf("2", "1"))
        val b = group("b", "Geschäft")
        val vault = RecordingVault()
        vm.adoptOwnVault(snapshot(a, b), vault)

        vm.mergeUserGroups(b, a)
        vm.deleteUserGroup(b)
        vm.reorderUserGroups(listOf("b", "a"))
        vm.reorderAccountsInGroup("a", listOf("1", "2"))
        await(vm)

        assertEquals(
            listOf(
                "mergeUserGroups(b, a)",
                "deleteUserGroup(b)",
                "reorderUserGroups(b, a)",
                "reorderAccountsInGroup(a, 1, 2)",
            ),
            vault.calls,
        )
    }

    @Test
    fun anUnchangedOrderWritesNothing() {
        val vm = AppViewModel()
        val a = group("a", "Privat", accounts = listOf("1", "2"))
        val b = group("b", "Geschäft")
        val vault = RecordingVault()
        vm.adoptOwnVault(snapshot(a, b), vault)

        vm.reorderUserGroups(listOf("a", "b"))
        vm.reorderAccountsInGroup("a", listOf("1", "2"))
        await(vm)

        assertEquals(emptyList<String>(), vault.calls)
        assertTrue("kein Fehler", vm.state.value.error == null)
    }

    private fun await(vm: AppViewModel, timeoutMs: Long = 5_000) {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (vm.lastWrite?.isCompleted != false) return
            Thread.sleep(10)
        }
        throw AssertionError("the write did not finish within $timeoutMs ms")
    }
}
