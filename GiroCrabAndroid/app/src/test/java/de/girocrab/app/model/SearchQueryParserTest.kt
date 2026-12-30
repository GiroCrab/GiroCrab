package de.girocrab.app.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SearchQueryParserTest {
    private fun cat(id: String, name: String) = Category(id = id, name = name)

    @Test fun germanPluralsAreStemmed() {
        assertEquals(listOf("mieten", "miete", "miet"), SearchQueryParser.wordForms("mieten"))
        assertEquals(listOf("kredite", "kredit"), SearchQueryParser.wordForms("kredite"))
        assertEquals("rechnung", SearchQueryParser.stemPlural("rechnungen"))
        assertEquals("abonnement", SearchQueryParser.stemPlural("abonnements"))
        assertEquals("amazon", SearchQueryParser.stemPlural("amazon"))
        assertEquals("kredit", SearchQueryParser.literalSearchTerm("kredite"))
        assertEquals("Miet", SearchQueryParser.literalSearchTerm("Mieten"))
        assertEquals("miete", SearchQueryParser.literalSearchTerm("miete"))
        assertEquals("kredit sparkass", SearchQueryParser.literalSearchTerm("kredite sparkasse"))
        assertEquals("miete 2024", SearchQueryParser.literalSearchTerm("miete 2024"))
    }

    @Test fun fillerWordsYieldTheKeyword() {
        val categories = listOf(cat("1", "Lebensmittel"), cat("2", "Freizeit"))
        assertEquals("amazon", SearchQueryParser.keywordOnly("zeige alle amazon", categories))
        assertEquals("amazon", SearchQueryParser.keywordOnly("alle amazon buchungen", categories))
        assertEquals("Amazon", SearchQueryParser.keywordOnly("Zeige mir alle Umsätze von Amazon!", categories))
        assertEquals("amazon", SearchQueryParser.keywordOnly("show all „amazon“ transactions", categories))
        assertEquals("kredit", SearchQueryParser.keywordOnly("zeige alle kredite", emptyList()))
        assertEquals("miet", SearchQueryParser.keywordOnly("zeige alle mieten", emptyList()))
    }

    @Test fun naturalPhraseNeedsThreeWordsOrAFiller() {
        assertFalse(SearchQueryParser.looksNatural("rewe"))
        assertFalse(SearchQueryParser.looksNatural("rewe berlin"))
        assertTrue(SearchQueryParser.looksNatural("Lebensmittel letzten Monat"))
        assertTrue(SearchQueryParser.looksNatural("zeige amazon"))
        assertTrue(SearchQueryParser.looksNatural("amazon Buchungen"))
    }

    @Test fun categoryNamesResolveDespitePluralAndLongerNames() {
        val demo = listOf(
            cat("1", "Kredite & Darlehen"),
            cat("2", "Darlehensraten"),
            cat("3", "Kreditkartenabrechnung"),
        )
        assertEquals("1", SearchQueryParser.matchCategory("kredite", demo)?.id)
        assertEquals("1", SearchQueryParser.matchCategory("kredit", demo)?.id)
        assertEquals("1", SearchQueryParser.matchCategory("darlehen", demo)?.id)
        assertTrue(SearchQueryParser.wordMatchesCategory("kredite", "Kredite & Darlehen"))
        assertFalse(SearchQueryParser.wordMatchesCategory("kredite", "Kreditkartenabrechnung"))
        assertEquals("Kredite & Darlehen", SearchQueryParser.categoryOnly("zeige alle kredite", demo)?.name)
        assertEquals("Kredite & Darlehen", SearchQueryParser.categoryOnly("kredite", demo)?.name)

        val rents = listOf(cat("1", "Miete"), cat("2", "Mieteinnahmen"))
        assertEquals("1", SearchQueryParser.matchCategory("mieten", rents)?.id)
        assertEquals("1", SearchQueryParser.categoryOnly("mieten", rents)?.id)
        assertNull(SearchQueryParser.matchCategory("reisen", rents))
    }

    @Test fun stripFillerReducesCompoundsAndDateWords() {
        assertEquals("amazon", SearchQueryParser.stripFillerWords("amazonbestellungen"))
        assertEquals("miet", SearchQueryParser.stripFillerWords("mietzahlungen november", dropDateWords = true))
        assertEquals("rewe", SearchQueryParser.stripFillerWords("rewe november 2026", dropDateWords = true))
        assertEquals("rewe november", SearchQueryParser.stripFillerWords("rewe november"))
    }

    @Test fun analyzeChoosesCategoryKeywordOrLiteral() {
        val cats = listOf(cat("1", "Miete"), cat("2", "Lebensmittel"))
        val category = SearchQueryParser.analyze("mieten", cats)
        assertEquals("", category.keyword)
        assertEquals("1", category.categoryId)

        val keyword = SearchQueryParser.analyze("zeige alle amazon", cats)
        assertEquals("amazon", keyword.keyword)
        assertNull(keyword.categoryId)

        val literal = SearchQueryParser.analyze("rewe berlin", cats)
        assertEquals("rewe berlin", literal.keyword)
        assertNull(literal.categoryId)
    }

    @Test fun fuzzyMatchingToleratesTyposAndTranspositions() {
        val fields = listOf("Amazon Marketplace", "REWE Markt Berlin", "Sparkasse Berlin")
        assertTrue(SearchQueryParser.matches("amzon", fields))
        assertTrue(SearchQueryParser.matches("amzaon", listOf("Amazon")))
        assertTrue(SearchQueryParser.matches("sparkasa", fields))
        assertTrue(SearchQueryParser.matches("rewe berlin", fields))
        assertTrue(SearchQueryParser.matches("amazon", fields))
    }

    @Test fun fuzzyMatchingNeedsAllWordsAndLeavesNumbersExact() {
        val fields = listOf("REWE Markt Berlin", "Amazon", "IBAN DE89370400440532013000")
        assertFalse(SearchQueryParser.matches("rewe miete", fields))
        assertFalse(SearchQueryParser.matches("rzw", listOf("REWE")))
        assertFalse(SearchQueryParser.matches("1235", fields))
        assertTrue(SearchQueryParser.matches("DE89370400440532013000", fields))
        assertTrue(SearchQueryParser.matches("amazon", listOf("Amazon")))
    }

    @Test fun fullCategoryNamesSurvivePunctuationAndTokenLimit() {
        val cats = listOf(cat("1", "Strom & Internet"), cat("2", "Kredite & Darlehen"), cat("3", "Wohnen & Miete"))
        assertEquals("1", SearchQueryParser.categoryOnly("Strom & Internet", cats)?.id)
        assertEquals("2", SearchQueryParser.categoryOnly("zeige alle Kredite & Darlehen", cats)?.id)
        assertEquals("3", SearchQueryParser.categoryOnly("Wohnen & Miete", cats)?.id)
        assertEquals("Strom & Internet", SearchQueryParser.analyze("Strom & Internet", cats).categoryId?.let { id -> cats.first { it.id == id }.name })
    }

    @Test fun literalPhraseStillMatchesInflectedBookingText() {
        assertTrue(SearchQueryParser.matches("Deutsche Bahn", listOf("Deutsche Bahn")))
        assertTrue(SearchQueryParser.matches("Deutsch Bahn", listOf("Deutsche Bahn")))
        assertTrue(SearchQueryParser.matches(SearchQueryParser.literalSearchTerm("Miete"), listOf("Mietzahlung")))
    }

    @Test fun categoriesWithFillerWordsResolveAsFullNames() {
        val cats = listOf(cat("1", "Kosten für Haus und Garten"), cat("2", "Miete"))
        assertEquals("1", SearchQueryParser.categoryOnly("Kosten für Haus und Garten", cats)?.id)
        assertEquals("1", SearchQueryParser.categoryOnly("zeige alle Kosten für Haus und Garten", cats)?.id)
    }

    @Test fun overlappingTranspositionAndInsertionCountsAsTwoEdits() {
        assertTrue(SearchQueryParser.matches("amzxaon", listOf("Amazon")))
    }

    @Test fun fillerRemovalStillUsesLiteralCompoundNormalization() {
        assertEquals("amazon", SearchQueryParser.analyze("amazonbestellungen", emptyList()).keyword)
        assertEquals("amazon", SearchQueryParser.analyze("zeige amazonbestellungen", emptyList()).keyword)
    }

    @Test fun exactCategoryNamesWinBeforeFillerRemovalAndOrder() {
        val income = listOf(cat("1", "Einnahmen"))
        assertEquals("1", SearchQueryParser.categoryOnly("Einnahmen", income)?.id)
        val overlapping = listOf(cat("1", "Ausgaben Auto"), cat("2", "Auto"))
        assertEquals("2", SearchQueryParser.categoryOnly("Auto", overlapping)?.id)
    }
}
