package de.girocrab.app.model

import org.junit.Assert.assertEquals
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
    fun reorderCategoriesOnlySwapsMatchingParentSiblings() {
        val snap = VaultSnapshot(
            categories = listOf(
                Category("1", "RootA", parentId = null),
                Category("2", "ChildA1", parentId = "1"),
                Category("3", "ChildA2", parentId = "1"),
                Category("4", "RootB", parentId = null),
            ),
        )
        val swappedRoots = snap.reorderCategoriesLocal(null, listOf("4", "1"))
        assertEquals(listOf("4", "2", "3", "1"), swappedRoots.categories.map { it.id })

        val swappedChildren = snap.reorderCategoriesLocal("1", listOf("3", "2"))
        assertEquals(listOf("1", "3", "2", "4"), swappedChildren.categories.map { it.id })
    }

    @Test
    fun reorderUserGroupsKeepsUngroupedAtEnd() {
        val snap = VaultSnapshot(
            userGroups = listOf(
                UserGroup(uuid = "g1", name = "G1"),
                UserGroup(uuid = "g2", name = "G2"),
                UserGroup(uuid = "", name = "Ohne Gruppe", isUngrouped = true),
            ),
        )
        val next = snap.reorderUserGroupsLocal(listOf("g2", "g1"))
        assertEquals(listOf("g2", "g1", ""), next.userGroups.map { it.uuid })
    }

    @Test
    fun reorderAndMoveAccountsInUserGroups() {
        val snap = VaultSnapshot(
            accounts = listOf(
                Account(id = "a1", groupId = "g1", name = "K1", bankName = "B", iban = null, kind = AccountKind.Giro, balanceCents = 0),
                Account(id = "a2", groupId = "g1", name = "K2", bankName = "B", iban = null, kind = AccountKind.Giro, balanceCents = 0),
            ),
            userGroups = listOf(
                UserGroup(uuid = "g1", name = "G1", accountIds = listOf("a1", "a2")),
                UserGroup(uuid = "g2", name = "G2", accountIds = emptyList()),
            ),
        )
        val reordered = snap.reorderAccountsInGroupLocal("g1", listOf("a2", "a1"))
        assertEquals(listOf("a2", "a1"), reordered.userGroups.first().accountIds)
        assertEquals(listOf("a2", "a1"), reordered.accounts.map { it.id })

        val moved = reordered.moveAccountToGroupLocal("a2", "g2")
        assertEquals(listOf("a1"), moved.userGroups[0].accountIds)
        assertEquals(listOf("a2"), moved.userGroups[1].accountIds)
        assertEquals("g2", moved.accounts.first { it.id == "a2" }.groupId)
    }
}
