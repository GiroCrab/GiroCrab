#!/usr/bin/env python3
"""Screenshot-Inventar der Hauptscreens (aus `docs/ui-screens.tsv`) für UI-Reviews. Lokal, nicht für CI.

  python3 -I scripts/ui-shots.py macos|iphone|ipad [--out DIR] [--modes light,dark] [--only VIEW]
      macos:         [--bin PFAD zu GiroCrabMac] [--width 1440] [--height 900]
      iphone, ipad:  [--device NAME|UDID] [--app PFAD zu GiroCrab.app, sonst wird gebaut] [--wait 40]

Je Zeile mit Startweg und je Modus ein Bild `<kind>-<view>-<mode>.png`; `manifest.json` führt alle Bilder des Ordners
(Rang, Quelle, Startargumente, Maße in Pixeln, Build, Commit, Gerät). Ein Lauf mit `--only` ersetzt nur seine Einträge.
Exit 1, wenn ein Bild fehlt oder keine Zeile passt. Zeilen ohne Startweg (Sidebar, mobile Einstellungen) stehen im
Manifest unter `skipped`: sie decken die XCUITests ab.
macOS: `--screenshot` blendet Demo-Hinweise und Mitteilungen aus; Hauptfenster haben feste Größe (sonst gilt die
gemerkte Position). iPhone/iPad (Simulator): eigene Bundle-ID (`de.girocrab.app.uiaudit`), feste Statusleiste (9:41),
Textgröße „large“; Darstellung und Textgröße werden zurückgesetzt, die Statusleiste wird zurückgesetzt (ein schon gesetzter
Override geht dabei verloren), auch nach Fehler oder Abbruch; schlägt das fehl, endet der Lauf mit Exit 1.
Ein iOS-Bild gilt erst, wenn die App gestartet ist und der Bildschirm zweimal hintereinander gleich aussieht und die
App danach noch läuft (abgestürzt = kein Bild). Der Simulator bleibt danach gestartet. Ein Abbruch mit Strg-C kann ein
veraltetes manifest.json hinterlassen.
"""
import argparse, datetime, json, os, plistlib, re, shutil, struct, subprocess, sys, tempfile, time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PNG_END = b"IEND\xaeB`\x82"
MIN_BYTES = 5000  # kleiner = leeres oder abgebrochenes Bild
APP_ID = "de.girocrab.app.uiaudit"
TABLE_NAME = {"macos": "macos", "iphone": "ios", "ipad": "ipados"}
DEVICES = {"iphone": "iPhone 17", "ipad": "iPad Pro 11-inch (M5)"}
MODES = ("light", "dark")
POLL = float(os.environ.get("UI_SHOTS_POLL", "2"))  # Sekunden zwischen zwei Aufnahmen beim Warten (Tests: kurz)


def run(cmd, timeout=120, **kw):
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, **kw)
    except subprocess.TimeoutExpired:
        return subprocess.CompletedProcess(cmd, 124, "", "timeout")


def simctl(*a, **kw):
    return run(["xcrun", "simctl", *a], **kw)


def last_line(p):
    text = (p.stderr.strip() or p.stdout.strip())
    return text.splitlines()[-1] if text else ""


def good(png):
    if not os.path.exists(png) or os.path.getsize(png) <= MIN_BYTES or png_size(png) is None:
        return False
    with open(png, "rb") as f:
        f.seek(-8, os.SEEK_END)
        return f.read(8) == PNG_END  # abgebrochene Datei: Ende fehlt


def png_size(png):
    with open(png, "rb") as f:
        head = f.read(24)
    return list(struct.unpack(">II", head[16:24])) if head[:8] == b"\x89PNG\r\n\x1a\n" else None


def rows(platform):
    out = subprocess.run([sys.executable, "-I", os.path.join(ROOT, "scripts/ui-screens.py"), "list",
                          "--platform", TABLE_NAME[platform], "--json"], capture_output=True, text=True, check=True).stdout
    return json.loads(out)


def retry(attempt, png, tries=3):
    err = ""
    for _ in range(tries):
        if os.path.exists(png):
            os.remove(png)
        err = attempt()
        if not err and good(png):
            return ""
    return err or "kein Bild"


