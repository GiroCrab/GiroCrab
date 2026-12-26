import unittest
from unittest.mock import patch
from pathlib import Path
from tempfile import TemporaryDirectory
from contextlib import redirect_stdout
from io import StringIO

from scripts import privacy_labels as lint


class PrivacyLabels(unittest.TestCase):
    def test_swift(self):
        text = '''
        // .sensitive(.labels)
        let example = """
        .sensitive(.labels)
        """
        Text("Category").sensitive(
           .labels)
        Text("Tag").sensitive(.tagNames)
        Text("Combined").sensitive([.personal, .labels])
        '''
        self.assertEqual(lint.hits(text, lint.SWIFT), [6])

    def test_qml(self):
        text = '''
        Sensitive { labels: trueProperty }
        Sensitive { tagName: true }
        /* Sensitive { labels: true } */
        Sensitive { when: active; labels: true }
        Sensitive {
          labels: true
        }
        Other { labels: true }
        '''
        self.assertEqual(lint.hits(text, lint.QML), [5, 6])

    def test_baseline(self):
        with TemporaryDirectory() as d, redirect_stdout(StringIO()):
            root = Path(d)
            table = root / "limits.tsv"
            rel = "GiroCrabLinux/qml/View.qml"
            view = root / rel
            view.parent.mkdir(parents=True)
            with patch.object(lint, "ROOT", root), patch.object(lint, "BASELINE", table):
                table.write_text("")
                view.write_text("Sensitive { labels: true }")
                self.assertTrue(lint.check())
                table.write_text(f"1\t{rel}\n")
                self.assertFalse(lint.check())
                view.write_text("Sensitive { tagName: true }")
                self.assertTrue(lint.check())
                view.unlink()
                self.assertTrue(lint.check())
