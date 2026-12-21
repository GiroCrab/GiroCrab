package de.girocrab.app.model

/**
 * Local in-memory reorder/move fallbacks for Demo mode (where there is no `OwnVault` core handle).
 * In `Own` vault mode, `writeThrough` ignores `local` and reads back the core's authoritative order.
 */
internal fun VaultSnapshot.reorderTagsLocal(ids: List<String>): VaultSnapshot {
    val byId = tags.associateBy { it.id }
    val ordered = ids.mapNotNull { byId[it] }
    val seen = ordered.mapTo(HashSet()) { it.id }
    val rest = tags.filterNot { it.id in seen }
    return copy(tags = ordered + rest)
}

internal fun VaultSnapshot.reorderCategoriesLocal(parentId: String?, ids: List<String>): VaultSnapshot {
    val byId = categories.associateBy { it.id }
    val reorderedSiblings = ids.mapNotNull { byId[it] }.iterator()
    val updated = categories.map { c ->
        if (c.parentId == parentId && reorderedSiblings.hasNext()) reorderedSiblings.next() else c
    }
    return copy(categories = updated)
}

internal fun VaultSnapshot.reorderUserGroupsLocal(uuids: List<String>): VaultSnapshot {
    val byUuid = userGroups.filterNot { it.isUngrouped }.associateBy { it.uuid }
    val ungrouped = userGroups.filter { it.isUngrouped }
    val ordered = uuids.mapNotNull { byUuid[it] }
    val seen = ordered.mapTo(HashSet()) { it.uuid }
    val rest = userGroups.filterNot { it.isUngrouped || it.uuid in seen }
    return copy(userGroups = ordered + rest + ungrouped)
}

internal fun VaultSnapshot.reorderAccountsInGroupLocal(groupUuid: String?, accountIds: List<String>): VaultSnapshot {
    val target = groupUuid?.takeIf { it.isNotEmpty() }
    val updatedGroups = userGroups.map { g ->
        val matches = if (target == null) g.isUngrouped else g.uuid == target
        if (matches) g.copy(accountIds = accountIds) else g
    }
    val byId = accounts.associateBy { it.id }
    val reorderedIter = accountIds.mapNotNull { byId[it] }.iterator()
    val inTarget = accountIds.toSet()
    val updatedAccounts = accounts.map { a ->
        if (a.id in inTarget && reorderedIter.hasNext()) reorderedIter.next() else a
    }
    return copy(userGroups = updatedGroups, accounts = updatedAccounts)
}

internal fun VaultSnapshot.moveAccountToGroupLocal(accountId: String, groupUuid: String?): VaultSnapshot {
    val target = groupUuid?.takeIf { it.isNotEmpty() }
    val updatedGroups = userGroups.map { g ->
        val without = g.accountIds.filterNot { it == accountId }
        val isDest = if (target == null) g.isUngrouped else g.uuid == target
        g.copy(accountIds = if (isDest) without + accountId else without)
    }
    val updatedAccounts = accounts.map { a ->
        if (a.id == accountId) a.copy(groupId = target ?: "") else a
    }
    return copy(userGroups = updatedGroups, accounts = updatedAccounts)
}