def shoot_macos(binary, launch, extra, png):
    def attempt():
        p = run([binary] + launch + extra + ["--screenshot", png], timeout=90)
        return last_line(p) or f"Exit {p.returncode}" if p.returncode else ""
    return retry(attempt, png)


def app_running(udid):
    """True/False nach `launchctl list` (Zeile `<PID>\t0\tUIKitApplication:<Bundle-ID>[…]`); None, wenn die Abfrage scheitert."""
    p = simctl("spawn", udid, "launchctl", "list")
    if p.returncode:
        return None
    return re.search(r"^\d+\t\S+\tUIKitApplication:" + re.escape(APP_ID) + r"\[", p.stdout, re.M) is not None


def shoot_ios(udid, launch, png, wait):
    def attempt():
        simctl("terminate", udid, APP_ID)
        p = simctl("launch", udid, APP_ID, *launch, "--screenshot", "/dev/null",
                   env={**os.environ, "SIMCTL_CHILD_GIROCRAB_DEMO_SEED": "1"})
        if p.returncode:
            return "launch: " + last_line(p)  # kein Bild von einem App-Start, der nicht geklappt hat
        # Warten, bis zwei Aufnahmen hintereinander gleich sind (App geladen, nicht mehr im Startbild)
        prev, deadline, probe = None, time.time() + wait, f"{png}.probe{os.getpid()}"
        try:
            while time.time() < deadline:
                time.sleep(POLL)
                if simctl("io", udid, "screenshot", probe).returncode == 0 and good(probe):
                    with open(probe, "rb") as f:
                        cur = f.read()
                    if cur == prev:
                        if app_running(udid) is False:  # nicht prüfbar (None) blockiert nichts
                            return "App läuft nicht mehr (abgestürzt?)"
                        os.replace(probe, png)
                        return ""
                    prev = cur
        finally:
            if os.path.lexists(probe):
                os.remove(probe)
        return "Bildschirm wurde nicht stabil"
    return retry(attempt, png)


def find_device(wanted):
    p = simctl("list", "devices", "available", "-j")
    for runtime, ds in json.loads(p.stdout or "{}").get("devices", {}).items():
        for d in ds:
            if wanted in (d["udid"], d["name"]):
                return d["udid"], d["name"], runtime.rsplit(".", 1)[-1]
    sys.exit(f"Simulator '{wanted}' nicht gefunden (`xcrun simctl list devices available`, dann --device)")


def need(p, what):
    if p.returncode:
        sys.exit(f"{what} fehlgeschlagen: {last_line(p)}")


def build_app(udid, tmp):
    p = run(["xcodebuild", "-quiet", "-project", "GiroCrab.xcodeproj", "-scheme", "GiroCrab", "-destination", f"id={udid}",
             "-derivedDataPath", tmp, f"PRODUCT_BUNDLE_IDENTIFIER={APP_ID}", "CODE_SIGNING_ALLOWED=NO", "build"],
            timeout=3600, cwd=os.path.join(ROOT, "GiroCrabApp/Xcode"))
    if p.returncode:
        sys.exit("xcodebuild fehlgeschlagen:\n" + "\n".join((p.stdout.splitlines() + p.stderr.splitlines())[-15:]))
    return os.path.join(tmp, "Build/Products/Debug-iphonesimulator/GiroCrab.app")


def git(*a):
    return run(["git", "-C", ROOT, *a]).stdout.strip()


def build_info(path):
    if not path or not os.path.exists(path):
        return {}
    return {"path": path, "modified": datetime.datetime.fromtimestamp(os.path.getmtime(path)).isoformat(timespec="seconds")}


def bundle_id(app):
    try:
        with open(os.path.join(app, "Info.plist"), "rb") as f:
            plist = plistlib.load(f)
        return plist.get("CFBundleIdentifier") if isinstance(plist, dict) else None
    except (OSError, plistlib.InvalidFileException, ValueError, AttributeError):
        return None


