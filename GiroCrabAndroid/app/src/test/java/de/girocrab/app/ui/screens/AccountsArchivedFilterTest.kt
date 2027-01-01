package de.girocrab.app.ui.screens

import de.girocrab.app.model.Account
import de.girocrab.app.model.AccountGroup
import de.girocrab.app.model.AccountKind
import de.girocrab.app.model.ConnectorKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import java.util.Locale
import org.junit.Test

class AccountsArchivedFilterTest {
    private val fintsGroup = AccountGroup(id = "g-fints", name = "Sparkasse", connector = ConnectorKind.FinTS)
    private val archivedOnlyGroup = AccountGroup(id = "g-old", name = "Alte Bank", connector = ConnectorKind.Comdirect)
    private val manualGroup = AccountGroup(id = "g-manual", name = "Bargeld", connector = ConnectorKind.Manual)
    private val importGroup = AccountGroup(id = "g-import", name = "Import", connector = ConnectorKind.Import)

    private fun account(
        id: String,
        groupId: String,
        balanceCents: Long = 10_000L,
        archived: Boolean = false,
        hidden: Boolean = false,
        currency: String = "EUR",
    ) = Account(
        id = id,
        groupId = groupId,
        bankName = "Bank",
        name = "Konto $id",
        iban = null,
        kind = AccountKind.Giro,
        balanceCents = balanceCents,
        currency = currency,
        archived = archived,
        hidden = hidden,
    )

    @Test
    fun hidesArchivedAccountsAndArchiveOnlyGroupsByDefault() {
        val active = account("a1", fintsGroup.id, balanceCents = 50_000L)
        val archivedInMixed = account("a2", fintsGroup.id, balanceCents = 25_000L, archived = true)
        val archivedAlone = account("a3", archivedOnlyGroup.id, balanceCents = 10_000L, archived = true)
        val archivedOrphan = account("a4", "unknown", balanceCents = 5_000L, archived = true)
        val hiddenArchived = account("a5", fintsGroup.id, balanceCents = 1_000L, archived = true, hidden = true)

        val result = partitionVisibleAccounts(
            accounts = listOf(active, archivedInMixed, archivedAlone, archivedOrphan, hiddenArchived),
            groups = listOf(fintsGroup, archivedOnlyGroup),
            showArchived = false,
        )

        assertEquals(3, result.archivedCount)
        assertEquals(listOf(fintsGroup.id), result.groups.map { it.first.id })
        assertEquals(listOf("a1"), result.groups.single().second.map { it.id })
        assertTrue(result.orphans.isEmpty())
    }

    @Test
    fun showsArchivedAccountsAndArchiveOnlyGroupsWhenToggledOn() {
        val active = account("a1", fintsGroup.id, balanceCents = 50_000L)
        val archivedInMixed = account("a2", fintsGroup.id, balanceCents = 25_000L, archived = true)
        val archivedAlone = account("a3", archivedOnlyGroup.id, balanceCents = 10_000L, archived = true)
        val archivedOrphan = account("a4", "unknown", balanceCents = 5_000L, archived = true)
        val hiddenArchived = account("a5", fintsGroup.id, balanceCents = 1_000L, archived = true, hidden = true)

        val result = partitionVisibleAccounts(
            accounts = listOf(active, archivedInMixed, archivedAlone, archivedOrphan, hiddenArchived),
            groups = listOf(fintsGroup, archivedOnlyGroup),
            showArchived = true,
        )

        assertEquals(3, result.archivedCount)
        assertEquals(listOf(fintsGroup.id, archivedOnlyGroup.id), result.groups.map { it.first.id })
        assertEquals(listOf("a1", "a2"), result.groups[0].second.map { it.id })
        assertEquals(listOf("a3"), result.groups[1].second.map { it.id })
        assertEquals(listOf("a4"), result.orphans.map { it.id })
    }

    @Test
    fun groupBalanceCentsExcludesArchivedAccounts() {
        val accounts = listOf(
            account("a1", fintsGroup.id, balanceCents = 100_000L, archived = false),
            account("a2", fintsGroup.id, balanceCents = -20_000L, archived = false),
            account("a3", fintsGroup.id, balanceCents = 500_000L, archived = true),
        )
        assertEquals(80_000L, groupBalanceCents(accounts))
        assertEquals(0L, groupBalanceCents(listOf(account("a4", archivedOnlyGroup.id, balanceCents = 99_900L, archived = true))))
    }

    @Test
    fun groupBalanceCurrencyIsNullWhenActiveAccountsMixCurrencies() {
        val mixed = listOf(
            account("a1", fintsGroup.id, currency = "EUR"),
            account("a2", fintsGroup.id, currency = "USD"),
            account("a3", fintsGroup.id, currency = "KRW", archived = true),
        )
        assertEquals(null, groupBalanceCurrency(mixed))
        assertEquals("EUR", groupBalanceCurrency(mixed.take(1)))
        assertEquals("USD", groupBalanceCurrency(listOf(
            account("a1", fintsGroup.id, currency = "USD"),
            account("a3", fintsGroup.id, currency = "KRW", archived = true),
        )))
        assertEquals(null, groupBalanceCurrency(listOf(account("a4", archivedOnlyGroup.id, archived = true))))
    }

    @Test
    fun groupBalanceCurrencyNormalizesBlankLegacyCurrencyToEur() {
        val blankAndEur = listOf(
            account("a1", fintsGroup.id, currency = ""),
            account("a2", fintsGroup.id, currency = "EUR"),
        )
        assertEquals("EUR", groupBalanceCurrency(blankAndEur))
        assertEquals("EUR", groupBalanceCurrency(listOf(account("a3", fintsGroup.id, currency = "  "))))
        assertEquals(null, groupBalanceCurrency(blankAndEur + account("a4", fintsGroup.id, currency = "USD")))
    }

    @Test
    fun groupBalanceCurrencyNormalizesCaseAndSurroundingWhitespace() {
        val legacyAndEur = listOf(
            account("a1", fintsGroup.id, currency = "eur"),
            account("a2", fintsGroup.id, currency = " EUR "),
            account("a3", fintsGroup.id, currency = "EUR"),
        )
        assertEquals("EUR", groupBalanceCurrency(legacyAndEur))
        assertEquals("USD", groupBalanceCurrency(listOf(account("a4", fintsGroup.id, currency = " usd "))))
        assertEquals(null, groupBalanceCurrency(legacyAndEur + account("a5", fintsGroup.id, currency = "USD")))
    }

    @Test
    fun groupBalanceCurrencyNormalizesCaseWithRootLocale() {
        val previous = Locale.getDefault()
        try {
            Locale.setDefault(Locale.forLanguageTag("tr-TR"))
            assertEquals("INR", groupBalanceCurrency(listOf(account("a1", fintsGroup.id, currency = " inr "))))
        } finally {
            Locale.setDefault(previous)
        }
    }

    @Test
    fun canSyncAccountReturnsFalseForArchivedAndNonSyncableGroups() {
        val active = account("a1", fintsGroup.id, archived = false)
        val archived = account("a2", fintsGroup.id, archived = true)

        assertTrue(canSyncAccount(active, fintsGroup))
        assertFalse(canSyncAccount(archived, fintsGroup))
        assertFalse(canSyncAccount(active, null))
        assertFalse(canSyncAccount(active, manualGroup))
        assertFalse(canSyncAccount(active, importGroup))
    }
}
