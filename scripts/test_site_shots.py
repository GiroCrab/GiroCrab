"""Tests for scripts/site_shots.py: python3 -m unittest scripts/test_site_shots.py"""
import os
import struct
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import site_shots as ss  # noqa: E402

HEAD = "\t".join(ss.COLUMNS)


def png(path, w, h):
    """A file the checks of ui-shots.py accept as a PNG of w x h pixels."""
    data = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR" + struct.pack(">II", w, h) + b"\x00" * 6000 + b"IEND\xaeB`\x82"
    Path(path).write_bytes(data)


class Table(unittest.TestCase):
    def table(self, *rows):
        d = tempfile.mkdtemp()
        p = os.path.join(d, "t.tsv")
        Path(p).write_text("# Kommentar\n" + "\n".join((HEAD,) + rows) + "\n", encoding="utf-8")
        return p

    def test_real_table_loads(self):
        rows = ss.load()
        self.assertTrue(any(r["platform"] == "macos" for r in rows))
        self.assertEqual(len({r["file"] for r in rows}), len(rows))
        routes = [(r["platform"], tuple(r["launch"]), r["mode"], r["window"]) for r in rows]
        self.assertEqual(len(set(routes)), len(routes), "zwei Bilder zeigten dasselbe")

    def test_launch_is_split_and_dash_is_empty(self):
        rows = ss.load(self.table("a.png\tmacos\tdark\t100x50\t--view alle\t-", "b.png\tiphone\tlight\t-\t-\t552"))
        self.assertEqual(rows[0]["launch"], ["--view", "alle"])
        self.assertEqual(rows[1]["launch"], [])

    def test_rejects_bad_rows(self):
        for row in ("../x.png\tmacos\tlight\t-\t-\t-", "a.png\tandroid\tlight\t-\t-\t-",
                    "a.png\tmacos\tlight\t-\t--screenshot /tmp/x\t-", "a.png\tmacos\tlight\t-"):
            with self.assertRaises(SystemExit, msg=row):
                ss.load(self.table(row))


class Apply(unittest.TestCase):
    def test_copies_and_updates_site_sizes(self):
        with tempfile.TemporaryDirectory() as d:
            out, repo, site = (Path(d) / n for n in ("out", "repo", "site"))
            for p in (out, repo / "docs/screenshots", site / "img/screenshots"):
                p.mkdir(parents=True)
            png(out / "overview.png", 2200, 1227)
            png(out / "ios-transactions.png", 552, 1200)
            (site / "img/screenshots/overview.png").write_bytes(b"old")  # ios-transactions.png: README only
            (site / "index.html").write_text(
                '<img class="shot-light" src="img/screenshots/overview.png" alt="x" width="2200" height="1314">'
                '<img src="img/screenshots/other.png" width="1" height="2">', encoding="utf-8")
            (site / "presse.html").write_text(
                '<a href="/img/screenshots/overview.png" download>Hellmodus (2200 × 1314)</a>', encoding="utf-8")
            rows = [{"file": "overview.png"}, {"file": "ios-transactions.png"}, {"file": "loan-progress.png"}]
            self.assertEqual(ss.apply(rows, out, repo, site), ["overview.png", "ios-transactions.png"])
            self.assertEqual((repo / "docs/screenshots/overview.png").read_bytes(), (out / "overview.png").read_bytes())
            self.assertTrue((repo / "docs/screenshots/ios-transactions.png").exists())
            self.assertFalse((site / "img/screenshots/ios-transactions.png").exists())
            index = (site / "index.html").read_text(encoding="utf-8")
            self.assertIn('src="img/screenshots/overview.png" alt="x" width="2200" height="1227"', index)
            self.assertIn('other.png" width="1" height="2"', index)
            self.assertIn("Hellmodus (2200 × 1227)", (site / "presse.html").read_text(encoding="utf-8"))

    def test_compare_page_marks_missing_shots(self):
        with tempfile.TemporaryDirectory() as d:
            rows = [{"file": "a.png"}, {"file": "b.png"}]
            ss.write_compare(rows, d, [rows[0]])
            page = Path(d, "index.html").read_text(encoding="utf-8")
            self.assertIn('<img src="a.png"', page)
            self.assertIn("nicht neu aufgenommen", page)


if __name__ == "__main__":
    unittest.main()