def prepare_simulator(platform, args, cleanup):
    """Startet den Simulator und stellt ihn für die Aufnahmen ein; `cleanup` bekommt alles, was danach zurückmuss."""
    udid, name, os_ = find_device(args.device or DEVICES[platform])
    boot = simctl("boot", udid)
    if boot.returncode and "current state: booted" not in boot.stderr.lower():
        sys.exit(f"Simulator starten fehlgeschlagen: {last_line(boot)}")
    need(simctl("bootstatus", udid, "-b", timeout=300), "Simulator starten")
    old = {}
    for k in ("appearance", "content_size"):
        p = simctl("ui", udid, k)
        old[k] = p.stdout.strip()
        if p.returncode or not old[k]:  # ohne den alten Wert gäbe es nichts zurückzusetzen
            sys.exit(f"{k} lesen fehlgeschlagen: {last_line(p)}")

    def undo(*cmd):
        def run_it():
            p = simctl(*cmd)
            return f"{' '.join(cmd[:3])}: {last_line(p)}" if p.returncode else ""
        return run_it
    tmp = tempfile.mkdtemp(prefix="girocrab-ui-shots.")
    cleanup.append(lambda: shutil.rmtree(tmp, ignore_errors=True) or "")
    app = args.app or build_app(udid, tmp)
    if bundle_id(app) != APP_ID:
        sys.exit(f"{app}: Bundle-ID muss {APP_ID} sein (sonst startet das Skript eine andere App)")
    need(simctl("install", udid, app, timeout=300), "App installieren")
    # ab hier ändert der Lauf den Simulator: alles Weitere wird danach zurückgesetzt
    cleanup.append(undo("terminate", udid, APP_ID))
    for k, v in old.items():
        cleanup.append(undo("ui", udid, k, v))
    cleanup.append(undo("status_bar", udid, "clear"))  # vor dem Setzen: auch ein Abbruch währenddessen wird zurückgesetzt
    need(simctl("status_bar", udid, "override", "--time", "9:41", "--batteryState", "charged", "--batteryLevel", "100",
                "--cellularBars", "4", "--wifiBars", "3"), "Statusleiste setzen")
    need(simctl("ui", udid, "content_size", "large"), "Textgröße setzen")
    return udid, {"device": name, "os": os_, "udid": udid, "build": build_info(app)}


