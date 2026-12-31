package de.girocrab.app.model

import java.text.Normalizer
import java.util.Locale

/** Deterministic reading of the search field, mirroring iOS NaturalSearch without the model. */
data class SearchIntent(
    val keyword: String,
    val categoryId: String?,
)

object SearchQueryParser {
    private val fillerWords = setOf(
        "zeige", "zeig", "mir", "alle", "sämtliche", "saemtliche",
        "buchungen", "buchung", "umsätze", "umsaetze", "umsatz",
        "zahlungen", "zahlung", "transaktionen", "transaktion",
        "ausgaben", "einnahmen", "von", "bei", "fuer", "für", "mit", "nach", "suche",
        "show", "me", "all", "transactions", "transaction", "payments", "bookings",
        "find", "search", "for", "from",
    )

    private val strongBookingSuffixes = listOf(
        "transaktionen", "transaktion", "bestellungen", "bestellung",
        "zahlungen", "zahlung", "buchungen", "buchung", "umsaetze", "umsatz",
    ).sortedByDescending { it.length }

    private val weakBookingSuffixes = listOf(
        "rechnungen", "rechnung", "einnahmen", "einnahme", "gebuehren", "gebuehr",
        "beitraege", "beitrag", "ausgaben", "ausgabe", "kosten", "raten", "rate", "abos", "abo",
    ).sortedByDescending { it.length }

    private val fugenEndings = listOf("ungs", "heits", "keits", "schafts", "ions", "taets")

    private val structuredWords = setOf(
        "heute", "gestern", "vorgestern", "letzten", "letzte", "letzter", "letztes", "vorigen", "vorige",
        "diesen", "diese", "dieser", "dieses", "seit", "bis", "zwischen", "über", "ueber", "unter", "ab",
        "mehr", "weniger", "als", "euro", "eur", "€",
        "tag", "tage", "tagen", "woche", "wochen", "monat", "monate", "monaten", "monats",
        "quartal", "jahr", "jahre", "jahren", "jahres",
        "januar", "februar", "märz", "maerz", "april", "mai", "juni", "juli", "august",
        "september", "oktober", "november", "dezember",
        "today", "yesterday", "last", "this", "since", "until", "between", "over", "under", "above", "below",
        "more", "less", "than", "day", "days", "week", "weeks", "month", "months", "year", "years", "quarter",
        "january", "february", "march", "may", "june", "july", "october", "december",
    )

    private val dateWords = setOf(
        "heute", "gestern", "vorgestern", "morgen", "woche", "wochen", "monat", "monate", "monaten", "monats",
        "jahr", "jahre", "jahren", "jahres", "quartal", "letzte", "letzten", "letzter", "letztes",
        "vorige", "vorigen", "vorjahr", "vormonat", "diese", "diesen", "dieser", "dieses", "seit", "zwischen",
        "wochenende", "tag", "tage", "tagen",
        "januar", "jan", "februar", "feb", "märz", "maerz", "mär", "mrz", "april", "apr", "mai", "juni", "jun",
        "juli", "jul", "august", "aug", "september", "sep", "sept", "oktober", "okt", "november", "nov",
        "dezember", "dez",
        "today", "yesterday", "week", "weeks", "month", "months", "year", "years", "quarter", "last", "since",
        "this", "until", "between", "day", "days",
        "january", "february", "march", "may", "june", "july", "october", "december",
    )

    fun analyze(query: String, categories: List<Category>): SearchIntent {
        categoryOnly(query, categories)?.let { return SearchIntent(keyword = "", categoryId = it.id) }
        if (looksNatural(query)) {
            keywordOnly(query, categories)?.let { return SearchIntent(keyword = it, categoryId = null) }
        }
        return SearchIntent(keyword = literalSearchTerm(query), categoryId = null)
    }

    fun looksNatural(query: String): Boolean {
        val words = tokens(query)
        if (words.size >= 3) return true
        return words.size == 2 && words.any { it.lowercase(Locale.ROOT) in fillerWords }
    }

    fun literalSearchTerm(text: String): String {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return text
        return trimmed.split(Regex("\\s+")).joinToString(" ") { word ->
            val split = splitBookingCompound(word)
            if (split != null && split.second) split.first else stemPlural(word)
        }
    }

    fun keywordOnly(query: String, categories: List<Category>): String? {
        val words = tokens(query)
        val kept = words.filter { it.lowercase(Locale.ROOT) !in fillerWords }
        if (kept.isEmpty() || kept.size >= words.size) return null
        for (word in kept) {
            val lower = word.lowercase(Locale.ROOT)
            if (lower in structuredWords) return null
            if (word.any { it.isDigit() } || word.contains('€')) return null
            if (categories.any { sameWord(it.name, word) || namesCategoryWord(word, it.name) }) return null
        }
        return literalSearchTerm(kept.joinToString(" "))
    }

