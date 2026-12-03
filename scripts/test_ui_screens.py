import contextlib, importlib.util, io, json, os, tempfile, unittest

SPEC = importlib.util.spec_from_file_location("ui_screens", os.path.join(os.path.dirname(__file__), "ui-screens.py"))
ui = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(ui)

HEADER = "kind\tview\tsource\tlaunch\tplatforms\ttest\trank"


def with_table(text, fn):
    """Führt fn mit einer temporären Tabelle aus; liefert (Ergebnis, Ausgabe)."""
    with tempfile.NamedTemporaryFile("w", suffix=".tsv", delete=False, encoding="utf-8") as f:
        f.write(text)
    old, ui.TABLE, out = ui.TABLE, f.name, io.StringIO()
    try:
        with contextlib.redirect_stdout(out):
            result = fn()
    finally:
        ui.TABLE = old
        os.unlink(f.name)
    return result, out.getvalue()


class UiScreensTests(unittest.TestCase):
    def test_repository_table_lists_main_screens_per_platform(self):
        with open(ui.TABLE, encoding="utf-8") as f:
            text = f.read()
        _, out = with_table(text, lambda: ui.listing("macos", 1, True))
        rows = json.loads(out)
        self.assertIn("bookings", [r["view"] for r in rows])
        self.assertTrue(all("macos" in r["platforms"] and r["rank"] == 1 for r in rows))
        self.assertTrue(all(r["launch"] is None or r["launch"][0] == "--demo-seed" for r in rows))

    def test_list_filters_and_builds_launch_arguments(self):
        table = (HEADER + "\nmain\ta\tRootView.swift\t--view alle --select 'Muster Konto'\tios\t-\t1\n"
                 "settings\tb\tSettingsView.swift\t-\tmacos\tNavigationTests/testWealthOpens\t1\n")
        _, out = with_table(table, lambda: ui.listing("ios", 3, True))
        rows = json.loads(out)
        self.assertEqual(len(rows), 1)  # `b` gibt es nur auf macOS
        self.assertEqual((rows[0]["launch"], rows[0]["source_path"], rows[0]["test"], rows[0]["test_platforms"]),
                         (["--demo-seed", "--view", "alle", "--select", "Muster Konto"], "GiroCrabApp/Sources/GiroCrabUI/RootView.swift", None, []))
        _, out = with_table(table, lambda: ui.listing("macos", 3, True))
        self.assertEqual(json.loads(out)[0]["test_platforms"], ["ios", "ipados"])  # der Test läuft nur auf iPhone/iPad

    def test_text_output_shows_platforms_route_and_test(self):
        table = (HEADER + "\nmain\ta\tRootView.swift\t--select 'Muster Konto'\tmacos,ios\t-\t1\n"
                 "main\tsidebar\tSidebarView.swift\t-\tios,ipados\tNavigationTests/testSidebarOpens\t1\n")
        _, out = with_table(table, lambda: ui.listing(None, 3, False))
        lines = out.splitlines()
        self.assertIn("macos,ios", lines[0])
        self.assertIn("--select 'Muster Konto'", lines[0])
        self.assertIn("ios,ipados", lines[1])
        self.assertTrue(lines[1].endswith("-  [NavigationTests/testSidebarOpens auf ios,ipados]"), lines[1])
        self.assertEqual(lines[2], "2 Einträge")

    def test_a_broken_table_is_an_error_not_an_empty_list(self):
        for text, expected in [("", "Kopfzeile"), (HEADER + "\n", "keine Zeilen"), (HEADER + "\nmain\ta\n", "docs/ui-screens.tsv:2"),
                               (HEADER + "\n\t\t\t\t\t\t\n", "docs/ui-screens.tsv:2"),
                               (HEADER + "\nmain\ta\tRootView.swift\t--select 'offen\tios\t-\t1\n", "nicht lesbar"),
                               (HEADER + "\nmain\ta\tRootView.swift\t-\tios\t-\t7\n", "Rang")]:
            with self.assertRaises(SystemExit) as raised:
                with_table(text, lambda: ui.listing("ios", 3, True))
            self.assertIn(expected, str(raised.exception.code), text)
        old, ui.TABLE = ui.TABLE, "/nicht/da.tsv"
        try:
            with self.assertRaises(SystemExit):
                ui.listing("ios", 3, True)
        finally:
            ui.TABLE = old

    def test_list_rejects_unknown_platform_and_rank(self):
        for args in (["list", "--platform", "typo"], ["list", "--rank", "5"], []):
            with self.assertRaises(SystemExit) as raised, contextlib.redirect_stderr(io.StringIO()):
                ui.main(args)
            self.assertEqual(raised.exception.code, 2, args)


if __name__ == "__main__":
    unittest.main()
