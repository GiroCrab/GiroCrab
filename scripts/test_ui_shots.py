import json, os, plistlib, stat, subprocess, sys, tempfile, unittest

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
      head -c 6000 /dev/zero >> "$5"; printf 'IEND\\256B`\\202' >> "$5";;
  spawn) if [ -n "$NOPID" ]; then printf 'PID\\tStatus\\tLabel\\n-\\t0\\tUIKitApplication:de.girocrab.app.uiaudit[abcd][rb-legacy]\\n'
         elif [ -n "$OTHER" ]; then printf '12\\t0\\tUIKitApplication:de.girocrab.app.uiaudit.beta[abcd]\\n'
         elif [ -f "$STATE/up" ]; then printf '12\\t0\\tUIKitApplication:de.girocrab.app.uiaudit[abcd][rb-legacy]\\n'; fi;;
  status_bar) if [ -n "$FAIL_CLEAR" ] && [ "$4" = clear ]; then echo "clear failed" >&2; exit 1; fi;;
esac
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
        with open(os.path.join(self.d, "Info.plist"), "wb") as f:  # self.d dient auch als Ersatz für GiroCrab.app
            plistlib.dump({"CFBundleIdentifier": "de.girocrab.app.uiaudit"}, f)

    def tearDown(self):
        self.tmp.cleanup()

    def shots(self, *args, env=None):
        e = {"LOG": self.log, "STATE": self.state, "UI_SHOTS_POLL": "0.01",
             "PATH": os.path.join(self.d, "bin") + os.pathsep + os.environ["PATH"], **(env or {})}
        p = subprocess.run([sys.executable, "-I", SCRIPT, *args, "--out", self.out], capture_output=True, text=True, env=e)
        calls = open(self.log).read().splitlines() if os.path.exists(self.log) else []
        manifest = os.path.join(self.out, "manifest.json")
        return p, (json.load(open(manifest)) if os.path.exists(manifest) else None), calls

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
        p, _, log = self.shots("iphone", "--only", "main-sidebar")  # Zeile ohne Startweg
        self.assertEqual(p.returncode, 1)
        self.assertIn("ohne Startweg", p.stderr)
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


class IosTests(Base):
    def iphone(self, *args, env=None):
        return self.shots("iphone", "--app", self.d, "--only", "main-planned", *args, env=env)

    def test_iphone_shoots_with_fixed_status_bar_and_restores_the_device(self):
        p, m, log = self.iphone()
        self.assertEqual(p.returncode, 0, p.stdout + p.stderr)
        self.assertTrue(any("launch U1 de.girocrab.app.uiaudit --demo-seed --view geplant --screenshot /dev/null" in c for c in log))
        self.assertTrue(any("status_bar U1 override --time 9:41" in c for c in log))
        self.assertEqual((m["device"], [s["pixels"] for s in m["shots"]]), ("iPhone 17", [[1206, 2622]] * 2))
        self.assertTrue(log[-1].endswith("status_bar U1 clear") or any(c.endswith("status_bar U1 clear") for c in log))
        self.assertEqual(self.device_state(), ["dark", "extra-large"])  # wie vor dem Lauf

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
