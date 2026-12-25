package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Test

class DemoReorderTest {

    @Test
    fun reorderTagsPreservesNewOrder() {
        val snap = VaultSnapshot(
            tags = listOf(Tag("1", "A"), Tag("2", "B"), Tag("3", "C")),
        )
        val next = snap.reorderTagsLocal(listOf("2", "1", "3"))
        assertEquals(listOf("2", "1", "3"), next.tags.map { it.id })
    }

    @Test
    fun reorderTagsLocalDeduplicatesIds() {
        val snap = VaultSnapshot(
            tags = listOf(Tag("1", "A"), Tag("2", "B"), Tag("3", "C")),
        )
        val next = snap.reorderTagsLocal(listOf("2", "1", "2", "3", "1"))
        assertEquals(listOf("2", "1", "3"), next.tags.map { it.id })
    }

    @Test
    fun reorderCategoriesPreservesDepthFirstSubtreeOrder() {
        val snap = VaultSnapshot(
            categories = listOf(
                Category("1", "RootA", parentId = null),
                Category("2", "ChildA1", parentId = "1"),
                Category("3", "ChildA2", parentId = "1"),
                Category("4", "RootB", parentId = null),
            ),
        )
        val swappedRoots = snap.reorderCategoriesLocal(null, listOf("4", "1"))
        assertEquals(listOf("4", "1", "2", "3"), swappedRoots.categories.map { it.id })

        val swappedChildren = snap.reorderCategoriesLocal("1", listOf("3", "2"))
        assertEquals(listOf("1", "3", "2", "4"), swappedChildren.categories.map { it.id })
    }

    @Test
    fun reorderUserGroupsKeepsUngroupedAtEndAndSubgroupsUnderParent() {
        val snap = VaultSnapshot(
            userGroups = listOf(
                UserGroup(uuid = "g1", name = "G1", parentUuid = null, depth = 0),
                UserGroup(uuid = "g1a", name = "G1a", parentUuid = "g1", depth = 1),
                UserGroup(uuid = "g1b", name = "G1b", parentUuid = "g1", depth = 1),
                UserGroup(uuid = "g2", name = "G2", parentUuid = null, depth = 0),
                UserGroup(uuid = "", name = "Ohne Gruppe", isUngrouped = true),
            ),
        )
        // Moving a subgroup ahead of its parent in the requested list must still keep it under its parent.
        val movedSubgroupUp = snap.reorderUserGroupsLocal(listOf("g1a", "g1", "g1b", "g2"))
        assertEquals(listOf("g1", "g1a", "g1b", "g2", ""), movedSubgroupUp.userGroups.map { it.uuid })

        // Reordering sibling subgroups keeps them under their parent in the new order.
        val swappedSubgroups = snap.reorderUserGroupsLocal(listOf("g1", "g1b", "g1a", "g2"))
        assertEquals(listOf("g1", "g1b", "g1a", "g2", ""), swappedSubgroups.userGroups.map { it.uuid })

        // Reordering root groups moves each root's subtree with it and keeps ungrouped last.
        val swappedRoots = snap.reorderUserGroupsLocal(listOf("g2", "g1", "g1a", "g1b"))
        assertEquals(listOf("g2", "g1", "g1a", "g1b", ""), swappedRoots.userGroups.map { it.uuid })
    }

    @Test
    fun reorderAndMoveAccountsInUserGroups() {
        val snap = VaultSnapshot(
            accounts = listOf(
                Account(id = "a1", groupId = "bank1", name = "K1", bankName = "B", iban = null, kind = AccountKind.Giro, balanceCents = 0, userGroupUuid = "g1"),
                Account(id = "a2", groupId = "bank1", name = "K2", bankName = "B", iban = null, kind = AccountKind.Giro, balanceCents = 0, userGroupUuid = "g1"),
            ),
            userGroups = listOf(
                UserGroup(uuid = "g1", name = "G1", accountIds = listOf("a1", "a2")),
                UserGroup(uuid = "g2", name = "G2", accountIds = emptyList()),
                UserGroup(uuid = "", name = "Ohne Gruppe", isUngrouped = true, accountIds = emptyList()),
            ),
        )
        val reordered = snap.reorderAccountsInGroupLocal("g1", listOf("a2", "a1"))
        assertEquals(listOf("a2", "a1"), reordered.userGroups.first().accountIds)
        // Snapshot account order stays bank-sort-order (matching core reorderAccountsInGroup).
        assertEquals(listOf("a1", "a2"), reordered.accounts.map { it.id })

        val moved = reordered.moveAccountToGroupLocal("a2", "g2")
        assertEquals(listOf("a1"), moved.userGroups[0].accountIds)
        assertEquals(listOf("a2"), moved.userGroups[1].accountIds)
        val movedA2 = moved.accounts.first { it.id == "a2" }
        assertEquals("g2", movedA2.userGroupUuid)
        assertEquals("bank1", movedA2.groupId)

        val ungrouped = moved.moveAccountToGroupLocal("a2", null)
        assertEquals(listOf("a1"), ungrouped.userGroups[0].accountIds)
        assertEquals(emptyList<String>(), ungrouped.userGroups[1].accountIds)
        assertEquals(listOf("a2"), ungrouped.userGroups[2].accountIds)
        val ungroupedA2 = ungrouped.accounts.first { it.id == "a2" }
        assertNull(ungroupedA2.userGroupUuid)
        assertEquals("bank1", ungroupedA2.groupId)
    }

