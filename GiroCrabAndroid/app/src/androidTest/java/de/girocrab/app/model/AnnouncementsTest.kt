package de.girocrab.app.model

import androidx.test.ext.junit.runners.AndroidJUnit4
import java.time.LocalDate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Block 4.8: docs/announcements.md — parser, applicability and localisation of the signed feed. */
@RunWith(AndroidJUnit4::class)
class AnnouncementsTest {

    private val json = """
        {
          "schema": 1,
          "sequence": 7,
          "announcements": [
            {
              "id": "first",
              "severity": "important",
              "from": "2026-11-15",
              "until": "2027-01-31",
              "distribution": ["android", "ios"],
              "minVersion": "0.8.0",
              "maxVersion": "0.9.99",
              "title": { "de": "Titel", "en": "Title" },
              "summary": { "de": "Kurz", "en": "Short" },
              "body": { "de": "Lang", "en": "Long" },
              "link": "https://github.com/GiroCrab/GiroCrab/discussions/1"
            },
            {
              "id": "ios-only",
              "distribution": ["ios"],
              "title": { "de": "Nur Apple" }
            },
            {
              "id": "bad-link",
              "title": { "en": "Bad link" },
              "link": "javascript:alert(1)"
            },
            {
              "id": "  ",
              "title": { "de": "Ohne Id" }
            },
            {
              "id": "no-title",
              "title": {}
            }
          ]
        }
    """.trimIndent().toByteArray()

    @Test
    fun parsesOnlyEntriesWithIdAndTitleAndDropsNonHttpsLinks() {
        val feed = parseAnnouncementFeed(json)!!
        assertEquals(7L, feed.sequence)
        assertEquals(listOf("first", "ios-only", "bad-link"), feed.entries.map { it.id })
        assertTrue(feed.entries[0].important)
        assertFalse(feed.entries[1].important)
        assertEquals("first", feed.entries[0].id)
        assertEquals("https://github.com/GiroCrab/GiroCrab/discussions/1", feed.entries[0].link)
        assertNull("javascript: links are ignored", feed.entries[2].link)
    }

    @Test
    fun unknownSchemaIsRejected() {
        assertNull(parseAnnouncementFeed("""{"schema":2,"sequence":1,"announcements":[]}""".toByteArray()))
        assertNull(parseAnnouncementFeed("""{"schema":"1","sequence":1,"announcements":[]}""".toByteArray()))
        assertNull(parseAnnouncementFeed("""{"schema":1.9,"sequence":1,"announcements":[]}""".toByteArray()))
        assertNull(parseAnnouncementFeed("kein json".toByteArray()))
    }

    @Test
    fun explicitNullIdAndLocalizedTextsAreNotTreatedAsLiteralNull() {
        val feed = parseAnnouncementFeed(
            """
            {
              "schema": 1,
              "sequence": 1,
              "announcements": [
                {
                  "id": null,
                  "title": { "de": "Titel" }
                },
                {
                  "id": "null-text",
                  "title": { "de": null, "en": null },
                  "summary": { "de": null },
                  "distribution": [null, "android"],
                  "link": null
                },
                {
                  "id": "valid",
                  "title": { "de": null, "en": "Real title" },
                  "distribution": [null, "android"],
                  "link": null
                }
              ]
            }
            """.trimIndent().toByteArray(),
        )!!
        assertEquals(listOf("valid"), feed.entries.map { it.id })
        assertEquals(mapOf("en" to "Real title"), feed.entries[0].titles)
        assertEquals(emptyMap<String, String>(), feed.entries[0].summaries)
        assertEquals(listOf("android"), feed.entries[0].distributions)
        assertNull(feed.entries[0].link)
    }

    @Test
    fun missingOrNonNumericSequenceIsRejected() {
        assertNull(parseAnnouncementFeed("""{"schema":1,"announcements":[]}""".toByteArray()))
        assertNull(parseAnnouncementFeed("""{"schema":1,"sequence":null,"announcements":[]}""".toByteArray()))
        assertNull(parseAnnouncementFeed("""{"schema":1,"sequence":"7","announcements":[]}""".toByteArray()))
        assertNull(parseAnnouncementFeed("""{"schema":1,"sequence":"seven","announcements":[]}""".toByteArray()))
        assertNull(parseAnnouncementFeed("""{"schema":1,"sequence":-1,"announcements":[]}""".toByteArray()))
        assertNull(parseAnnouncementFeed("""{"schema":1,"sequence":1.5,"announcements":[]}""".toByteArray()))
        assertEquals(0L, parseAnnouncementFeed("""{"schema":1,"sequence":0,"announcements":[]}""".toByteArray())!!.sequence)
    }

    @Test
    fun applicabilityChecksDatesDistributionAndVersionsInclusively() {
        val feed = parseAnnouncementFeed(json)!!
        val day = LocalDate.parse("2026-12-23")
        val android = applicableAnnouncements(feed, day, "0.8.5", "android")
        assertEquals(listOf("first", "bad-link"), android.map { it.id })

        assertTrue("until is inclusive", applicableAnnouncements(feed, LocalDate.parse("2027-01-31"), "0.8.5", "android")
            .any { it.id == "first" })
        assertFalse("after until it expires", applicableAnnouncements(feed, LocalDate.parse("2027-02-01"), "0.8.5", "android")
            .any { it.id == "first" })
        assertFalse("before from it is hidden", applicableAnnouncements(feed, LocalDate.parse("2026-11-14"), "0.8.5", "android")
            .any { it.id == "first" })
        assertFalse("other distribution is hidden", applicableAnnouncements(feed, day, "0.8.5", "windows")
            .any { it.id == "first" })
        assertFalse("too old version is hidden", applicableAnnouncements(feed, day, "0.7.9", "android")
            .any { it.id == "first" })
        assertFalse("too new version is hidden", applicableAnnouncements(feed, day, "0.10.0", "android")
            .any { it.id == "first" })
        assertTrue("maxVersion is inclusive", applicableAnnouncements(feed, day, "0.9.99", "android")
            .any { it.id == "first" })
        assertFalse("blank version fails closed for version-bound entries",
            applicableAnnouncements(feed, day, "", "android").any { it.id == "first" })
        assertEquals(listOf("bad-link"), applicableAnnouncements(feed, day, "", "android").map { it.id })
    }

    @Test
    fun localizationFallsBackFromLanguageToEnglishToAnyValue() {
        val entry = parseAnnouncementFeed(json)!!.entries.first()
        assertEquals("Titel", entry.localized(entry.titles, "de"))
        assertEquals("Title", entry.localized(entry.titles, "fr"))
        assertEquals("Nur Apple", parseAnnouncementFeed(json)!!.entries[1].localized(
            parseAnnouncementFeed(json)!!.entries[1].titles, "en",
        ))
        val a = entry.toAnnouncement("en", LocalDate.parse("2026-12-23"))
        assertEquals("Title", a.title)
        assertEquals("Long", a.body)
        assertEquals("Short", a.summary)
        assertEquals("https://github.com/GiroCrab/GiroCrab/discussions/1", a.url)
        assertEquals(LocalDate.parse("2026-11-15"), a.date)
    }

    @Test
    fun versionsCompareNumericallyNotLexically() {
        assertTrue(compareVersions("0.10.0", "0.9.99") > 0)
        assertTrue(compareVersions("0.8.5", "0.8.5") == 0)
        assertTrue(compareVersions("v0.8.5", "0.8.4") > 0)
        assertTrue(compareVersions("1.0", "1.0.0") == 0)
    }
}
