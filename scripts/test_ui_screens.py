import contextlib, importlib.util, io, json, os, tempfile, unittest

SPEC = importlib.util.spec_from_file_location("ui_screens", os.path.join(os.path.dirname(__file__), "ui-screens.py"))
ui = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(ui)

HEADER = "kind\tview\tsource\tlaunch\tplatforms\ttest\trank\ttitle\tfocus"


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


def check_with(enum_source, rows):
    """Prüft einen nachgebauten AppModelTypes.swift gegen eine Tabelle; liefert die Meldung (leer = ok)."""
    with tempfile.TemporaryDirectory() as root:
        d = os.path.join(root, "GiroCrabApp/Sources/GiroCrabUI")
        os.makedirs(d)
        with open(os.path.join(d, "AppModelTypes.swift"), "w", encoding="utf-8") as f:
            f.write(enum_source)
        table = HEADER + "\n" + "".join(f"main\t{v}\tX.swift\t-\tios\tt\t1\tT\twindow\n" for v in rows)
        old = ui.ROOT
        ui.ROOT = root
        try:
            with_table(table, ui.check)
            return ""
        except SystemExit as e:
            return str(e)
        finally:
            ui.ROOT = old


class MainColumnCheckTests(unittest.TestCase):
    def test_real_enum_is_covered_by_the_real_table(self):
        self.assertEqual(ui.check.__name__, "check")
        with contextlib.redirect_stdout(io.StringIO()):
            self.assertEqual(ui.check(), 0)

    def test_case_without_row_is_reported(self):
        self.assertIn("planned", check_with("enum MainColumn: Equatable {\n    case bookings, planned\n}\n", ["bookings"]))

    def test_cases_after_blank_lines_comments_and_code_count(self):
        src = ("enum MainColumn {\n    case bookings // Liste\n\n    /// Neuer Bereich\n    case a, b\n    case c = \"x, y\"\n    case d(Int, String)\n\n"
               "    var x: Int { 1 }\n    case e\n\n    init(_ i: Int?) {\n        switch i {\n        case .bookings?: self = .bookings\n        default: self = .a\n        }\n    }\n}\n")
        names = ["bookings", "a", "b", "c", "d", "e"]
        self.assertEqual(check_with(src, names), "")
        self.assertIn("e", check_with(src, names[:-1]))
        self.assertEqual(check_with(src, names + ["extra"]), "")  # Zeilen ohne Enum-Fall gehören nicht dazu

    def test_unreadable_enum_is_an_error(self):
        self.assertIn("nicht lesbar", check_with("struct Other {}\n", ["bookings"]))


class UiScreensTests(unittest.TestCase):
    def test_unknown_focus_is_an_error_and_known_ones_reach_the_json(self):
        row = "main\ta\tRootView.swift\t-\tios\t-\t1\tT\t{}\n"
        with self.assertRaises(SystemExit) as raised:
            with_table(HEADER + "\n" + row.format("mitte"), lambda: ui.listing(None, 3, True))
        self.assertIn("Ausschnitt", str(raised.exception.code))
        _, out = with_table(HEADER + "\n" + row.format("inspector"), lambda: ui.listing(None, 3, True))
        self.assertEqual(json.loads(out)[0]["focus"], "inspector")

    def test_repository_table_lists_main_screens_per_platform(self):
        with open(ui.TABLE, encoding="utf-8") as f:
            text = f.read()
        _, out = with_table(text, lambda: ui.listing("macos", 1, True))
        rows = json.loads(out)
        self.assertIn("bookings", [r["view"] for r in rows])
        self.assertTrue(all("macos" in r["platforms"] and r["rank"] == 1 for r in rows))
        self.assertTrue(all(r["launch"] is None or r["launch"][0] == "--demo-seed" for r in rows))

    def test_list_filters_and_builds_launch_arguments(self):
        table = (HEADER + "\nmain\ta\tRootView.swift\t--view alle --select 'Muster Konto'\tios\t-\t1\tT\twindow\n"
                 "settings\tb\tSettingsView.swift\t-\tmacos\tNavigationTests/testWealthOpens\t1\tT\twindow\n")
        _, out = with_table(table, lambda: ui.listing("ios", 3, True))
        rows = json.loads(out)
        self.assertEqual(len(rows), 1)  # `b` gibt es nur auf macOS
        self.assertEqual((rows[0]["launch"], rows[0]["source_path"], rows[0]["test"], rows[0]["test_platforms"]),
                         (["--demo-seed", "--view", "alle", "--select", "Muster Konto"], "GiroCrabApp/Sources/GiroCrabUI/RootView.swift", None, []))
        _, out = with_table(table, lambda: ui.listing("macos", 3, True))
        self.assertEqual(json.loads(out)[0]["test_platforms"], ["ios", "ipados"])  # der Test läuft nur auf iPhone/iPad

    def test_bang_marks_a_screen_that_exists_only_on_that_platform(self):
        table = (HEADER + "\nsettings\ta\tSettingsView.swift\t--demo-settings a\tmacos!\t-\t1\tT\twindow\n"
                 "settings\tb\tSettingsView.swift\t--demo-settings b\tmacos\t-\t1\tT\twindow\n")
        _, out = with_table(table, lambda: ui.listing(None, 3, True))
        rows = {r["view"]: r for r in json.loads(out)}
        self.assertEqual((rows["a"]["platforms"], rows["a"]["exclusive"]), (["macos"], True))  # das `!` bleibt nicht im Namen
        self.assertEqual((rows["b"]["platforms"], rows["b"]["exclusive"]), (["macos"], False))
        _, out = with_table(table, lambda: ui.listing("macos", 3, True))
        self.assertEqual([r["view"] for r in json.loads(out)], ["a", "b"])  # der Filter nach Plattform kennt `macos!`

    def test_text_output_shows_platforms_route_and_test(self):
        table = (HEADER + "\nmain\ta\tRootView.swift\t--select 'Muster Konto'\tmacos,ios\t-\t1\tT\twindow\n"
                 "main\tsidebar\tSidebarView.swift\t-\tios,ipados\tNavigationTests/testSidebarOpens\t1\tT\twindow\n")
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
                               (HEADER + "\nmain\ta\tRootView.swift\t--select 'offen\tios\t-\t1\tT\twindow\n", "nicht lesbar"),
                               (HEADER + "\nmain\ta\tRootView.swift\t-\tios\t-\t7\tT\twindow\n", "Rang")]:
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
