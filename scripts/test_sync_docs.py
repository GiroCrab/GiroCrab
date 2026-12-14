"""Tests for scripts/sync_docs.py: python3 -m unittest scripts/test_sync_docs.py"""
import os
import re
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import sync_docs as sd  # noqa: E402
from unittest import mock


CATALOG = '''
pub const BANK_MATRIX: &[MatrixEntry] = &[
    MatrixEntry {
        name: "Volksbank X",
        kind: Some(ConnectorKind::A),
        interface: Interface::Fints,
        official: Some(true),
        capabilities: &[Capability::Transactions, Capability::Balances, Capability::Securities, Capability::SecurityTransactions, Capability::Transfers],
        status: Status::Verified,
        issues: &[],
    },
    MatrixEntry {
        name: "ING",
        kind: None,
        interface: Interface::Fints,
        official: Some(true),
        capabilities: &[Capability::Transactions],
        status: Status::TestingWanted,
        issues: &[313],
    },
    MatrixEntry {
        name: "Amazon Bestellungen",
        kind: Some(ConnectorKind::C),
        interface: Interface::WebPortal,
        official: Some(false),
        capabilities: &[Capability::Transactions],
        status: Status::Limited,
        issues: &[1, 2],
    },
];
'''
BLK = f"{sd.START}old{sd.END}"
CONSORSBANK_ENTRY = '''    MatrixEntry {
        name: "%s",
        kind: None,
        interface: Interface::Fints,
        official: Some(true),
        capabilities: &[Capability::Documents],
        status: Status::Verified,
        issues: &[],
    },
'''
# CATALOG plus the two rows the Consorsbank page covers.
CATALOG_LINKED = CATALOG.rstrip()[:-2] + (CONSORSBANK_ENTRY % "Consorsbank (Online-Archiv, inoffiziell)")
CATALOG_LINKED += CONSORSBANK_ENTRY % "Consorsbank" + "];\n"


