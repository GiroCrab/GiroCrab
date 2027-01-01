package de.girocrab.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class TabBackStackTest {

    @Test
    fun popFromBookingsWithEmptyHistoryExits() {
        assertNull(TabBackStack.pop(emptyList(), MainTab.Bookings))
    }

    @Test
    fun popFromPortfolioWithEmptyHistoryReturnsToAccounts() {
        val popped = TabBackStack.pop(emptyList(), MainTab.Portfolio)
        assertEquals(MainTab.Accounts to emptyList<MainTab>(), popped)
    }

    @Test
    fun popFromOtherTabWithEmptyHistoryReturnsToBookings() {
        for (tab in listOf(MainTab.Accounts, MainTab.Analytics, MainTab.Payments, MainTab.More)) {
            val popped = TabBackStack.pop(emptyList(), tab)
            assertEquals(MainTab.Bookings to emptyList<MainTab>(), popped)
        }
    }

    @Test
    fun pushAndPopWalksBackThroughVisitedTabs() {
        var history = emptyList<MainTab>()
        var current = MainTab.Bookings

        history = TabBackStack.push(history, from = current, to = MainTab.Accounts)
        current = MainTab.Accounts

        history = TabBackStack.push(history, from = current, to = MainTab.Portfolio)
        current = MainTab.Portfolio

        val firstPop = TabBackStack.pop(history, current)!!
        assertEquals(MainTab.Accounts, firstPop.first)
        assertEquals(listOf(MainTab.Bookings), firstPop.second)

        val secondPop = TabBackStack.pop(firstPop.second, firstPop.first)!!
        assertEquals(MainTab.Bookings, secondPop.first)
        assertEquals(emptyList<MainTab>(), secondPop.second)

        assertNull(TabBackStack.pop(secondPop.second, secondPop.first))
    }

    @Test
    fun pushToSameTabIsNoOp() {
        val history = listOf(MainTab.Bookings)
        assertEquals(history, TabBackStack.push(history, from = MainTab.Accounts, to = MainTab.Accounts))
    }

    @Test
    fun scopedBookingsBackPopReturnsToAccountsWithoutPushingBookingsBack() {
        // Bookings -> Accounts -> tap account -> Bookings (scoped)
        var history = emptyList<MainTab>()
        var current = MainTab.Bookings

        history = TabBackStack.push(history, from = current, to = MainTab.Accounts)
        current = MainTab.Accounts

        history = TabBackStack.push(history, from = current, to = MainTab.Bookings)
        current = MainTab.Bookings
        assertEquals(listOf(MainTab.Bookings, MainTab.Accounts), history)

        // Tapping the scoped back arrow pops via TabBackStack.pop instead of pushing Accounts.
        val arrowPop = TabBackStack.pop(history, current)!!
        assertEquals(MainTab.Accounts, arrowPop.first)
        assertEquals(listOf(MainTab.Bookings), arrowPop.second)

        // System Back from Accounts now returns to Bookings and then exits cleanly.
        val nextPop = TabBackStack.pop(arrowPop.second, arrowPop.first)!!
        assertEquals(MainTab.Bookings, nextPop.first)
        assertEquals(emptyList<MainTab>(), nextPop.second)
        assertNull(TabBackStack.pop(nextPop.second, nextPop.first))
    }

    @Test
    fun bookingsTabStateKeySeparatesVaultsAndTabs() {
        // Tab-Zustand im SaveableStateHolder: ein anderer Tresor darf den Zustand des
        // bisherigen Tresors nie wiederherstellen (CodeRabbit, Umsatzfilter).
        val vaultA = bookingsTabStateKey("vault-a", MainTab.Bookings)
        val vaultB = bookingsTabStateKey("vault-b", MainTab.Bookings)
        val paymentsA = bookingsTabStateKey("vault-a", MainTab.Payments)
        assert(vaultA != vaultB)
        assert(vaultA != paymentsA)
        assertEquals(vaultA, bookingsTabStateKey("vault-a", MainTab.Bookings))
        // Ohne Tresor-Identität (locked/demo) bleibt der Key stabil und null-sicher.
        assertEquals("tab-Bookings-none", bookingsTabStateKey(null, MainTab.Bookings))
    }
}