    fun categoryOnly(query: String, categories: List<Category>): Category? {
        // Exact full names win before filler removal: categories such as "Einnahmen" or
        // "Ausgaben Auto" / "Auto" must resolve deterministically.
        categories.firstOrNull { phraseKey(it.name) == phraseKey(query) }?.let { return it }
        val words = tokens(query).filter { it.lowercase(Locale.ROOT) !in fillerWords }
        if (words.isEmpty()) return null
        val phrase = phraseFillerless(query)
        categories.firstOrNull {
            phraseFillerless(it.name) == phrase || phraseKey(it.name) == phraseKey(query)
        }?.let { return it }
        if (words.size > 2) return null
        val ids = mutableSetOf<String>()
        for (word in words) {
            val lower = word.lowercase(Locale.ROOT)
            if (lower in structuredWords || word.any { it.isDigit() }) return null
            val category = matchCategory(word, categories) ?: return null
            if (!wordMatchesCategory(word, category.name)) return null
            ids.add(category.id)
        }
        if (ids.size != 1) return null
        return categories.firstOrNull { it.id == ids.first() }
    }

    fun wordForms(word: String): List<String> {
        val forms = mutableListOf(word)
        val lower = word.lowercase(Locale.ROOT)
        if (word.length >= 6 && word.all { it.isLetter() }) {
            if (lower.endsWith("en")) {
                forms.add(word.dropLast(1))
                forms.add(word.dropLast(2))
            } else if (lower.endsWith("e") || lower.endsWith("s")) {
                forms.add(word.dropLast(1))
            }
        }
        return forms
    }

    fun stemPlural(word: String): String = wordForms(word).last()

    fun sameWord(a: String, b: String): Boolean {
        val bForms = wordForms(fold(b))
        return wordForms(fold(a)).any { it in bForms }
    }

    fun stemWords(phrase: String): String =
        phrase.split(Regex("\\s+")).filter { it.isNotEmpty() }.joinToString(" ") { stemPlural(it) }

    fun stripFillerWords(raw: String, dropDateWords: Boolean = false): String =
        tokens(raw).filter { word ->
            val lower = word.lowercase(Locale.ROOT)
            if (lower in fillerWords) return@filter false
            !(dropDateWords && (lower in dateWords || isYear(lower)))
        }.joinToString(" ") { word ->
            val split = splitBookingCompound(word)
            if (split != null && split.second) split.first else stemPlural(word)
        }

    private fun isYear(word: String): Boolean =
        word.length == 4 && (word.startsWith("19") || word.startsWith("20")) && word.all { it.isDigit() }

    fun splitBookingCompound(word: String): Pair<String, Boolean>? {
        val w = fold(word)
        for ((list, strong) in listOf(strongBookingSuffixes to true, weakBookingSuffixes to false)) {
            for (suffix in list) {
                if (!w.endsWith(suffix) || w == suffix) continue
                var stem = w.dropLast(suffix.length)
                if (fugenEndings.any { stem.endsWith(it) }) stem = stem.dropLast(1)
                if (stem.length < 3 || !stem.all { it.isLetter() }) continue
                return stem to strong
            }
        }
        return null
    }

    private fun fold(value: String): String {
        val lower = value.lowercase(Locale.ROOT)
            .replace("ä", "ae")
            .replace("ö", "oe")
            .replace("ü", "ue")
            .replace("ß", "ss")
        return Normalizer.normalize(lower, Normalizer.Form.NFD)
            .replace(Regex("\\p{M}+"), "")
    }

    private fun categoryForms(name: String): Set<String> {
        val n = fold(name)
        val forms = mutableSetOf(n)
        forms.addAll(wordForms(n))
        for (ending in listOf("en", "n", "e", "s")) {
            if (n.endsWith(ending) && n.length - ending.length >= 4) {
                forms.add(n.dropLast(ending.length))
            }
        }
        return forms
    }

    private fun queryForms(word: String): Set<String> {
        val w = fold(word)
        val forms = mutableSetOf(w)
        forms.addAll(wordForms(w))
        splitBookingCompound(w)?.let { (stem, _) ->
            forms.addAll(wordForms(stem))
            forms.add(stem)
        }
        return forms
    }

    private fun categoryNameWords(name: String): List<String> =
        fold(name).split(Regex("[^\\p{L}\\p{N}]+"))
            .filter { it.length >= 3 && it !in fillerWords }