class SyncDocs(unittest.TestCase):
    def test_parse_matrix(self):
        m = sd.parse_matrix(CATALOG)
        self.assertEqual([e["name"] for e in m], ["Volksbank X", "ING", "Amazon Bestellungen"])
        self.assertEqual(m[0]["capabilities"], ["Transactions", "Balances", "Securities", "SecurityTransactions", "Transfers"])
        self.assertEqual((m[1]["status"], m[1]["issues"]), ("TestingWanted", [313]))
        self.assertEqual(m[2]["issues"], [1, 2])
        self.assertEqual([e["kind"] for e in m], ["A", None, "C"])

    def test_official_and_connector_note(self):
        m = sd.parse_matrix(CATALOG)
        self.assertEqual([e["official"] for e in m], [True, True, False])
        note = sd.connector_note("X", False, [])
        self.assertIn("Schnittstelle: inoffiziell", note)
        self.assertIn("Interface: unofficial", note)
        self.assertIn("Interface: to be confirmed", sd.connector_note("X", None, []))
        doc = sd.replace_connector_note("# T\n\nbody\n", note)
        self.assertEqual(doc, sd.replace_connector_note(doc, note))  # idempotent
        self.assertTrue(doc.startswith("# T\n\n" + sd.NOTE_START))

    def test_capabilities_in_connector_note(self):
        note = sd.connector_note("X", None, ["Transactions", "Balances", "Documents"])
        self.assertIn("> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot – · Depot-Aktivitäten – · "
                      "Überweisung – · Dauerauftrag – · PDF/Postfach ✓\n"
                      "> Features: Transactions ✓ · Balances ✓ · Securities – · Securities activity – · "
                      "Transfers – · Standing orders – · PDF/post box ✓\n", note)
        # A row lists all seven capability columns, whatever it supports.
        self.assertEqual(sd.capability_line("de", []).count(" · "), len(sd.CAPS) - 1)
        self.assertEqual(sd.capability_line("en", sd.CAPS).count("✓"), len(sd.CAPS))

    def test_parse_matrix_rejects_unknown_values(self):
        with self.assertRaises(SystemExit):
            sd.parse_matrix(CATALOG.replace("Status::Verified", "Status::Bogus"))

    def test_matrix_markdown(self):
        m = sd.parse_matrix(CATALOG)
        de = sd.matrix_text("de", m, 2010)
        self.assertIn("| Volksbank X | FinTS 3.0 | ✓ | ✓ | ✓ | ✓ | ✓ | – | – | ✅ Verifiziert |", de)
        self.assertIn("🧪 Test gesucht [#313](https://github.com/GiroCrab/GiroCrab/issues/313)", de)
        self.assertIn("Depot-Aktivitäten", de)
        # a bank with positions only has no depot activities
        self.assertNotIn("| ING | FinTS 3.0 | ✓ | – | ✓ | ✓ |", de)
        self.assertIn("2.010 Institute", de)
        en = sd.matrix_text("en", m, 2010)
        self.assertIn("| Amazon orders | Browser portal (unofficial) |", en)
        self.assertIn("⚠️ Limited [#1](", en)
        self.assertIn("2,010 institutions", en)
        self.assertEqual(de.count("\n|"), len(m) + 1)  # header + separator + rows

    def test_matrix_html_is_inert(self):
        m = sd.parse_matrix(CATALOG.replace("Volksbank X", "A <b>&</b>"))
        with mock.patch.dict(sd.DOC_BY_ROW, {"A <b>&</b>": "x-connector.md"}):  # the linked name is escaped too
            out = sd.matrix_text("de", m, 1, "html")
        self.assertIn('<a href="https://github.com/GiroCrab/GiroCrab/blob/main/docs/x-connector.md">'
                      "A &lt;b&gt;&amp;&lt;/b&gt;</a>", out)
        self.assertIn('<a href="https://github.com/GiroCrab/GiroCrab/issues/313">#313</a>', out)
        for banned in ("<script", " style=", " onclick=", "javascript:"):
            self.assertNotIn(banned, out)

    def test_matrix_html_escapes_unlinked_bank_names(self):
        m = sd.parse_matrix(CATALOG.replace("Volksbank X", "A <b>&</b>"))
        out = sd.matrix_text("de", m, 1, "html")
        self.assertIn("<td>A &lt;b&gt;&amp;&lt;/b&gt;</td>", out)
        self.assertNotIn("A <b>&</b>", out)

    def test_matrix_sorts_bank_centrically_with_generic_rows_first(self):
        matrix = sd.parse_matrix(CATALOG)
        generic = dict(matrix[0], name="FinTS-Bank (BLZ + URL)")
        extra = dict(matrix[0], name="alpha Bank")
        matrix = [matrix[0], matrix[2], matrix[1], extra, generic]
        original_order = [e["name"] for e in matrix]
        for fmt in ("md", "html"):
            for lang in ("de", "en"):
                out = sd.matrix_text(lang, matrix, 1, fmt)
                names = [
                    sd.NAMES[lang]["FinTS-Bank (BLZ + URL)"],
                    "alpha Bank",
                    sd.NAMES[lang].get("Amazon Bestellungen", "Amazon Bestellungen"),
                    "ING",
                    "Volksbank X",
                ]
                offsets = [out.index(name) for name in names]
                self.assertEqual(offsets, sorted(offsets))
        self.assertEqual([e["name"] for e in matrix], original_order)

    def test_interfaces_languages_match(self):
        self.assertEqual(set(sd.INTERFACES["de"]), set(sd.INTERFACES["en"]))

    def test_matrix_links_rows_with_a_connector_page(self):
        m = sd.parse_matrix(CATALOG_LINKED)
        md, html = (sd.matrix_text("de", m, 1, fmt) for fmt in ("md", "html"))
        for row in ("Consorsbank", "Consorsbank (Online-Archiv, inoffiziell)"):
            self.assertIn(f"| [{row}](consorsbank-connector.md) | FinTS 3.0 |", md)
            self.assertIn(f'<a href="https://github.com/GiroCrab/GiroCrab/blob/main/docs/consorsbank-connector.md">'
                          f"{row}</a>", html)
        # rows without a page stay plain text
        self.assertIn("| Volksbank X | FinTS 3.0 |", md)
        self.assertIn("<td>Volksbank X</td>", html)
        self.assertNotIn("| [ING]", md)
        self.assertNotIn(">ING</a>", html)
        # every other column is unchanged
        self.assertIn("| [Consorsbank](consorsbank-connector.md) | FinTS 3.0 | "
                      "– | – | – | – | – | – | ✓ | ✅ Verifiziert |", md)
        for banned in ("<script", " style=", " onclick=", "javascript:"):
            self.assertNotIn(banned, html)

    def test_fints_count_ignores_comments(self):
        self.assertEqual(sd.fints_count("# c\n\n1\ta\tu\n2\tb\tu\n"), 2)

    def test_version_only_touches_known_patterns(self):
        t = "alt v0.6.1 · Apple Silicon (.dmg) · ✓ Version v0.6.1\nAktuelle Version: **v0.6.1**. Neu in v0.6.1 bleibt"
        out = sd.replace_version(t, "v0.7.0")
        self.assertEqual(out.count("v0.7.0"), 3)
        self.assertIn("Neu in v0.6.1 bleibt", out)

    def test_block_replace_idempotent(self):
        once, n = sd.replace_block(f"a {BLK} b", lambda m: "X")
        twice, _ = sd.replace_block(once, lambda m: "X")
        self.assertEqual((once, n), (twice, 1))

    def test_readme_end_to_end_idempotent(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "girocrab-core/src/connectors").mkdir(parents=True)
            (root / "girocrab-core/data").mkdir()
            (root / "docs/assets").mkdir(parents=True)
            (root / "girocrab-core/src/connectors/catalog.rs").write_text(CATALOG_LINKED, encoding="utf-8")
            (root / "girocrab-core/data/fints_directory.tsv").write_text("1\ta\tu\n", encoding="utf-8")
            (root / "docs/assets/download-macos.svg").write_text("v0.1.0 · Apple Silicon", encoding="utf-8")
            readme = root / "README.md"
            readme.write_text(f"{BLK}\n{BLK}\nAktuelle Version: **v0.1.0**", encoding="utf-8")
            sd.run_readme(root, "v0.2.0")
            first = readme.read_text(encoding="utf-8")
            sd.run_readme(root, "v0.2.0")
            self.assertEqual(first, readme.read_text(encoding="utf-8"))
            # README: overview per interface group, no capability columns
            self.assertIn("**FinTS 3.0:** [Consorsbank](docs/consorsbank-connector.md), "
                          "[Consorsbank (Online-Archiv, inoffiziell)](docs/consorsbank-connector.md), ING, Volksbank X\n\n"
                          "**Browser-Portal (inoffiziell):** Amazon Bestellungen\n\n", first)
            self.assertIn("**Browser portal (unofficial):** Amazon orders\n\n", first)
            self.assertIn("1 Institute im [FinTS-Verzeichnis](girocrab-core/data/fints_directory.tsv)", first)
            self.assertIn("1 institutions in the [FinTS directory](girocrab-core/data/fints_directory.tsv)", first)
            self.assertIn("[docs/connectors.md](docs/connectors.md)", first)
            self.assertNotIn("| Volksbank X |", first)
            # docs/connectors.md: the full matrix, links relative to docs/
            details = (root / sd.DETAILS_PATH).read_text(encoding="utf-8")
            self.assertTrue(details.startswith(sd.DETAILS_STATIC + sd.DETAILS_START), details[:200])
            self.assertIn("| [Consorsbank](consorsbank-connector.md) | FinTS 3.0 | – | – | – | – | – | – | ✓ | ✅ Verifiziert |", details)
            self.assertIn("| [Consorsbank (Online-Archiv, inoffiziell)](consorsbank-connector.md) |", details)
            self.assertIn("| Volksbank X | FinTS 3.0 |", details)
            self.assertIn("| Amazon orders | Browser portal (unofficial) |", details)
            self.assertNotIn("(docs/", details)
            self.assertTrue(details.rstrip().endswith(sd.DETAILS_END))
            sd.run_readme(root, "v0.2.0")
            self.assertEqual(first, readme.read_text(encoding="utf-8"))
            self.assertEqual(details, (root / sd.DETAILS_PATH).read_text(encoding="utf-8"))
            # Static text around the block is kept.
            path = root / sd.DETAILS_PATH
            path.write_text("intro\n\n" + details, encoding="utf-8")
            sd.run_readme(root, "v0.2.0")
            self.assertEqual(path.read_text(encoding="utf-8"), "intro\n\n" + details)
            for malformed in ("no block\n", sd.DETAILS_START, details + details, sd.DETAILS_START + details):
                with self.subTest(markers=(malformed.count(sd.DETAILS_START), malformed.count(sd.DETAILS_END))):
                    path.write_text(malformed, encoding="utf-8")
                    with self.assertRaisesRegex(SystemExit, "needs exactly 1 complete sync:connector-details block"):
                        sd.run_readme(root, "v0.3.0")
                    self.assertEqual(path.read_text(encoding="utf-8"), malformed)
                    self.assertEqual(readme.read_text(encoding="utf-8"), first)

    NEWS_README = (
        "### ✨ Neu in v0.2.0\n\n"
        "- 🧾 **Splits & mehr (#12, #13):** Teile <zählen> mit, siehe `#99` und *kursiv* (`#14`).\n"
        "- Ohne Titel (#15)\n"
        "- **Mehrzeilig:** erste Zeile\n  zweite Zeile\n\n"
        "### ✨ Neu in v0.1.0\n\n- **Alt:** alt\n"
    )

    def test_news_cards_from_readme_section(self):
        out = sd.news_html(self.NEWS_README, "v0.2.0")
        self.assertIn("<h2>Neu in v0.2.0</h2>", out)
        self.assertIn('<div class="card"><h3>🧾 Splits &amp; mehr</h3>'
                      "<p>Teile &lt;zählen&gt; mit, siehe <code>#99</code> und <em>kursiv</em>.</p></div>", out)
        self.assertIn('<div class="card"><p>Ohne Titel</p></div>', out)
        self.assertIn("<h3>Mehrzeilig</h3><p>erste Zeile zweite Zeile</p>", out)
        self.assertNotIn("Alt", out)
        self.assertIsNone(sd.news_html(self.NEWS_README, "v0.3.0"))

    def test_site_news_block_end_to_end_idempotent(self):
        with tempfile.TemporaryDirectory() as d:
            root, site = Path(d) / "repo", Path(d) / "site"
            (root / "girocrab-core/src/connectors").mkdir(parents=True)
            (root / "girocrab-core/data").mkdir()
            (site / "img").mkdir(parents=True)
            (root / "girocrab-core/src/connectors/catalog.rs").write_text(CATALOG_LINKED, encoding="utf-8")
            (root / "girocrab-core/data/fints_directory.tsv").write_text("1\ta\tu\n", encoding="utf-8")
            (root / "README.md").write_text(self.NEWS_README, encoding="utf-8")
            (site / "img/download-macos.svg").write_text("v0.1.0 · Apple Silicon", encoding="utf-8")
            index = site / "index.html"
            index.write_text(f"{sd.SITE_START}{sd.SITE_END}\n{sd.NEWS_START}<h2>Neu in v0.0.1</h2>{sd.NEWS_END}",
                             encoding="utf-8")
            sd.run_site(root, site, "v0.2.0")
            first = index.read_text(encoding="utf-8")
            self.assertIn('<a href="https://github.com/GiroCrab/GiroCrab/blob/main/docs/consorsbank-connector.md">'
                          "Consorsbank</a>", first)
            self.assertIn("<td>Volksbank X</td>", first)
            sd.run_site(root, site, "v0.2.0")
            self.assertEqual(first, index.read_text(encoding="utf-8"))
            self.assertIn("<h2>Neu in v0.2.0</h2>", first)
            self.assertNotIn("v0.0.1", first)
            # A version without README notes leaves the block as it is.
            sd.run_site(root, site, "v0.3.0")
            self.assertIn("<h2>Neu in v0.2.0</h2>", index.read_text(encoding="utf-8"))