def capture(platform, args):
    modes = list(dict.fromkeys(args.modes.split(",")))
    if not set(modes) <= set(MODES):
        sys.exit(f"--modes: nur {', '.join(MODES)}")
    all_rows = rows(platform)
    chosen = [r for r in all_rows if not args.only or args.only in (r["view"], f"{r['kind']}-{r['view']}")]
    if not chosen:
        print(f"keine Zeile für {platform} passt zu --only {args.only!r}", file=sys.stderr)
        return 1
    todo = [r for r in chosen if r["launch"]]
    skipped = [f"{r['kind']}-{r['view']}" for r in chosen if not r["launch"]]
    if not todo:
        print(f"keine Zeile mit Startweg passt zu --only {args.only!r} (ohne Startweg: {', '.join(skipped)})", file=sys.stderr)
        return 1
    names = [f"{r['kind']}-{r['view']}" for r in todo]
    for r, name in zip(todo, names):  # Name und Startargumente landen in Dateinamen und Befehlen: nichts Unerwartetes durchlassen
        if not re.fullmatch(r"[A-Za-z0-9]+(-[A-Za-z0-9]+)*", name) or "--screenshot" in r["launch"] or [n.lower() for n in names].count(name.lower()) > 1:
            sys.exit(f"Zeile {name}: Name nur aus Buchstaben, Ziffern und -, einmalig (auch ohne Groß-/Kleinschreibung); Startweg ohne --screenshot")
    out = args.out or os.path.join(ROOT, "build/ui-shots", platform)
    os.makedirs(out, exist_ok=True)
    dirty = bool(git("status", "--porcelain", "--untracked-files=no"))
    commit = git("rev-parse", "--short", "HEAD") + ("+dirty" if dirty else "")
    result, cleanup, problems = [], [], []
    try:
        if platform == "macos":
            binary = args.bin or os.path.join(ROOT, "GiroCrabApp/.build/debug/GiroCrabMac")
            if not os.path.exists(binary):
                sys.exit(f"{binary} fehlt: `swift build -q` in GiroCrabApp/ ausführen")
            info = {"window": [args.width, args.height], "build": build_info(binary)}
        else:
            udid, info = prepare_simulator(platform, args, cleanup)
        for r in todo:
            for mode in modes:
                name = f"{r['kind']}-{r['view']}-{mode}"
                png = os.path.join(out, name + ".png")
                for stale in (png,):  # nichts von einem früheren Lauf als neues Bild gelten lassen
                    if os.path.lexists(stale):
                        os.remove(stale)
                if platform == "macos":
                    size = ["--window-width", str(args.width), "--window-height", str(args.height)] if r["kind"] == "main" else []
                    err = shoot_macos(binary, r["launch"], size + [f"--{mode}"], png)
                elif simctl("ui", udid, "appearance", mode).returncode:
                    err = "Darstellung setzen"
                else:
                    err = shoot_ios(udid, r["launch"], png, args.wait)
                result.append({"name": name, "view": r["view"], "kind": r["kind"], "mode": mode, "rank": r["rank"],
                               "source": r["source"], "launch": r["launch"], "file": name + ".png", "ok": not err,
                               "error": err, "pixels": None if err else png_size(png), "commit": commit,
                               "created": datetime.datetime.now().isoformat(timespec="seconds"),
                               "device": info.get("device", "macOS"), "build": info.get("build")})
                print("ok   " if not err else "FEHLT", name, err, flush=True)
    finally:
        for fn in reversed(cleanup):
            try:
                msg = fn()
            except (Exception, KeyboardInterrupt) as e:  # die übrigen Schritte laufen trotzdem
                msg = repr(e)
            if msg:
                problems.append(msg)
                print(f"WARNUNG: nicht zurückgesetzt: {msg}", file=sys.stderr)
    # Manifest: Einträge früherer Läufe bleiben, solange ihr Bild noch im Ordner liegt
    path = os.path.join(out, "manifest.json")
    kept = []
    if os.path.exists(path):
        with open(path, encoding="utf-8") as f:
            kept = [s for s in json.load(f).get("shots", []) if os.path.exists(os.path.join(out, s["file"]))]
    new = {s["name"] for s in result}
    manifest = {"platform": platform, "repo_commit": commit,
                "created": datetime.datetime.now().isoformat(timespec="seconds"), **info,
                "skipped": [f"{r['kind']}-{r['view']}" for r in all_rows if not r["launch"]],
                "shots": [s for s in kept if s["name"] not in new] + result}
    fd, tmp_manifest = tempfile.mkstemp(prefix="manifest.", suffix=".tmp", dir=out)  # neue Datei: kein Symlink, kein Zweitlauf
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump(manifest, f, indent=1, ensure_ascii=False)
        os.replace(tmp_manifest, path)  # ersetzt einen Symlink am Zielpfad, statt ihm zu folgen
    finally:
        if os.path.lexists(tmp_manifest):
            os.remove(tmp_manifest)
    missing = [s["name"] for s in result if not s["ok"]]
    print(f"{len(result) - len(missing)} von {len(result)} Bildern in {out}"
          + (f"; ohne Startweg: {', '.join(skipped)}" if skipped else ""))
    return 1 if missing or problems else 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("platform", choices=list(TABLE_NAME))
    ap.add_argument("--out")
    ap.add_argument("--modes", default="light,dark")
    ap.add_argument("--only", help="nur diese Zeile: view oder kind-view (z. B. main-documents)")
    ap.add_argument("--bin", help="macOS: Pfad zu GiroCrabMac")
    ap.add_argument("--width", type=int, default=1440)
    ap.add_argument("--height", type=int, default=900)
    ap.add_argument("--device", help="iPhone/iPad: Name oder UDID des Simulators")
    ap.add_argument("--app", help="iPhone/iPad: fertig gebautes GiroCrab.app mit der Bundle-ID " + APP_ID)
    ap.add_argument("--wait", type=float, default=40, help="iPhone/iPad: höchstens so viele Sekunden bis der Bildschirm stabil ist")
    args = ap.parse_args()
    sys.exit(capture(args.platform, args))


if __name__ == "__main__":
    main()
