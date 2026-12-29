package de.girocrab.app.ui.screens

import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.ConnectorKind
import de.girocrab.app.model.Scope
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Pull-to-refresh follows the header's scope-aware fetch eligibility (#3674 review). */
class PullToRefreshScopeGateTest {

    @Test
    fun manualOnlyAccountBlocksRefreshEvenWithAnotherBankConnection() {
        val accounts = listOf(
            account(id = "manual", groupId = "g", connector = ConnectorKind.Manual),
            account(id = "bank", groupId = "other", connector = ConnectorKind.FinTS),
        )
        assertFalse(scopeHasFetchableAccount(Scope.OneAccount("manual"), accounts, hasBankConnections = true))
        assertTrue(scopeHasFetchableAccount(Scope.OneAccount("bank"), accounts, hasBankConnections = true))
    }

    @Test
    fun manualOnlyGroupBlocksRefreshEvenWithAnotherBankConnection() {
        val accounts = listOf(
            account(id = "manual-1", groupId = "manual-group", connector = ConnectorKind.Manual),
            account(id = "offline", groupId = "manual-group", connector = null),
            account(id = "bank", groupId = "other-group", connector = ConnectorKind.FinTS),
        )
        assertFalse(scopeHasFetchableAccount(Scope.Group("manual-group"), accounts, hasBankConnections = true))
        assertTrue(scopeHasFetchableAccount(Scope.Group("other-group"), accounts, hasBankConnections = true))
    }

    @Test
    fun allScopeStillUsesBankConnections() {
        val accounts = listOf(account(id = "manual", groupId = "g", connector = ConnectorKind.Manual))
        assertFalse(scopeHasFetchableAccount(Scope.All, accounts, hasBankConnections = false))
        assertTrue(scopeHasFetchableAccount(Scope.All, accounts, hasBankConnections = true))
    }

    @Test
    fun refreshStillBlocksDemoSyncAndSave() {
        assertFalse(pullToRefreshAllowed(demoActive = true, fetchableInScope = true, syncBusy = false, saving = false))
        assertFalse(pullToRefreshAllowed(demoActive = false, fetchableInScope = true, syncBusy = true, saving = false))
        assertFalse(pullToRefreshAllowed(demoActive = false, fetchableInScope = true, syncBusy = false, saving = true))
        assertTrue(pullToRefreshAllowed(demoActive = false, fetchableInScope = true, syncBusy = false, saving = false))
    }

    private fun account(id: String, groupId: String, connector: ConnectorKind?) = Account(
        id = id,
        groupId = groupId,
        bankName = "Testbank",
        name = id,
        iban = null,
        kind = AccountKind.Giro,
        balanceCents = 0L,
        connector = connector,
    )
}