ROOT = Path(__file__).resolve().parent.parent
FIX = "run: python3 scripts/sync_docs.py notes ."
FIX_README = "run: python3 scripts/sync_docs.py readme . --version <version of the README>"


class RealRepo(unittest.TestCase):
    """Checks docs/*-connector.md and CONNECTOR_DOCS against the real catalog.rs (#1875)."""

    def setUp(self):
        self.catalog = (ROOT / "girocrab-core/src/connectors/catalog.rs").read_text(encoding="utf-8")
        self.matrix = {e["name"]: e for e in sd.parse_matrix(self.catalog)}

    def test_generated_blocks_are_current(self):
        """README overview and docs/connectors.md equal what the generator produces from catalog.rs."""
        rows, n = sd.read_facts(ROOT)
        inner = lambda text: [m.group(1) for m in re.finditer(
            re.escape(sd.START) + r"(.*?)" + re.escape(sd.END), text, re.S)]
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        expected = [f"\n{sd.overview_text(lang, rows, n)}\n" for lang in ("de", "en")]
        # assertTrue, not assertEqual: keep the whole overview out of the failure message.
        self.assertTrue(inner(readme) == expected, "README.md: sync:connectors block stale; " + FIX_README)
        details = (ROOT / sd.DETAILS_PATH).read_text(encoding="utf-8")
        block = re.search(re.escape(sd.DETAILS_START) + r"(.*?)" + re.escape(sd.DETAILS_END), details, re.S)
        self.assertIsNotNone(block, f"{sd.DETAILS_PATH}: no sync:connector-details block")
        self.assertTrue(block.group(1) == f"\n{sd.details_text(rows, n)}\n",
                        f"{sd.DETAILS_PATH}: sync:connector-details block stale; " + FIX_README)

    def test_parse_matrix_reads_every_entry(self):
        # parse_matrix() silently drops entries whose fields it does not recognise, so count
        # independently of field order: every `MatrixEntry {` inside the BANK_MATRIX slice.
        block = re.search(r"BANK_MATRIX:\s*&\[MatrixEntry\]\s*=\s*&\[(.*?)\n\];", self.catalog, re.S)
        self.assertIsNotNone(block, "BANK_MATRIX not found in catalog.rs")
        n = len(re.findall(r"\bMatrixEntry\s*\{", block.group(1)))
        self.assertGreater(n, 0)
        self.assertEqual(len(self.matrix), n, "parse_matrix() misses BANK_MATRIX entries (field order changed?)")

    def test_every_connector_doc_is_listed(self):
        docs = {f.name[: -len("-connector.md")] for f in (ROOT / "docs").glob("*-connector.md")}
        self.assertEqual(sorted(docs - set(sd.CONNECTOR_DOCS)), [], "docs/<key>-connector.md missing in CONNECTOR_DOCS")
        self.assertEqual(sorted(set(sd.CONNECTOR_DOCS) - docs), [], "CONNECTOR_DOCS entry without docs/<key>-connector.md")

    def test_connector_docs_sorted(self):
        keys = list(sd.CONNECTOR_DOCS)
        self.assertEqual(keys, sorted(keys), "CONNECTOR_DOCS in sync_docs.py: keep the keys in alphabetical order")

    def test_extra_capability_rows_exist(self):
        for key, rows in sd.EXTRA_CAPABILITY_ROWS.items():
            self.assertIn(key, sd.CONNECTOR_DOCS)
            for row in rows:
                self.assertTrue(row in self.matrix, f"EXTRA_CAPABILITY_ROWS[{key!r}]: {row!r} not in BANK_MATRIX")

    def test_extra_doc_links_exist_in_matrix_and_on_disk(self):
        for entry, filename in sd.EXTRA_DOC_LINKS.items():
            with self.subTest(entry):
                self.assertIn(entry, self.matrix, f"EXTRA_DOC_LINKS[{entry!r}] not in BANK_MATRIX")
                self.assertTrue((ROOT / "docs" / filename).is_file(), f"EXTRA_DOC_LINKS target missing: docs/{filename}")

    def test_every_connector_doc_has_current_note(self):
        for key, (entry, shown) in sd.CONNECTOR_DOCS.items():
            with self.subTest(key):
                # assertTrue, not assertIn: keep the whole doc/matrix out of the failure message.
                self.assertTrue(entry in self.matrix, f"CONNECTOR_DOCS[{key!r}]: {entry!r} not parsed from BANK_MATRIX")
                text = (ROOT / f"docs/{key}-connector.md").read_text(encoding="utf-8")
                note = sd.connector_note(shown, self.matrix[entry]["official"],
                                         sd.doc_capabilities(key, self.matrix), key=key)
                self.assertTrue(note in text, f"docs/{key}-connector.md: notice missing or outdated; {FIX}")

    def test_pdf_notes_describe_separate_fetch_routes(self):
        for key, de, en in (
            ("amazon-visa", "Übersicht gilt für Enable Banking (PSD2). Das Kundenportal ruft PDF-Kontoauszüge ab.",
             "summary covers Enable Banking (PSD2). The customer portal fetches PDF statements."),
            ("equateplus", "PDFs lassen sich separat über **Dokumente laden …** abrufen.",
             "PDFs can be fetched on demand using **Load documents …**."),
        ):
            with self.subTest(key=key):
                entry, shown = sd.CONNECTOR_DOCS[key]
                caps = sd.doc_capabilities(key, self.matrix)
                note = sd.connector_note(shown, self.matrix[entry]["official"], caps, key=key)
                self.assertIn("PDF/Postfach –", note)
                self.assertIn("PDF/post box –", note)
                self.assertIn(de, note)
                self.assertIn(en, note)


if __name__ == "__main__":
    unittest.main()
