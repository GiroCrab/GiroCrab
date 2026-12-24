import json, os, plistlib, re, shutil, stat, struct, subprocess, sys, tempfile, time, unittest, urllib.error, urllib.request, zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCRIPT = os.path.join(ROOT, "scripts/ui-shots.py")

# Ersatz für GiroCrabMac: schreibt das Bild, außer bei `--view geplant` ohne GOOD.
FAKE_MAC = """#!/bin/sh
echo "$@" >> "$LOG"
while [ $# -gt 0 ]; do case "$1" in --screenshot) png="$2";; --view) view="$2";; esac; shift; done
if [ "$view" = "geplant" ] && [ -z "$GOOD" ]; then echo "screenshot: no window found" >&2; exit 2; fi
printf '\\211PNG\\r\\n\\032\\n\\000\\000\\000\\rIHDR\\000\\000\\005\\200\\000\\000\\003\\204' > "$png"; head -c 6000 /dev/zero >> "$png"; printf 'IEND\\256B`\\202' >> "$png"
"""

# Ersatz für `xcrun`: ein Gerät mit Zustand (Darstellung, Textgröße), protokolliert jeden Aufruf.
# FAIL_LAUNCH / FAIL_INSTALL lassen den jeweiligen Schritt scheitern; `io screenshot` liefert ein PNG mit 1206 x 2622 px.
FAKE_XCRUN = """#!/bin/sh
echo "$@" >> "$LOG"
case "$2" in
  list) echo '{"devices":{"com.apple.CoreSimulator.SimRuntime.iOS-26-0":[{"udid":"U1","name":"iPhone 17"}]}}';;
  ui) if [ -n "$5" ]; then echo "$5" > "$STATE/$4"; else cat "$STATE/$4"; fi;;
  terminate) rm -f "$STATE/up";;
  launch) if [ -n "$FAIL_LAUNCH" ]; then echo "launch failed" >&2; exit 1; fi; [ -n "$CRASH" ] || touch "$STATE/up";;
  install) if [ -n "$FAIL_INSTALL" ]; then echo "install failed" >&2; exit 1; fi;;
  io) printf '\\211PNG\\r\\n\\032\\n\\000\\000\\000\\rIHDR\\000\\000\\004\\266\\000\\000\\012\\076' > "$5"
      head -c 6000 /dev/zero >> "$5"
      if [ -n "$BLINK" ]; then n=$(cat "$STATE/n" 2>/dev/null || echo 0); echo $((n+1)) > "$STATE/n"; [ $((n % 2)) -eq 1 ] && printf x >> "$5"; fi
      printf 'IEND\\256B`\\202' >> "$5";;
  spawn) if [ -n "$NOPID" ]; then printf 'PID\\tStatus\\tLabel\\n-\\t0\\tUIKitApplication:de.girocrab.app.uiaudit[abcd][rb-legacy]\\n'
         elif [ -n "$OTHER" ]; then printf '12\\t0\\tUIKitApplication:de.girocrab.app.uiaudit.beta[abcd]\\n'
         elif [ -f "$STATE/up" ]; then printf '12\\t0\\tUIKitApplication:de.girocrab.app.uiaudit[abcd][rb-legacy]\\n'; fi;;
  status_bar) if [ -n "$FAIL_CLEAR" ] && [ "$4" = clear ]; then echo "clear failed" >&2; exit 1; fi;;
esac
"""
# Ersatz für `xcodebuild`: protokolliert die Argumente und legt ein GiroCrab.app an.
FAKE_XCODEBUILD = """#!/bin/sh
echo "xcodebuild $@" >> "$LOG"
while [ $# -gt 0 ]; do case "$1" in -derivedDataPath) dd="$2";; esac; shift; done
app="$dd/Build/Products/Debug-iphonesimulator/GiroCrab.app"
mkdir -p "$app" && cp "$PLIST" "$app/Info.plist"
"""


def script(path, text):
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, os.stat(path).st_mode | stat.S_IEXEC)