    fun namesCategoryWord(word: String, categoryName: String): Boolean {
        val nameWords = categoryNameWords(categoryName)
        if (nameWords.any { sameWord(word, it) }) return true
        val split = splitBookingCompound(word)
        if (split != null && split.second) {
            return nameWords.any { sameWord(split.first, it) || split.first in categoryForms(it) }
        }
        return false
    }

    fun wordMatchesCategory(word: String, category: String): Boolean {
        if (namesCategoryWord(word, category)) return true
        val q = queryForms(word)
        val c = categoryForms(category)
        if (q.any { it in c }) return true
        val name = fold(category)
        return q.any { it.length >= 4 && name.startsWith(it) && name.length - it.length <= 2 }
    }

    private fun wordLevelCategory(word: String, categories: List<Category>): String? {
        val hits = categories.filter { namesCategoryWord(word, it.name) }
        if (hits.size == 1) return hits.first().id
        val leading = hits.filter { hit ->
            val first = categoryNameWords(hit.name).firstOrNull() ?: return@filter false
            sameWord(word, first)
        }
        return if (leading.size == 1) leading.first().id else null
    }

    fun matchCategory(name: String, categories: List<Category>): Category? {
        val q = name.trim()
        if (q.isEmpty()) return null
        val forms = wordForms(q).map { fold(it) }
        for (form in forms) {
            categories.firstOrNull { fold(it.name) == form }?.let { return it }
        }
        wordLevelCategory(q, categories)?.let { id -> categories.firstOrNull { it.id == id }?.let { return it } }
        val named = categories.filter { wordMatchesCategory(q, it.name) }
        if (named.size == 1) return named.first()
        for (form in forms) {
            val partial = categories.filter { fold(it.name).contains(form) }
            if (partial.size == 1) return partial.first()
            if (partial.size > 1) return null
        }
        return null
    }


    /**
     * Each whitespace-separated query word must occur in the searchable text. Words of at
     * least four letters also match field words within one or two Damerau-Levenshtein edits
     * (tolerating typos and swapped letters); numbers and IBANs stay exact.
     */
    fun matches(query: String, fields: List<String>): Boolean {
        val queryWords = tokens(query).map { fold(it) }.filter { it.isNotEmpty() }
        if (queryWords.isEmpty()) return true
        val text = fold(fields.joinToString(" "))
        val words = text.split(Regex("[^\\p{L}\\p{N}]+")).filter { it.isNotEmpty() }
            .flatMap { word -> listOf(word) + listOfNotNull(splitBookingCompound(word)?.first) }
        return queryWords.all { token ->
            if (text.contains(token)) return@all true
            if (token.length < 4 || token.any { it.isDigit() }) return@all false
            val allowed = if (token.length <= 5) 1 else 2
            words.any { word ->
                kotlin.math.abs(word.length - token.length) <= allowed &&
                    damerauLevenshtein(token, word) <= allowed
            }
        }
    }

    /** Unrestricted Damerau-Levenshtein distance, so a transposition may overlap an insertion. */
    private fun damerauLevenshtein(a: String, b: String): Int {
        val maxDistance = a.length + b.length
        val d = Array(a.length + 2) { IntArray(b.length + 2) }
        val lastRow = mutableMapOf<Char, Int>()
        d[0][0] = maxDistance
        for (i in 0..a.length) {
            d[i + 1][0] = maxDistance
            d[i + 1][1] = i
        }
        for (j in 0..b.length) {
            d[0][j + 1] = maxDistance
            d[1][j + 1] = j
        }
        for (i in 1..a.length) {
            var lastMatchColumn = 0
            for (j in 1..b.length) {
                val i1 = lastRow[b[j - 1]] ?: 0
                val j1 = lastMatchColumn
                var cost = 1
                if (a[i - 1] == b[j - 1]) {
                    cost = 0
                    lastMatchColumn = j
                }
                d[i + 1][j + 1] = minOf(
                    d[i][j] + cost,
                    d[i + 1][j] + 1,
                    d[i][j + 1] + 1,
                    d[i1][j1] + (i - i1 - 1) + 1 + (j - j1 - 1),
                )
            }
            lastRow[a[i - 1]] = i
        }
        return d[a.length + 1][b.length + 1]
    }

    private fun phraseKey(value: String): String =
        fold(value).replace(Regex("[^\\p{L}\\p{N}]+"), " ").trim()

    private fun phraseFillerless(value: String): String =
        tokens(value).filter { it.lowercase(Locale.ROOT) !in fillerWords }.joinToString(" ").let(::phraseKey)

    private fun tokens(raw: String): List<String> =
        raw.split(Regex("[\\s,;:]+")).map { it.trim { c -> c.isWhitespace() || c in ".\"!?'„“”‚‘’»«" } }
            .filter { it.isNotEmpty() }
}
