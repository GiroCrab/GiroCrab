package de.girocrab.app.ui.screens

import de.girocrab.app.model.UserGroup
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/**
 * #3669: Gruppen bewegen sich relativ zu ihren Geschwistern (gleicher `parentUuid`), nicht zu
 * flachen Nachbarn; Unterbäume wandern als Block und an den Grenzen passiert nichts.
 */
class AccountGroupsMovementTest {

    private fun group(
        uuid: String,
        parentUuid: String? = null,
        depth: Int = 0,
    ) = UserGroup(uuid = uuid, name = uuid, parentUuid = parentUuid, depth = depth)

    @Test
    fun movingRootUpSwapsWithSiblingSubtreeNotFlatNeighbour() {
        val a = group("A")
        val child = group("a", parentUuid = "A", depth = 1)
        val b = group("B")
        val named = listOf(a, child, b)

        // Flacher Tausch wäre [A, B, a]; der Kern baut daraus wieder [A, a, B].
        assertEquals(listOf("B", "A", "a"), movedGroupOrder(named, b, up = true))
        // Rückwärts: A samt Untergruppe unter B.
        assertEquals(listOf("B", "A", "a"), movedGroupOrder(named, a, up = false))
    }

    @Test
    fun nestedSubtreesMoveAsBlocks() {
        val a = group("A")
        val a1 = group("a", parentUuid = "A", depth = 1)
        val a2 = group("a1", parentUuid = "a", depth = 2)
        val b = group("B")
        val b1 = group("b", parentUuid = "B", depth = 1)
        val named = listOf(a, a1, a2, b, b1)

        assertEquals(listOf("B", "b", "A", "a", "a1"), movedGroupOrder(named, b, up = true))
        assertEquals(listOf("B", "b", "A", "a", "a1"), movedGroupOrder(named, a, up = false))
    }

    @Test
    fun boundariesAndChildMovesRespectSiblings() {
        val a = group("A")
        val a1 = group("a1", parentUuid = "A", depth = 1)
        val a2 = group("a2", parentUuid = "A", depth = 1)
        val b = group("B")
        val named = listOf(a, a1, a2, b)

        assertNull("erste Wurzel hat keinen Vorgänger", movedGroupOrder(named, a, up = true))
        assertNull("letzte Wurzel hat keinen Nachfolger", movedGroupOrder(named, b, up = false))
        assertNull("einzelnes Kind hat keine Geschwister", movedGroupOrder(named, a1, up = true))
        assertEquals(listOf("A", "a2", "a1", "B"), movedGroupOrder(named, a1, up = false))
        assertEquals(listOf("A", "a2", "a1", "B"), movedGroupOrder(named, a2, up = true))
    }
}