    @Test
    fun reorderAccountsInGroupLocalIgnoresGhostDuplicateAndForeignIds() {
        val snap = VaultSnapshot(
            accounts = listOf(
                Account(id = "a1", groupId = "bank1", name = "K1", bankName = "B", iban = null, kind = AccountKind.Giro, balanceCents = 0, userGroupUuid = "g1"),
                Account(id = "a2", groupId = "bank1", name = "K2", bankName = "B", iban = null, kind = AccountKind.Giro, balanceCents = 0, userGroupUuid = "g1"),
                Account(id = "a3", groupId = "bank1", name = "K3", bankName = "B", iban = null, kind = AccountKind.Giro, balanceCents = 0, userGroupUuid = "g2"),
            ),
            userGroups = listOf(
                UserGroup(uuid = "g1", name = "G1", accountIds = listOf("a1", "a2")),
                UserGroup(uuid = "g2", name = "G2", accountIds = listOf("a3")),
                UserGroup(uuid = "", name = "Ohne Gruppe", isUngrouped = true, accountIds = emptyList()),
            ),
        )
        val next = snap.reorderAccountsInGroupLocal("g1", listOf("a2", "ghost", "a2", "a3"))
        assertEquals(listOf("a2", "a1"), next.userGroups.first().accountIds)
        assertEquals(listOf("a3"), next.userGroups[1].accountIds)
    }

    @Test
    fun reorderAccountsInGroupLocalMaterializesUngroupedRowForDefaultDemoSnapshot() {
        // DemoData.build() liefert Konten ohne userGroups; die UI zeigt „Ohne Gruppe“ synthetisch.
        val snap = VaultSnapshot(
            accounts = listOf(
                Account(id = "a_spk", groupId = "g_spk", name = "Sparkasse", bankName = "Girokonto", iban = null, kind = AccountKind.Giro, balanceCents = 0),
                Account(id = "a_ing", groupId = "g_ing", name = "ING", bankName = "Extra-Konto", iban = null, kind = AccountKind.Savings, balanceCents = 0),
            ),
        )
        val next = snap.reorderAccountsInGroupLocal(null, listOf("a_ing", "a_spk"))
        val ungrouped = next.userGroups.filter { it.isUngrouped }
        assertEquals(1, ungrouped.size)
        assertEquals(listOf("a_ing", "a_spk"), ungrouped.single().accountIds)
        // Die Bank-Kontenreihenfolge in `accounts` bleibt unverändert.
        assertEquals(listOf("a_spk", "a_ing"), next.accounts.map { it.id })
    }

    @Test
    fun moveAccountToGroupLocalIgnoresMissingAccountOrDestination() {
        val snap = VaultSnapshot(
            accounts = listOf(
                Account(id = "a1", groupId = "bank1", name = "K1", bankName = "B", iban = null, kind = AccountKind.Giro, balanceCents = 0, userGroupUuid = "g1"),
            ),
            userGroups = listOf(
                UserGroup(uuid = "g1", name = "G1", accountIds = listOf("a1")),
                UserGroup(uuid = "g2", name = "G2", accountIds = emptyList()),
            ),
        )
        assertSame(snap, snap.moveAccountToGroupLocal("ghost", "g2"))
        assertSame(snap, snap.moveAccountToGroupLocal("a1", "deleted"))
        assertSame(snap, snap.moveAccountToGroupLocal("a1", null))
    }
}
