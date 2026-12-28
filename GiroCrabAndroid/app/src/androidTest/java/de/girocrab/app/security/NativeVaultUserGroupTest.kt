package de.girocrab.app.security

import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import java.io.File
import java.security.SecureRandom
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith

/**
 * Block 4.3 gegen den echten Kern: Nutzergruppen anlegen, ändern, Konten zuordnen und sortieren,
 * danach schließen und neu öffnen. Die Brücke arbeitet per Reflection auf den generierten
 * Bindings; ein umbenannter Parameter oder eine falsche Signatur fällt hier auf, nicht erst in
 * der Oberfläche.
 */
@RunWith(AndroidJUnit4::class)
class NativeVaultUserGroupTest {

    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val dir = File(context.filesDir, "test-usergroups")
    private val opener = NativeVaultOpener()

    @Before
    fun clean() {
        dir.deleteRecursively()
        dir.mkdirs()
    }

    @After
    fun tearDown() {
        dir.deleteRecursively()
    }

    @Test
    fun userGroupsSurviveCloseAndReopen() {
        val path = File(dir, "groups.sqlcipher").path
        val key = randomKey()
        lateinit var top: String
        lateinit var other: String
        lateinit var sub: String
        var first = 0L
        var second = 0L

        val vault = handle(opener.open(path, key), "opener returned no handle (core not linked?)")
        try {
            top = vault.createUserGroupIn("Privat", "folder", null)
            other = vault.createUserGroupIn("Geschäft", "briefcase", null)
            sub = vault.createUserGroupIn("Familie", "house", top)
            assertTrue(top.isNotBlank())
            assertTrue(sub.isNotBlank())

            first = vault.createOfflineAccount("Giro", "CHECKING", "EUR", 100_000)
            second = vault.createOfflineAccount("Tagesgeld", "SAVINGS", "EUR", 250_000)
            vault.moveAccountToGroup(first, top, null)
            vault.moveAccountToGroup(second, top, null)

            vault.updateUserGroup(top, "Privat & Familie", "house", false)
            vault.setUserGroupColor(top, "#2563EB")
            vault.setUserGroupParent(sub, top)
            vault.reorderAccountsInGroup(top, listOf(second, first))

            val groups = vault.listUserGroups()
            val mapped = groups.first { it.uuid == top }
            assertEquals("Privat & Familie", mapped.name)
            assertEquals("house", mapped.sfSymbol)
            assertEquals("#2563EB", mapped.colorHex)
            assertFalse("eigener Schalter aus", mapped.includeInTotal)
            assertFalse("wirksam aus", mapped.inTotal)
            assertEquals(listOf(second.toString(), first.toString()), mapped.accountIds)
            val child = groups.first { it.uuid == sub }
            assertEquals(top, child.parentUuid)
            assertEquals(1, child.depth)
        } finally {
            vault.close()
        }

        // Reopening is the real proof: everything was persisted in the vault, not just in memory.
        val reopened = handle(opener.open(path, key), "reopening returned no handle")
        try {
            val groups = reopened.listUserGroups()
            val mapped = groups.first { it.uuid == top }
            assertEquals("Privat & Familie", mapped.name)
            assertEquals("house", mapped.sfSymbol)
            assertEquals("#2563EB", mapped.colorHex)
            assertFalse(mapped.includeInTotal)
            assertFalse(mapped.inTotal)
            assertEquals(listOf(second.toString(), first.toString()), mapped.accountIds)
            assertEquals(top, groups.first { it.uuid == sub }.parentUuid)
            assertEquals(1, groups.first { it.uuid == sub }.depth)
            assertNotNull("die zweite Gruppe bleibt erhalten", groups.firstOrNull { it.uuid == other })

            val snapshot = reopened.snapshot()
            assertEquals(groups.map { it.uuid }, snapshot.userGroups.map { it.uuid })
            assertEquals(top, snapshot.accounts.first { it.id == first.toString() }.userGroupUuid)
            assertEquals(top, snapshot.accounts.first { it.id == second.toString() }.userGroupUuid)
        } finally {
            reopened.close()
        }
    }

    @Test
    fun mergeAndDeleteKeepAccountsAndSubgroups() {
        val path = File(dir, "merge.sqlcipher").path
        val key = randomKey()
        val vault = handle(opener.open(path, key), "opener returned no handle")
        try {
            val from = vault.createUserGroupIn("Alt", "folder", null)
            val into = vault.createUserGroupIn("Neu", "folder", null)
            val child = vault.createUserGroupIn("Kind", "folder", null)
            val account = vault.createOfflineAccount("Konto", "CHECKING", "EUR", 5_000)

            vault.moveAccountToGroup(account, from, null)
            vault.mergeUserGroups(from, into)
            val afterMerge = vault.listUserGroups()
            assertNull("Quellgruppe ist weg", afterMerge.firstOrNull { it.uuid == from })
            val target = afterMerge.first { it.uuid == into }
            assertEquals(listOf(account.toString()), target.accountIds)

            // A top-level group's subgroup rises to the top level when the group is deleted.
            vault.setUserGroupParent(child, into)
            vault.deleteUserGroup(into)
            val afterDelete = vault.listUserGroups()
            assertNull(afterDelete.firstOrNull { it.uuid == into })
            val risen = afterDelete.first { it.uuid == child }
            assertNull("Untergruppe rückt auf die oberste Ebene", risen.parentUuid)
            assertEquals(0, risen.depth)
            val loose = afterDelete.firstOrNull { it.isUngrouped }
            assertNotNull("das Konto landet bei „Ohne Gruppe“", loose)
            assertTrue(loose!!.accountIds.contains(account.toString()))
        } finally {
            vault.close()
        }
    }

    private fun handle(vault: OwnVault?, message: String): OwnVault =
        vault ?: throw AssertionError(message)

    private fun randomKey(): ByteArray = ByteArray(NativeVaultOpener.MASTER_KEY_BYTES).also {
        SecureRandom().nextBytes(it)
    }
}
