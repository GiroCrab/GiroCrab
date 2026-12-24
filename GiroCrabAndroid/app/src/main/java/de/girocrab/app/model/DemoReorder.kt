package de.girocrab.app.model

/**
 * Local in-memory reorder/move fallbacks for Demo mode (where there is no `OwnVault` core handle).
 * In `Own` vault mode, `writeThrough` ignores `local` and reads back the core's authoritative order.
 */
internal fun VaultSnapshot.reorderTagsLocal(ids: List<String>): VaultSnapshot {
    val byId = tags.associateBy { it.id }
    val ordered = ids.distinct().mapNotNull { byId[it] }
    val seen = ordered.mapTo(HashSet()) { it.id }
    val rest = tags.filterNot { it.id in seen }
    return copy(tags = ordered + rest)
}

internal fun VaultSnapshot.reorderCategoriesLocal(parentId: String?, ids: List<String>): VaultSnapshot {
    val childrenByParent = categories.groupBy { it.parentId }.toMutableMap()
    val siblings = childrenByParent[parentId].orEmpty()
    val byId = siblings.associateBy { it.id }
    val ordered = ids.mapNotNull { byId[it] }
    val seen = ordered.mapTo(HashSet()) { it.id }
    val rest = siblings.filterNot { it.id in seen }
    childrenByParent[parentId] = ordered + rest

    val result = ArrayList<Category>(categories.size)
    val visited = HashSet<String>(categories.size)
    fun visit(node: Category) {
        if (!visited.add(node.id)) return
        result.add(node)
        childrenByParent[node.id]?.forEach(::visit)
    }
    childrenByParent[null]?.forEach(::visit)
    for (c in categories) {
        if (c.id !in visited) visit(c)
    }
    return copy(categories = result)
}

internal fun VaultSnapshot.reorderUserGroupsLocal(uuids: List<String>): VaultSnapshot {
    val named = userGroups.filterNot { it.isUngrouped }
    val ungrouped = userGroups.filter { it.isUngrouped }
    val byUuid = named.associateBy { it.uuid }
    val ordered = uuids.mapNotNull { byUuid[it] }
    val seen = ordered.mapTo(HashSet()) { it.uuid }
    val flat = ordered + named.filterNot { it.uuid in seen }

    val validUuids = flat.mapTo(HashSet()) { it.uuid }
    val childrenByParent = LinkedHashMap<String?, MutableList<UserGroup>>()
    for (g in flat) {
        val effectiveParent = g.parentUuid?.takeIf { it in validUuids }
        childrenByParent.getOrPut(effectiveParent) { mutableListOf() }.add(g)
    }

    val result = ArrayList<UserGroup>(userGroups.size)
    val visited = HashSet<String>(named.size)
    fun visit(group: UserGroup) {
        if (!visited.add(group.uuid)) return
        result.add(group)
        childrenByParent[group.uuid]?.forEach(::visit)
    }
    childrenByParent[null]?.forEach(::visit)
    for (g in flat) {
        if (g.uuid !in visited) visit(g)
    }
    result.addAll(ungrouped)
    return copy(userGroups = result)
}

internal fun VaultSnapshot.reorderAccountsInGroupLocal(groupUuid: String?, accountIds: List<String>): VaultSnapshot {
    val target = groupUuid?.takeIf { it.isNotEmpty() }
    val validIds = accounts.mapTo(HashSet()) { it.id }
    // Demo-Daten enthalten keine `userGroups`: die Oberfläche zeigt „Ohne Gruppe“ synthetisch
    // aus den Konten. Für eine Reihenfolge ohne Gruppen-UUID diese Zeile vor dem Sortieren
    // materialisieren, sonst bleibt die Aktion unwirksam. Die Bank-Kontenreihenfolge bleibt
    // unverändert.
    val groups = if (target == null && userGroups.none { it.isUngrouped }) {
        val named = userGroups.mapTo(HashSet()) { it.uuid }
        val ungroupedIds = accounts.filter { it.userGroupUuid == null || it.userGroupUuid !in named }.map { it.id }
        userGroups + UserGroup(
            uuid = "",
            name = "Ohne Gruppe",
            sfSymbol = "tray",
            sortOrder = Int.MAX_VALUE,
            isUngrouped = true,
            accountIds = ungroupedIds,
        )
    } else userGroups
    val updatedGroups = groups.map { g ->
        val matches = if (target == null) g.isUngrouped else g.uuid == target
        if (matches) {
            val current = g.accountIds.filter { it in validIds }.distinct()
            val requested = accountIds.distinct().filter { it in current.toSet() }
            g.copy(accountIds = requested + current.filterNot { it in requested.toSet() })
        } else g
    }
    return copy(userGroups = updatedGroups)
}

internal fun VaultSnapshot.moveAccountToGroupLocal(accountId: String, groupUuid: String?): VaultSnapshot {
    val target = groupUuid?.takeIf { it.isNotEmpty() }
    if (accounts.none { it.id == accountId }) return this
    val destExists = if (target == null) userGroups.any { it.isUngrouped } else userGroups.any { it.uuid == target }
    if (!destExists) return this
    val updatedGroups = userGroups.map { g ->
        val without = g.accountIds.filterNot { it == accountId }
        val isDest = if (target == null) g.isUngrouped else g.uuid == target
        g.copy(accountIds = if (isDest) without + accountId else without)
    }
    val updatedAccounts = accounts.map { a ->
        if (a.id == accountId) a.copy(userGroupUuid = target) else a
    }
    return copy(userGroups = updatedGroups, accounts = updatedAccounts)
}