class Base(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.d = self.tmp.name
        self.out, self.log = os.path.join(self.d, "out"), os.path.join(self.d, "log")
        self.state = os.path.join(self.d, "state")
        os.mkdir(self.state)
        for k, v in (("appearance", "dark"), ("content_size", "extra-large")):
            with open(os.path.join(self.state, k), "w") as f:
                f.write(v + "\n")
        os.mkdir(os.path.join(self.d, "bin"))
        script(os.path.join(self.d, "bin/xcrun"), FAKE_XCRUN)
        script(os.path.join(self.d, "GiroCrabMac"), FAKE_MAC)
        script(os.path.join(self.d, "bin/xcodebuild"), FAKE_XCODEBUILD)
        with open(os.path.join(self.d, "Info.plist"), "wb") as f:  # self.d dient auch als Ersatz für GiroCrab.app
            plistlib.dump({"CFBundleIdentifier": "de.girocrab.app.uiaudit"}, f)

    def tearDown(self):
        self.tmp.cleanup()

    def shots(self, *args, env=None):
        e = {"LOG": self.log, "STATE": self.state, "UI_SHOTS_POLL": "0.01",
             "PATH": os.path.join(self.d, "bin") + os.pathsep + os.environ["PATH"],
             "PLIST": os.path.join(self.d, "Info.plist"), **(env or {})}
        p = subprocess.run([sys.executable, "-I", SCRIPT, *args, "--out", self.out], capture_output=True, text=True, env=e)
        calls = []
        if os.path.exists(self.log):
            with open(self.log) as f:
                calls = f.read().splitlines()
        manifest = os.path.join(self.out, "manifest.json")
        data = None
        if os.path.exists(manifest):
            with open(manifest) as f:
                data = json.load(f)
        return p, data, calls

    def mac(self, *args, env=None):
        return self.shots("macos", "--bin", os.path.join(self.d, "GiroCrabMac"), *args, env=env)

    def device_state(self):
        return [open(os.path.join(self.state, k)).read().strip() for k in ("appearance", "content_size")]


class MacTests(Base):
    def test_one_image_per_row_and_mode_with_manifest(self):
        p, m, log = self.mac("--only", "main-documents", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertEqual(sorted(os.listdir(self.out)), ["main-documents-dark.png", "main-documents-light.png", "manifest.json"])
        self.assertEqual([s["mode"] for s in m["shots"]], ["light", "dark"])
        self.assertEqual((m["shots"][0]["rank"], m["shots"][0]["source"]), (1, "DocumentsUI.swift"))
        self.assertIn("--demo-seed --view belege --window-width 1440 --window-height 900 --light --screenshot", log[0])

    def test_settings_rows_keep_their_window_size(self):
        _, _, log = self.mac("--only", "banks", "--modes", "light", env={"GOOD": "1"})
        self.assertNotIn("--window-width", log[0])
        self.assertIn("--demo-settings banks", log[0])

    def test_windows_of_their_own_use_the_size_in_their_row(self):
        for row, window, width in (("rule-editor", "rules", 920), ("bug-report", "report", 760)):
            with self.subTest(row):
                p, _, log = self.mac("--only", row, "--modes", "light", env={"GOOD": "1"})
                self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
                self.assertIn(f"--screenshot-window {window} --window-width {width}", log[-1])
                self.assertEqual(log[-1].count("--window-width"), 1)

    def test_missing_image_is_reported_after_retries(self):
        p, m, log = self.mac("--only", "planned", "--modes", "light")
        self.assertEqual(p.returncode, 1)
        self.assertFalse(m["shots"][0]["ok"])
        self.assertIn("no window found", m["shots"][0]["error"])
        self.assertEqual(len(log), 3)

    def test_filter_that_matches_nothing_and_bad_modes_fail(self):
        p, m, _ = self.mac("--only", "bookngs")
        self.assertEqual((p.returncode, m), (1, None))
        self.assertIn("passt zu --only", p.stderr)
        p, _, _ = self.mac("--modes", "light,sepia")
        self.assertNotEqual(p.returncode, 0)

    def test_duplicate_modes_make_one_image_and_a_later_run_keeps_earlier_entries(self):
        _, m, log = self.mac("--only", "main-documents", "--modes", "light,light", env={"GOOD": "1"})
        self.assertEqual(len(m["shots"]), 1)
        self.assertEqual(len(log), 1)
        _, m, _ = self.mac("--only", "main-wealth", "--modes", "dark", env={"GOOD": "1"})
        self.assertEqual([s["name"] for s in m["shots"]], ["main-documents-light", "main-wealth-dark"])
        self.assertTrue(all(s["build"]["path"].endswith("GiroCrabMac") for s in m["shots"]))  # jedes Bild trägt sein Binary


    def test_every_row_of_the_real_table_can_be_shot(self):
        p, m, _ = self.mac("--modes", "light", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        rows = json.loads(subprocess.run([sys.executable, "-I", os.path.join(ROOT, "scripts/ui-screens.py"), "list", "--platform",
                                          "macos", "--json"], capture_output=True, text=True).stdout)
        self.assertEqual(len(m["shots"]), len([r for r in rows if r["launch"]]))
        self.assertIn("sheet-split-light", [x["name"] for x in m["shots"]])  # Rang 2 gehört standardmäßig dazu
        self.assertTrue(all(s["ok"] for s in m["shots"]))

    def test_manifest_temp_symlink_is_not_followed(self):
        os.makedirs(self.out)
        target = os.path.join(self.d, "elsewhere.txt")
        os.symlink(target, os.path.join(self.out, "manifest.json.tmp"))
        p, _, _ = self.mac("--only", "main-documents", "--modes", "light", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertFalse(os.path.exists(target))

    def test_truncated_png_does_not_count(self):
        with open(os.path.join(self.d, "GiroCrabMac"), "a") as f:
            f.write('[ -n "$CUT" ] && head -c 5800 "$png" > "$png.cut" && mv "$png.cut" "$png"\n')
        p, m, _ = self.mac("--only", "main-documents", "--modes", "light", env={"GOOD": "1", "CUT": "1"})
        self.assertEqual(p.returncode, 1)
        self.assertFalse(m["shots"][0]["ok"])

    def test_unusable_rows_and_images_are_not_accepted(self):
        p, _, log = self.shots("iphone", "--only", "helper-icon-color")  # Startweg nur für macOS und iPad
        self.assertEqual(p.returncode, 1)
        self.assertIn("keine Zeile für iphone passt", p.stderr)
        self.assertEqual(log, [])  # der Simulator wird gar nicht angefasst
        os.makedirs(self.out)
        os.symlink(os.path.join(self.d, "elsewhere.json"), os.path.join(self.out, "manifest.json"))
        p, _, _ = self.mac("--only", "main-documents", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.d, "elsewhere.json")))  # ersetzt, nicht gefolgt
        self.assertFalse(os.path.islink(os.path.join(self.out, "manifest.json")))

    def test_old_image_does_not_count_and_each_shot_names_its_commit(self):
        self.mac("--only", "main-planned", "--modes", "light", env={"GOOD": "1"})
        p, m, _ = self.mac("--only", "main-planned", "--modes", "light")  # ohne GOOD scheitert der Ersatz bei `planned`
        self.assertEqual(p.returncode, 1)
        self.assertEqual(os.listdir(self.out), ["manifest.json"])  # das Bild des ersten Laufs gilt nicht weiter
        self.assertTrue(all(s["commit"] and s["device"] == "macOS" for s in m["shots"]))


class InterruptTests(Base):
    def test_ctrl_c_works_even_when_started_in_the_background(self):
        import signal
        slow = os.path.join(self.d, "Slow")
        script(slow, "#!/bin/sh\nsleep 30\n")
        # wie `cmd &` in einer Shell ohne Jobsteuerung: SIGINT wird an den Prozess vererbt als „ignorieren“
        p = subprocess.Popen([sys.executable, "-I", SCRIPT, "macos", "--bin", slow, "--only", "main-documents", "--out", self.out],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                             preexec_fn=lambda: signal.signal(signal.SIGINT, signal.SIG_IGN))
        time.sleep(1.5)
        p.send_signal(signal.SIGINT)
        try:
            p.wait(timeout=15)
        except subprocess.TimeoutExpired:
            p.kill()
            self.fail("SIGINT wurde ignoriert")


class FullRunTests(Base):
    def test_only_a_complete_run_counts_as_full_and_a_single_run_keeps_it(self):
        p, m, _ = self.mac(env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        full = m["full_run"]
        self.assertEqual((full["commit"], full["created"]), (m["repo_commit"], m["created"]))
        time.sleep(1.1)  # die Zeit steht auf die Sekunde genau
        _, m, _ = self.mac("--only", "main-documents", env={"GOOD": "1"})
        self.assertEqual(m["full_run"], full)  # der Einzellauf ändert nur „letzter Lauf“
        self.assertNotEqual(m["created"], full["created"])

    def test_partial_runs_never_make_a_full_run(self):
        for extra in (["--only", "main-documents"], ["--modes", "light"], ["--rank", "1"], ["--arg=--privacy"]):
            shutil.rmtree(self.out, ignore_errors=True)
            _, m, _ = self.mac(*extra, env={"GOOD": "1"})
            self.assertIsNone(m["full_run"], extra)

    def test_page_names_the_full_run_and_marks_older_images(self):
        self.mac(env={"GOOD": "1"})
        path = os.path.join(self.out, "manifest.json")
        with open(path) as f:
            m = json.load(f)
        m["shots"][0]["commit"] = "abc1234"  # dieses Bild stammt von einem anderen Commit
        with open(path, "w") as f:
            json.dump(m, f)
        page = os.path.join(self.d, "page", "i.html")
        p = subprocess.run([sys.executable, "-I", SCRIPT, "index", self.out, "--out", page], capture_output=True, text=True)
        self.assertEqual(p.returncode, 0, p.stderr)
        with open(page, encoding="utf-8") as f:
            text = f.read()
        self.assertIn("macOS: vollständig", text)
        self.assertGreaterEqual(text.count('class="old"'), 1)  # erscheint je Ansicht
        self.assertEqual(text.count('class="old"'), text.count("Bild von Commit abc1234"))  # nur dieses eine Bild ist markiert


class PageTests(Base):
    def run_mac(self, out, *extra, good=True):
        self.out = out
        p, m, log = self.mac("--only", "main-documents", *extra, env={"GOOD": "1"} if good else None)
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        return m, log

    def page(self, *args):
        p = subprocess.run([sys.executable, "-I", SCRIPT, *args], capture_output=True, text=True)
        if p.returncode:
            return p, ""
        with open(args[-1], encoding="utf-8") as f:
            return p, f.read()

    def test_focus_reaches_the_manifest_and_the_page_crops_it(self):
        out = os.path.join(self.d, "f")
        self.out = out
        p, m, _ = self.mac("--only", "main-booking-inspector", "--modes", "light", env={"GOOD": "1"})
        self.assertEqual((p.returncode, m["shots"][0]["focus"]), (0, "inspector"), p.stderr)
        p, text = self.page("index", out, "--out", os.path.join(self.d, "page", "i.html"))
        self.assertIn('data-f="inspector"', text)
        self.assertIn("--rc:", text)  # Seitenverhältnis des Ausschnitts
        self.assertIn("Ausschnitt", text)

    def test_lightbox_shows_both_modes_even_when_the_filter_hides_one(self):
        out = os.path.join(self.d, "lb")
        self.out = out
        p, m, _ = self.mac("--only", "main-documents", env={"GOOD": "1"})
        _, text = self.page("index", out, "--out", os.path.join(self.d, "page", "i.html"))
        script = text[text.index("<script>"):]
        self.assertNotIn("!f.hidden&&f.querySelector", script)  # sonst bliebe das Bild leer, sobald „hell“ oder „dunkel“ gefiltert ist
        self.assertIn('({light:"hell",dark:"dunkel"}[mode]||mode)', script)

    def test_missing_images_say_why(self):
        out = os.path.join(self.d, "m")
        self.out = out
        p, m, _ = self.mac("--only", "main-bookings", "--modes", "light", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stderr)
        _, text = self.page("index", out, "--out", os.path.join(self.d, "page", "i.html"))
        self.assertIn("Noch nicht erzeugt", text)  # iPhone und iPad wurden nicht aufgenommen
        sidebar = text.split('id="sbs-main-sidebar"', 1)[1].split('<div class="scr"', 1)[0]
        self.assertIn('data-pl="iphone"><div class="phb">Noch nicht erzeugt</div>', sidebar)
        icon_color = text.split('id="sbs-helper-icon-color"', 1)[1].split("</div>\n</div>", 1)[0]
        self.assertIn('data-pl="iphone"><div class="phb">Startweg funktioniert auf iPhone nicht', icon_color)

    def test_screens_that_only_exist_on_the_mac_say_so(self):
        out = os.path.join(self.d, "o")
        self.out = out
        p, m, _ = self.mac("--only", "settings-documents", "--modes", "light", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stderr)
        _, text = self.page("index", out, "--out", os.path.join(self.d, "page", "i.html"))
        self.assertIn("Gibt es auf iPad nicht (nur auf macOS)", text)
        self.assertNotIn("Startweg funktioniert auf iPad nicht", text.split("Einstellungen: Dokumente")[1].split("</div>")[0])

    def test_failed_shots_show_the_error(self):
        out = os.path.join(self.d, "x")
        self.out = out
        p, m, _ = self.mac("--only", "main-planned", "--modes", "light")  # ohne GOOD scheitert die Ansicht „geplant“
        self.assertNotEqual(p.returncode, 0)
        _, text = self.page("index", out, "--out", os.path.join(self.d, "page", "i.html"))
        self.assertIn("Technisch nicht möglich oder fehlgeschlagen: screenshot: no window found", text)

    def test_windows_without_focus_are_shown_whole(self):
        out = os.path.join(self.d, "w")
        self.out = out
        p, m, _ = self.mac("--only", "main-documents", "--modes", "light", env={"GOOD": "1"})
        self.assertEqual(m["shots"][0]["focus"], "window")
        _, text = self.page("index", out, "--out", os.path.join(self.d, "page", "i.html"))
        self.assertNotIn("data-f=", text.split("<script>")[0].split("</style>")[1])

    def test_extra_arguments_reach_the_app_and_the_manifest(self):
        m, log = self.run_mac(os.path.join(self.d, "a"), "--arg=--surface-style", "--arg=neutral")
        self.assertIn("--view belege --surface-style neutral --window-width 1440", log[0])
        self.assertEqual(m["shots"][0]["launch"][-2:], ["--surface-style", "neutral"])

    def test_lists_with_an_inspector_column_show_the_same_booking_on_every_platform(self):
        _, m, log = self.mac("--only", "main-bookings", "--modes", "light", env={"GOOD": "1"})
        self.assertIn("--pick rewe", log[0])
        self.assertEqual(m["shots"][0]["launch"][-2:], ["--pick", "rewe"])
        _, m, log = self.mac("--only", "main-documents", "--modes", "light", env={"GOOD": "1"})
        self.assertNotIn("--pick", log[-1])  # Fenster ohne Buchungsliste: unverändert

    def test_extra_arguments_cannot_take_the_screenshot_path(self):
        self.out = os.path.join(self.d, "a")
        p, m, _ = self.mac("--only", "main-documents", "--arg=--screenshot", env={"GOOD": "1"})
        self.assertNotEqual(p.returncode, 0)

    def test_index_links_every_image_relative_and_escapes_names(self):
        self.run_mac(os.path.join(self.d, "a"))
        html_path = os.path.join(self.d, "page", "index.html")
        p, text = self.page("index", os.path.join(self.d, "a"), "--out", html_path)
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertIn('src="../a/main-documents-light.png"', text)
        self.assertIn('src="../a/main-documents-dark.png"', text)
        self.assertNotIn(self.d, text)  # keine absoluten Pfade
        self.assertIn('data-p="macos"', text)  # Plattform und Rang für die Filter oben
        self.assertIn('class="scr" id="macos-main-documents" data-k="main" data-r="1"', text)

    def test_index_without_runs_or_with_broken_manifest_fails(self):
        os.makedirs(os.path.join(self.d, "leer"))
        p, _ = self.page("index", os.path.join(self.d, "leer"), "--out", os.path.join(self.d, "i.html"))
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("manifest.json", p.stderr)

    def test_compare_shows_only_changed_images_unless_all(self):
        a, b = os.path.join(self.d, "a"), os.path.join(self.d, "b")
        self.run_mac(a)
        self.run_mac(b)
        with open(os.path.join(b, "main-documents-dark.png"), "ab") as f:
            f.write(b"x")  # nur das dunkle Bild unterscheidet sich
        out = os.path.join(self.d, "c.html")
        p, text = self.page("compare", a, b, "--out", out)
        self.assertEqual(p.returncode, 0, p.stderr)
        self.assertIn("vorher · dunkel", text)
        self.assertIn("nachher · dunkel", text)
        self.assertNotIn("vorher · hell", text)
        self.assertIn("1 Bilder unverändert", text)
        p, text = self.page("compare", a, b, "--all", "--out", out)
        self.assertIn("vorher · hell", text)

    def test_compare_marks_a_missing_image(self):
        a, b = os.path.join(self.d, "a"), os.path.join(self.d, "b")
        self.run_mac(a)
        self.run_mac(b)
        os.remove(os.path.join(b, "main-documents-light.png"))
        p, text = self.page("compare", a, b, "--out", os.path.join(self.d, "c.html"))
        self.assertIn("nachher · hell: fehlt", text)


class RankTests(Base):
    def test_entries_of_rows_that_left_the_table_are_dropped(self):
        p, m, _ = self.mac("--only", "main-documents", "--modes", "light", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        m["shots"].append({**m["shots"][0], "name": "state-gone-light", "view": "gone", "kind": "state", "file": "main-documents-light.png"})
        with open(os.path.join(self.out, "manifest.json"), "w") as f:
            json.dump(m, f)
        p, m, _ = self.mac("--only", "main-bookings", "--modes", "light", env={"GOOD": "1"})
        self.assertEqual(sorted(s["name"] for s in m["shots"]), ["main-bookings-light", "main-documents-light"])

    def test_rank_option_limits_the_rows(self):
        p, m, _ = self.mac("--rank", "1", "--modes", "light", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertTrue(all(s["rank"] == 1 for s in m["shots"]))
        self.assertNotIn("sheet-split-light", [s["name"] for s in m["shots"]])

    def test_sheets_get_the_fixed_window_size_too(self):
        p, _, log = self.mac("--only", "sheet-split", "--modes", "light", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertIn("--demo-sheet split --window-width 1440 --window-height 900", log[0])


def real_png(path, w=40, h=25):
    """Ein echtes PNG (die Ersatz-Bilder der Tests sind nur Rümpfe, `sips` kann sie nicht lesen)."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    raw = b"".join(b"\x00" + bytes([200, 100, 50]) * w for _ in range(h))
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


class PdfTests(Base):
    def pdf(self, *args, env=None):
        e = {**os.environ, **(env or {})}
        return subprocess.run([sys.executable, "-I", SCRIPT, "pdf", *args], capture_output=True, text=True, env=e)

    def run_with_real_images(self):
        out = os.path.join(self.d, "run")
        self.out = out
        p, m, _ = self.mac("--only", "main-documents", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stderr)
        for s in m["shots"]:
            real_png(os.path.join(out, s["file"]))
        return out

    @unittest.skipUnless(shutil.which("sips"), "sips gibt es nur auf macOS")
    def test_one_landscape_page_per_screen_with_both_modes(self):
        out = self.run_with_real_images()
        pdf = os.path.join(self.d, "r.pdf")
        p = self.pdf(out, "--out", pdf)
        self.assertEqual(p.returncode, 0, p.stderr)
        with open(pdf, "rb") as f:
            data = f.read()
        self.assertTrue(data.startswith(b"%PDF-1.4") and data.rstrip().endswith(b"%%EOF"))
        self.assertEqual(data.count(b"/Type /Page "), 1)  # eine Zeile der Tabelle, ein Screen: eine Seite
        self.assertIn(b"/MediaBox [0 0 1600 900]", data)  # Querformat
        self.assertEqual(data.count(b"/Subtype /Image"), 2)  # hell und dunkel
        self.assertIn(b"/DCTDecode", data)

    @unittest.skipUnless(shutil.which("sips"), "sips gibt es nur auf macOS")
    def test_the_sidebar_page_shows_only_the_sidebar(self):
        out = os.path.join(self.d, "run")
        self.out = out
        p, m, _ = self.mac("--only", "main-sidebar", env={"GOOD": "1"})
        self.assertEqual(p.returncode, 0, p.stderr)
        for s in m["shots"]:
            real_png(os.path.join(out, s["file"]), w=400, h=200)
        pdf = os.path.join(self.d, "r.pdf")
        self.assertEqual(self.pdf(out, "--out", pdf).returncode, 0)
        with open(pdf, "rb") as f:
            data = f.read()
        # 23 % von 400 px Breite: der Ausschnitt ist schmaler als hoch, das ganze Bild wäre doppelt so breit wie hoch
        widths = [int(x) for x in re.findall(rb"/Width (\d+)", data)]
        self.assertEqual(widths, [92, 92])

    @unittest.skipUnless(shutil.which("sips"), "sips gibt es nur auf macOS")
    def test_screens_without_any_image_get_no_page(self):
        out = self.run_with_real_images()
        pdf = os.path.join(self.d, "r.pdf")
        self.assertEqual(self.pdf(out, "--out", pdf).returncode, 0)
        with open(pdf, "rb") as f:
            self.assertEqual(f.read().count(b"/Type /Page "), 1)  # die übrigen Zeilen der Tabelle haben kein Bild

    @unittest.skipUnless(shutil.which("sips"), "sips gibt es nur auf macOS")
    def test_a_rank_changed_since_the_capture_still_gives_one_page(self):
        out = self.run_with_real_images()
        path = os.path.join(out, "manifest.json")
        with open(path, encoding="utf-8") as f:
            manifest = json.load(f)
        for shot in manifest["shots"]:
            shot["rank"] = 3  # die Tabelle führt den Screen mit einem anderen Rang
        with open(path, "w", encoding="utf-8") as f:
            json.dump(manifest, f)
        pdf = os.path.join(self.d, "r.pdf")
        self.assertEqual(self.pdf(out, "--out", pdf).returncode, 0)
        with open(pdf, "rb") as f:
            self.assertEqual(f.read().count(b"/Type /Page "), 1)

    def test_without_sips_it_says_so_instead_of_crashing(self):
        p = self.pdf(self.d, "--out", os.path.join(self.d, "r.pdf"), env={"PATH": os.path.join(self.d, "bin")})
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("braucht macOS", p.stderr)
        self.assertFalse(os.path.exists(os.path.join(self.d, "r.pdf")))

    @unittest.skipUnless(shutil.which("sips"), "sips gibt es nur auf macOS")
    def test_folder_without_manifest_fails_clearly(self):
        p = self.pdf(self.d, "--out", os.path.join(self.d, "r.pdf"))
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("kein lesbares manifest.json", p.stderr)


class ServeTests(Base):
    def setUp(self):
        super().setUp()
        self.dir = os.path.join(self.d, "serve")
        e = {**os.environ, "GOOD": "1", "LOG": self.log, "PATH": os.path.join(self.d, "bin") + os.pathsep + os.environ["PATH"], "UI_SHOTS_POLL": "0.01"}
        self.proc = subprocess.Popen([sys.executable, "-I", SCRIPT, "serve", "--port", "0", "--dir", self.dir, "--bin", os.path.join(self.d, "GiroCrabMac"), "--app", self.d],
                                     stdout=subprocess.PIPE, text=True, env=e)
        self.addCleanup(self.stop)
        self.url = self.proc.stdout.readline().strip().rstrip("/")
        self.assertTrue(self.url.startswith("http://127.0.0.1:"), self.url)

    def stop(self):
        self.proc.terminate()
        self.proc.wait()
        self.proc.stdout.close()

    def call(self, path, method="GET", headers=None, data=None):
        req = urllib.request.Request(self.url + path, method=method, headers=headers or {}, data=data)
        try:
            with urllib.request.urlopen(req) as r:
                return r.status, r.read().decode(errors="replace")
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode(errors="replace")

    def test_page_script_is_valid_javascript(self):
        node = shutil.which("node")
        if not node:
            self.skipTest("node fehlt")
        _, text = self.call("/")
        js = os.path.join(self.d, "page.js")
        with open(js, "w", encoding="utf-8") as f:
            f.write(text[text.index("<script>") + 8:text.index("</script>")])
        p = subprocess.run([node, "--check", js], capture_output=True, text=True)
        self.assertEqual(p.returncode, 0, p.stderr)

    def test_page_shows_api_errors_instead_of_failing_silently(self):
        _, text = self.call("/")
        self.assertIn("Nicht gestartet:", text)  # 403/404 haben keinen Laufstatus, sondern nur eine Fehlermeldung
        self.assertEqual(text.count(".then(handle)"), 2)

    def test_status_reports_how_long_a_full_run_took(self):
        h = {"X-UI-Shots": "1"}
        self.call("/api/run?platform=macos", "POST", h)
        st = self.wait_done()
        self.assertIn("macos", st["took"])  # Grundlage für die Zeitangabe im Tooltip
        self.call("/api/run?platform=macos&only=main-documents", "POST", h)
        st = self.wait_done()
        self.assertEqual(list(st["took"]), ["macos"])  # ein Einzelscreen ändert die Angabe nicht neu

    def test_platform_switch_is_always_there(self):
        _, text = self.call("/")
        self.assertIn("Zurücksetzen", text)  # ein Knopf für alle Anzeige-Einstellungen
        self.assertIn('"nur Ausschnitt"', text)  # eigener Schalter in Zeile 2
        self.assertNotIn('"Ausschnitt statt ganzem Fenster"', text)
        self.assertIn('st={p:"",r:new Set([1,2,3]),m:"light",i:"",z:"",c:"",', text)  # Startzustand: alle Plattformen, hell, kein Ausschnitt
        self.assertIn('<nav id="f3">', text)  # Springen zu steht in einer dritten Zeile
        self.assertIn("Springen zu", text)  # statt einer langen Linkliste ein Menü mit Suche
        self.assertNotIn('id="jump"', text)
        self.assertIn('<nav id="f2">', text)  # zweite Zeile: Schalter, Zurücksetzen, Neu erzeugen
        for name in ("macOS", "iPhone", "iPad"):
            self.assertIn(name, text)  # auch ohne Bilder, damit klar ist, wo man umschaltet

    def test_page_hides_nothing_by_class_collision(self):
        _, text = self.call("/")
        self.assertIn("body.showinfo .info", text)  # `body.info` hätte die ganze Seite ausgeblendet
        self.assertNotIn('classList.toggle("info"', text)

    def test_pdf_button_calls_a_guarded_endpoint(self):
        self.assertIn("Review-PDF", self.call("/")[1])
        self.assertEqual(self.call("/api/pdf", "POST")[0], 403)  # ohne Kopfzeile
        code, body = self.call("/api/pdf", "POST", {"X-UI-Shots": "1"})  # noch kein Lauf (oder kein sips): Fehlertext, kein Absturz
        self.assertEqual(code, 500)
        self.assertTrue(json.loads(body)["error"])
        self.assertEqual(self.call("/api/status")[0], 200)  # der Server lebt weiter

    def test_idle_status_and_empty_page(self):
        code, body = self.call("/api/status")
        self.assertEqual((code, json.loads(body)["running"]), (200, False))
        self.assertIn("Neu erzeugen", self.call("/")[1])

    def test_foreign_requests_are_refused(self):
        self.assertEqual(self.call("/api/run?platform=macos", "POST")[0], 403)  # ohne Kopfzeile
        h = {"X-UI-Shots": "1"}
        self.assertEqual(self.call("/api/run?platform=macos", "POST", {**h, "Origin": "http://evil.example"})[0], 403)
        self.assertEqual(self.call("/api/status", headers={"Host": "evil.example"})[0], 403)  # DNS-Rebinding
        self.assertEqual(self.call("/api/run?platform=tvos", "POST", h)[0], 404)  # nur feste Plattformen
        self.assertEqual(self.call("/api/run?platform=macos;rm", "POST", h)[0], 404)

    def test_run_shows_progress_and_writes_page_and_images(self):
        h = {"X-UI-Shots": "1"}
        code, body = self.call("/api/run?platform=macos", "POST", h)
        self.assertEqual(code, 200)
        total = json.loads(body)["total"]
        self.assertGreater(total, 40)
        for _ in range(600):
            st = json.loads(self.call("/api/status")[1])
            if not st["running"]:
                break
            time.sleep(0.1)
        self.assertEqual((st["running"], st["exit"], st["done"]), (False, 0, total), st)
        self.assertIn("Bildern in", st["tail"][-1])  # letzte Zeilen stehen im Status (für Fehleranzeige)
        self.assertTrue(os.path.isfile(os.path.join(self.dir, "macos/manifest.json")))
        self.assertIn("main-bookings-light.png", self.call("/")[1])
        self.assertEqual(self.call("/macos/main-bookings-light.png")[0], 200)

    def wait_done(self):
        for _ in range(600):
            st = json.loads(self.call("/api/status")[1])
            if not st["running"]:
                return st
            time.sleep(0.1)
        self.fail("Lauf endet nicht")

    def test_a_single_screen_can_be_refreshed(self):
        code, body = self.call("/api/run?platform=macos&only=main-documents", "POST", {"X-UI-Shots": "1"})
        self.assertEqual((code, json.loads(body)["total"]), (200, 2))
        st = self.wait_done()
        self.assertEqual((st["exit"], st["done"]), (0, 2), st)
        self.assertEqual(sorted(os.listdir(os.path.join(self.dir, "macos"))), ["main-documents-dark.png", "main-documents-light.png", "manifest.json"])

    def test_iphone_and_all_are_accepted_with_their_row_counts(self):
        h = {"X-UI-Shots": "1"}
        code, body = self.call("/api/run?platform=iphone&only=main-bookings", "POST", h)
        self.assertEqual((code, json.loads(body)["total"]), (200, 2), body)
        self.call("/api/cancel", "POST", h)
        st = self.wait_done()
        self.assertLess(st["done"], st["total"], "Abbrechen gleich nach dem Start muss wirken")
        code, body = self.call("/api/run?platform=all&only=", "POST", h)
        self.assertEqual(code, 200, body)
        total = json.loads(body)["total"]
        self.assertGreater(total, 100)  # macOS + iPhone + iPad
        self.call("/api/cancel", "POST", h)
        self.wait_done()

    def test_bad_filters_are_refused(self):
        h = {"X-UI-Shots": "1"}
        for q in ("platform=macos&only=../x", "platform=macos&only=nichtda", "platform=all&only=main-documents"):
            self.assertEqual(self.call("/api/run?" + q, "POST", h)[0], 404, q)


class OpenTests(Base):
    def start(self, *args, port="0"):
        script(os.path.join(self.d, "bin/open"), '#!/bin/sh\necho "$@" >> "$OPENLOG"\n')
        self.openlog = os.path.join(self.d, "open.log")
        e = {**os.environ, "OPENLOG": self.openlog, "PATH": os.path.join(self.d, "bin") + os.pathsep + os.environ["PATH"]}
        return subprocess.Popen([sys.executable, "-I", SCRIPT, "serve", "--port", port, "--dir", os.path.join(self.d, "s"), *args],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, env=e)

    def opened(self):
        for _ in range(100):
            if os.path.exists(self.openlog):
                with open(self.openlog) as f:
                    return f.read().split()
            time.sleep(0.05)
        return []

    def test_open_flag_opens_the_page_in_the_browser(self):
        p = self.start("--open")
        self.addCleanup(lambda: (p.terminate(), p.wait(), p.stdout.close(), p.stderr.close()))
        url = p.stdout.readline().strip()
        self.assertEqual(self.opened(), [url])

    def test_without_the_flag_nothing_is_opened(self):
        p = self.start()
        self.addCleanup(lambda: (p.terminate(), p.wait(), p.stdout.close(), p.stderr.close()))
        p.stdout.readline()
        time.sleep(0.5)
        self.assertFalse(os.path.exists(self.openlog))

    def test_a_second_start_opens_the_running_server(self):
        first = self.start()
        self.addCleanup(lambda: (first.terminate(), first.wait(), first.stdout.close(), first.stderr.close()))
        port = first.stdout.readline().strip().rsplit(":", 1)[1].rstrip("/")
        second = self.start("--open", port=port)
        self.addCleanup(lambda: (second.stdout.close(), second.stderr.close()))
        self.assertEqual(second.wait(timeout=20), 1)
        self.assertIn("belegt", second.stderr.read())
        self.assertEqual(self.opened(), [f"http://127.0.0.1:{port}/"])

    def test_the_click_script_is_executable_and_starts_the_server_with_open(self):
        path = os.path.join(ROOT, "scripts/ui-shots.command")
        self.assertTrue(os.access(path, os.X_OK))
        with open(path) as f:
            text = f.read()
        self.assertIn("serve --open", text)
        self.assertEqual(subprocess.run(["bash", "-n", path]).returncode, 0)


class IosTests(Base):
    def iphone(self, *args, env=None):
        return self.shots("iphone", "--app", self.d, "--only", "main-planned", *args, env=env)

    def test_sidebar_can_be_launched_on_iphone(self):
        p, m, log = self.shots("iphone", "--app", self.d, "--only", "main-sidebar", "--modes", "light")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertTrue(m["shots"][0]["ok"])
        self.assertIn("simctl launch U1 de.girocrab.app.uiaudit --demo-seed --view alle --demo-sheet sidebar --screenshot /dev/null", log)

    def test_iphone_shoots_with_fixed_status_bar_and_restores_the_device(self):
        p, m, log = self.iphone()
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertTrue(any("launch U1 de.girocrab.app.uiaudit --demo-seed --view geplant --screenshot /dev/null" in c for c in log))
        self.assertTrue(any("status_bar U1 override --time 17:44" in c for c in log))
        self.assertEqual((m["device"], [s["pixels"] for s in m["shots"]]), ("iPhone 17", [[1206, 2622]] * 2))
        self.assertTrue(log[-1].endswith("status_bar U1 clear") or any(c.endswith("status_bar U1 clear") for c in log))
        self.assertEqual(self.device_state(), ["dark", "extra-large"])  # wie vor dem Lauf

    def ipad(self, *args):
        return self.shots("ipad", "--device", "iPhone 17", "--only", "main-planned", "--modes", "light", *args)

    def test_ipad_is_built_for_landscape_without_full_screen_mode(self):
        p, m, log = self.ipad()
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        build = next(c for c in log if c.startswith("xcodebuild"))
        self.assertIn("UISupportedInterfaceOrientations_iPad=UIInterfaceOrientationLandscapeLeft UIInterfaceOrientationLandscapeRight", build)
        self.assertNotIn("UIRequiresFullScreen", build)  # sonst läge das Bild gedreht im Hochformat und die Symbolleiste überdeckte die Statusleiste
        self.assertFalse(any(c.startswith("sips") for c in log))
        self.assertTrue(m["landscape"])

    def test_prebuilt_ipad_app_records_the_orientation_it_really_has(self):
        for orientations, expected in (([], False), (["UIInterfaceOrientationPortrait", "UIInterfaceOrientationLandscapeLeft"], False),
                                       (["UIInterfaceOrientationLandscapeLeft", "UIInterfaceOrientationLandscapeRight"], True)):
            shutil.rmtree(self.out, ignore_errors=True)
            with open(os.path.join(self.d, "Info.plist"), "wb") as f:
                plistlib.dump({"CFBundleIdentifier": "de.girocrab.app.uiaudit", "UISupportedInterfaceOrientations~ipad": orientations}, f)
            p, m, log = self.ipad("--app", self.d)  # Standard ist Querformat; die App entscheidet
            self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
            self.assertFalse(any(c.startswith("xcodebuild") for c in log))
            self.assertEqual(m["landscape"], expected, orientations)

    def test_portrait_ipad_and_the_iphone_are_not_rebuilt_for_landscape(self):
        for args, platform in ((("--orientation", "portrait"), "ipad"), ((), "iphone")):
            shutil.rmtree(self.out, ignore_errors=True)
            if os.path.exists(self.log):
                os.remove(self.log)
            if platform == "ipad":
                p, m, log = self.ipad(*args)
            else:
                p, m, log = self.shots("iphone", "--only", "main-planned", "--modes", "light")
            self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
            self.assertNotIn("Landscape", next(c for c in log if c.startswith("xcodebuild")))
            self.assertFalse(m["landscape"])

    def test_a_blinking_cursor_does_not_make_the_screen_unstable(self):
        p, m, _ = self.iphone("--modes", "light", "--wait", "5", env={"BLINK": "1"})  # jede zweite Aufnahme anders
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertTrue(m["shots"][0]["ok"])

    def test_the_app_is_started_cold_once_before_the_first_image(self):
        p, _, log = self.iphone("--modes", "light")
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        launches = [c for c in log if " launch " in c]
        self.assertNotIn("--screenshot", launches[0])  # Warmstart ohne Bild; erst danach die Zeilen
        self.assertIn("--screenshot", launches[1])

    def test_failed_launch_makes_no_image(self):
        p, m, log = self.iphone("--modes", "light", env={"FAIL_LAUNCH": "1"})
        self.assertEqual(p.returncode, 1)
        self.assertFalse(m["shots"][0]["ok"])
        self.assertTrue(m["shots"][0]["error"].startswith("launch:"))
        for i, c in enumerate(log[:-1]):  # direkt nach einem gescheiterten Start kein Bild (das Home-Bild davor ist erlaubt)
            if " launch " in c:
                self.assertNotIn(" io ", log[i + 1])
        self.assertEqual(os.listdir(self.out), ["manifest.json"])

    def test_crashed_app_shows_the_home_screen_and_makes_no_image(self):
        p, m, _ = self.iphone("--modes", "light", "--wait", "0.3", env={"CRASH": "1"})
        self.assertEqual(p.returncode, 1)
        self.assertIn("App läuft nicht mehr", m["shots"][0]["error"])
        self.assertEqual(os.listdir(self.out), ["manifest.json"])
        self.assertEqual(self.device_state(), ["dark", "extra-large"])

    def test_job_without_process_or_another_app_does_not_count_as_running(self):
        for env in ({"NOPID": "1"}, {"OTHER": "1"}):
            p, m, _ = self.iphone("--modes", "light", env=env)
            self.assertEqual(p.returncode, 1, env)
            self.assertIn("App läuft nicht mehr", m["shots"][0]["error"])

    def test_failed_restore_is_reported_and_app_with_other_bundle_id_is_refused(self):
        p, _, _ = self.iphone("--modes", "light", env={"FAIL_CLEAR": "1"})
        self.assertEqual(p.returncode, 1)
        self.assertIn("nicht zurückgesetzt", p.stderr)
        with open(os.path.join(self.d, "Info.plist"), "wb") as f:
            plistlib.dump({"CFBundleIdentifier": "de.girocrab.app"}, f)
        os.remove(self.log)
        p, _, log = self.iphone("--modes", "light")
        self.assertIn("Bundle-ID", p.stderr)
        self.assertFalse(any(" install " in c for c in log))

    def test_install_failure_still_restores_the_device(self):
        p, _, log = self.iphone(env={"FAIL_INSTALL": "1"})
        self.assertNotEqual(p.returncode, 0)
        self.assertIn("App installieren fehlgeschlagen", p.stderr)
        self.assertFalse(any("status_bar" in c for c in log))  # nie gesetzt, also nichts zu löschen
        self.assertEqual(self.device_state(), ["dark", "extra-large"])


if __name__ == "__main__":
    unittest.main()
