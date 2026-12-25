#!/usr/bin/env python3
"""Screenshot-Inventar der Hauptscreens (aus `docs/ui-screens.tsv`) für UI-Reviews. Lokal, nicht für CI.

  python3 -I scripts/ui-shots.py macos|ipad|iphone [--out DIR] [--modes light,dark] [--only VIEW] [--rank N] [--arg ARG ...]
      macos:         [--bin PFAD zu GiroCrabMac] [--width 1440] [--height 900]
      ipad, iphone:  [--device NAME|UDID] [--app PFAD zu GiroCrab.app, sonst wird gebaut] [--orientation landscape|portrait] [--wait 40]

  python3 -I scripts/ui-shots.py index [DIR ...] [--out index.html]
  python3 -I scripts/ui-shots.py pdf [DIR ...] [--out datei.pdf] [--max-px N] [--quality N]
  python3 -I scripts/ui-shots.py serve [--port 8765] [--open] [--dir DIR] [--bin PFAD] [--device NAME] [--app PFAD]
  python3 -I scripts/ui-shots.py compare VORHER NACHHER [--out compare.html] [--all]
  python3 -I scripts/ui-shots.py site [--ios] [--out DIR]   # Werbe-Screenshots (README, girocrab.de): scripts/site_shots.py

`--arg` hängt Startargumente an jede Zeile an (z. B. `--arg=--surface-style --arg=neutral`) und steht im Manifest.
`serve` zeigt die Seite unter http://127.0.0.1:PORT/ (nur lokal; `--open` öffnet sie im Browser; per Doppelklick auf
`scripts/ui-shots.command` startet alles in einem Schritt) und startet über Knöpfe auf der Seite die Läufe für macOS,
iPhone und iPad mit Fortschrittsanzeige; `--bin`, `--device` und `--app` gelten für diese Läufe. Es läuft höchstens ein
Lauf, die Seite kann ihn abbrechen (wie Strg-C). Anfragen mit fremdem Host oder Origin werden abgewiesen.
`pdf` schreibt ein Review-PDF (nur macOS: `sips` wandelt die Bilder in JPEG): je Screen eine Seite 1600 × 900 pt,
oben hell, unten dunkel, die Plattformen nebeneinander, kein Umbruch mitten in einer Zeile. Es ist eine Datei zum
Hochladen. Ohne Angaben entstehen zwei Dateien (`review.pdf` hochauflösend, `review-klein.pdf` klein), mit `--out`,
`--max-px` oder `--quality` eine eigene. Auf der Seite von `serve` gibt es dafür den Knopf „Review-PDF“: er schreibt `review.pdf` (hochauflösend, ~53 MB, für
Gemini bis 100 MB) und `review-klein.pdf` (~19 MB, für die GitHub-Discussion bis 25 MB) in den Bilderordner.
`index` schreibt eine HTML-Seite mit allen Bildern der Ordner (Standard: `build/ui-shots/*`), nach Rang sortiert, hell
und dunkel nebeneinander. `compare` stellt zwei Läufe (Ordner mit `manifest.json`) gegenüber, z. B. `main` und ein Branch,
je ein Lauf mit `--out`; ohne `--all` nur Bilder, die sich unterscheiden. Beide Seiten verlinken die Bilder relativ.

Je Zeile mit Startweg und je Modus ein Bild `<kind>-<view>-<mode>.png`; `manifest.json` führt alle Bilder des Ordners
(Rang, Quelle, Startargumente, Maße in Pixeln, Build, Commit, Gerät). Ein Lauf mit `--only` ersetzt nur seine Einträge.
Exit 1, wenn ein Bild fehlt oder keine Zeile passt. Zeilen ohne Startweg (Sidebar, mobile Einstellungen) stehen im
Manifest unter `skipped`: sie decken die XCUITests ab.
macOS: `--screenshot` blendet Demo-Hinweise und Mitteilungen aus; Hauptfenster haben feste Größe (sonst gilt die
gemerkte Position), eigene Fenster (`--screenshot-window`) die Größe aus ihrem Startweg.
iPhone/iPad (Simulator): eigene Bundle-ID (`de.girocrab.app.uiaudit`), feste Statusleiste (17:44),
Textgröße „large“; Darstellung und Textgröße werden zurückgesetzt, die Statusleiste wird zurückgesetzt (ein schon gesetzter
Override geht dabei verloren), auch nach Fehler oder Abbruch; schlägt das fehl, endet der Lauf mit Exit 1.
Ein iOS-Bild gilt erst, wenn die App gestartet ist und der Bildschirm zweimal hintereinander gleich aussieht und die
App danach noch läuft (abgestürzt = kein Bild). Der Simulator bleibt danach gestartet. Ein Abbruch mit Strg-C kann ein
veraltetes manifest.json hinterlassen.
"""
import argparse, datetime, hashlib, html, http.server, importlib.util, json, os, plistlib, re, shutil, struct, signal, subprocess, sys, tempfile, threading, time, urllib.parse, zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PNG_END = b"IEND\xaeB`\x82"
MIN_BYTES = 5000  # kleiner = leeres oder abgebrochenes Bild
APP_ID = "de.girocrab.app.uiaudit"
TABLE_NAME = {"macos": "macos", "ipad": "ipados", "iphone": "ios"}  # Reihenfolge: auch die der Läufe und der Spalten
DEVICES = {"ipad": "iPad Pro 11-inch (M5)", "iphone": "iPhone 17"}
MODES = ("light", "dark")
PLAT_NAME = {"macos": "macOS", "ipad": "iPad", "iphone": "iPhone"}
MODE_NAME = {"light": "hell", "dark": "dunkel"}
KIND_NAME = {"main": "Hauptscreens", "settings": "Einstellungen", "sheet": "Dialoge", "helper": "Hilfsmittel", "state": "Zustände"}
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
        # Warten, bis eine Aufnahme einer der beiden vorigen gleicht (App geladen, nicht mehr im Startbild;
        # ein blinkender Cursor hat nur zwei Zustände, also trifft das spätestens bei der dritten Aufnahme zu)
        seen, deadline, probe = [], time.time() + wait, f"{png}.probe{os.getpid()}"
        try:
            while time.time() < deadline:
                time.sleep(POLL)
                if simctl("io", udid, "screenshot", probe).returncode == 0 and good(probe):
                    with open(probe, "rb") as f:
                        cur = f.read()
                    if cur in seen[-2:]:
                        if app_running(udid) is False:  # nicht prüfbar (None) blockiert nichts
                            return "App läuft nicht mehr (abgestürzt?)"
                        os.replace(probe, png)
                        return ""
                    seen.append(cur)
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


# Querformat: nur im Bild-Build erlaubt der iPad-Build keine anderen Ausrichtungen, die App selbst bleibt unverändert.
# Ohne UIRequiresFullScreen: damit liefert simctl ein Querformat-Bild; mit läge der Inhalt gedreht im Hochformat-Bild, und die Symbolleiste überdeckte die Statusleiste.
LANDSCAPE = ["INFOPLIST_KEY_UISupportedInterfaceOrientations_iPad=UIInterfaceOrientationLandscapeLeft UIInterfaceOrientationLandscapeRight"]


def build_app(udid, tmp, landscape=False):
    p = run(["xcodebuild", "-quiet", "-project", "GiroCrab.xcodeproj", "-scheme", "GiroCrab", "-destination", f"id={udid}",
             "-derivedDataPath", tmp, f"PRODUCT_BUNDLE_IDENTIFIER={APP_ID}", "CODE_SIGNING_ALLOWED=NO",
             *(LANDSCAPE if landscape else []), "build"],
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


def app_landscape(app):
    """Erlaubt die fertig gebaute App auf dem iPad nur Querformat? Das Manifest nennt, was sie tatsächlich nutzt."""
    try:
        with open(os.path.join(app, "Info.plist"), "rb") as f:
            plist = plistlib.load(f)
        o = plist.get("UISupportedInterfaceOrientations~ipad") or plist.get("UISupportedInterfaceOrientations") or []
        return bool(o) and all(str(x).startswith("UIInterfaceOrientationLandscape") for x in o)
    except (OSError, plistlib.InvalidFileException, ValueError, AttributeError):
        return False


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
    landscape = platform == "ipad" and args.orientation == "landscape"  # iPhone bleibt hoch
    app = args.app or build_app(udid, tmp, landscape)
    if args.app and platform == "ipad":
        landscape = app_landscape(app)  # eine fertige App behält ihre Ausrichtung: `--orientation` gilt nur fürs Bauen
    if bundle_id(app) != APP_ID:
        sys.exit(f"{app}: Bundle-ID muss {APP_ID} sein (sonst startet das Skript eine andere App)")
    need(simctl("install", udid, app, timeout=300), "App installieren")
    # ab hier ändert der Lauf den Simulator: alles Weitere wird danach zurückgesetzt
    cleanup.append(undo("terminate", udid, APP_ID))
    # Der erste Start nach dem Installieren dauert lange; das Startbild stünde im ersten Bild, weil zwei gleiche Aufnahmen als „fertig“ gelten
    if simctl("launch", udid, APP_ID, "--demo-seed").returncode == 0:
        time.sleep(5 * POLL)
    simctl("terminate", udid, APP_ID)
    for k, v in old.items():
        cleanup.append(undo("ui", udid, k, v))
    cleanup.append(undo("status_bar", udid, "clear"))  # vor dem Setzen: auch ein Abbruch währenddessen wird zurückgesetzt
    need(simctl("status_bar", udid, "override", "--time", "17:44", "--batteryState", "charged", "--batteryLevel", "100",
                "--cellularBars", "4", "--wifiBars", "3"), "Statusleiste setzen")
    need(simctl("ui", udid, "content_size", "large"), "Textgröße setzen")
    return udid, {"device": name, "os": os_, "udid": udid, "landscape": landscape, "build": build_info(app)}


def pane_selection(platform, r):
    """Buchungslisten mit Inspektor-Spalte (macOS, iPad) zeigen immer dieselbe Buchung darin, nicht je nach Plattform eine oder keine.
    Auf dem iPhone öffnete `--pick` den Inspektor als Sheet über der Liste, dort bleibt es ohne."""
    if platform in ("macos", "ipad") and r["kind"] == "main" and r["focus"] in ("list", "header") and "--pick" not in r["launch"]:
        return ["--pick", "rewe"]
    return []


def capture(platform, args):
    modes = list(dict.fromkeys(args.modes.split(",")))
    if not set(modes) <= set(MODES):
        sys.exit(f"--modes: nur {', '.join(MODES)}")
    all_rows = [r for r in rows(platform) if r["rank"] <= args.rank]
    chosen = [r for r in all_rows if not args.only or args.only in (r["view"], f"{r['kind']}-{r['view']}")]
    if not chosen:
        print(f"keine Zeile für {platform} passt zu --only {args.only!r}", file=sys.stderr)
        return 1
    todo = [dict(r, launch=r["launch"] + pane_selection(platform, r) + args.arg) if r["launch"] else r for r in chosen if r["launch"]]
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
                    own_size = r["kind"] == "settings" or "--window-width" in r["launch"]  # eigenes Fenster: Größe steht im Startweg
                    size = [] if own_size else ["--window-width", str(args.width), "--window-height", str(args.height)]
                    err = shoot_macos(binary, r["launch"], size + [f"--{mode}"], png)
                elif simctl("ui", udid, "appearance", mode).returncode:
                    err = "Darstellung setzen"
                else:
                    err = shoot_ios(udid, r["launch"], png, args.wait)
                result.append({"name": name, "view": r["view"], "title": r["title"], "kind": r["kind"], "focus": r["focus"] if platform == "macos" and r["kind"] == "main" else "window", "mode": mode, "rank": r["rank"],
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
    kept, prev_full = [], None
    if os.path.exists(path):
        with open(path, encoding="utf-8") as f:
            current = {f"{r['kind']}-{r['view']}" for r in rows(platform)}  # Zeilen, die es nicht mehr gibt, fallen heraus
            before = json.load(f)
            prev_full = before.get("full_run")
            kept = [s for s in before.get("shots", []) if os.path.exists(os.path.join(out, s["file"])) and f"{s['kind']}-{s['view']}" in current]
    new = {s["name"] for s in result}
    now = datetime.datetime.now().isoformat(timespec="seconds")
    # „vollständig“: alle Zeilen mit Startweg, beide Darstellungen, ohne Zusatzargumente, kein Bild fehlt
    full = not args.only and args.rank == 3 and set(modes) == set(MODES) and not args.arg and all(x["ok"] for x in result)
    manifest = {"platform": platform, "repo_commit": commit,
                "created": now, "full_run": {"created": now, "commit": commit} if full else prev_full, **info,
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


# Ausschnitte des macOS-Hauptfensters (1440 × 900) als Anteile x, y, Breite, Höhe; Näherung für das Standardlayout
FOCUS = {"sidebar": (0, 0, .23, 1), "list": (.228, .04, .762, .96), "header": (.228, .04, .762, .593), "inspector": (.775, .04, .225, .96)}

# Seiten, auf denen nur ein Teil des Bildes zählt (die Seitenleiste ohne den Rest rechts): Ausschnitt je Plattform, Anteile x, y, Breite, Höhe
PDF_CROP = {"sidebar": {"macos": FOCUS["sidebar"], "ipad": (0, 0, .265, 1)}}

PAGE = """<!doctype html><html lang="de"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><link rel="icon" href="data:,"><title>%s</title>
<style>:root{--bg:#f4f5f7;--fg:#1d2026;--mut:#5d6470;--card:#fff;--line:#d9dce2;--sec:#dde1e8;--secl:#98a1af;--bad:#b3261e;--acc:#1f6feb}
@media(prefers-color-scheme:dark){:root{--bg:#0d1016;--fg:#e5e7eb;--mut:#9ca3af;--card:#171a21;--line:#384152;--sec:#171a21;--secl:#384152;--bad:#f87171;--acc:#6ea8ff}}
body{font:14px system-ui;margin:0 16px 40px;background:var(--bg);color:var(--fg)}h1{font-size:20px}h2{font-size:16px;margin:28px 0 4px;scroll-margin-top:var(--top,120px)}
.row{display:flex;gap:12px;align-items:flex-start;justify-content:center;margin:6px 0 14px}figure{margin:0;min-width:0;--fl:var(--r);flex:var(--fl) 1 0;max-width:calc(var(--fl) * (100vh - var(--top,160px) - 130px))}
.cw{display:block}.scr:not([data-k="main"]) figure:not(.ph)[data-pl="macos"]{--fl:calc(var(--r) * var(--ph) / 834)}body.crop figure[data-f]{--fl:var(--rc)}body.crop figure[data-f] .cw{overflow:hidden;aspect-ratio:var(--rc)}
body.crop figure[data-f] .cw img{width:calc(100%% / var(--wf));max-width:none;margin-left:calc(-100%% * var(--x) / var(--wf));margin-top:calc(-100%% * var(--y) / var(--wf) / var(--r))}figcaption{font-size:12px;color:var(--mut)}
img{width:100%%;height:auto;border:1px solid var(--line);background:#fff;display:block;box-sizing:border-box}.m{color:var(--bad)}.s{color:var(--mut);font-size:12px}
details{margin:8px 0}summary{cursor:pointer}details ul{margin:4px 0;padding-left:20px}.info{display:none;font:11px ui-monospace,monospace;color:var(--mut);overflow-wrap:anywhere}body.showinfo .info{display:block}
#top{position:sticky;top:0;background:var(--bg);z-index:2;padding:8px 0;border-bottom:1px solid var(--line)}
#f,#f2,#f3{display:flex;flex-wrap:wrap;gap:8px 16px;align-items:center}#f2,#f3{margin-top:6px}#f,#f2{row-gap:6px}
.jl a{color:var(--acc);text-decoration:none;display:block;padding:2px 0;break-inside:avoid}.jl a:hover{text-decoration:underline}.jl h3{font-size:11px;margin:8px 0 2px;color:var(--mut);text-transform:uppercase;letter-spacing:.04em;break-after:avoid}.jl{columns:2 220px;column-gap:20px}.jq{font:inherit;padding:4px 8px;border:1px solid var(--line);border-radius:6px;background:var(--bg);color:var(--fg)}.dd.jump .pop{min-width:min(520px,90vw);max-height:70vh;overflow:auto}
.g{display:inline-flex;gap:2px;padding:2px;border-radius:8px;background:var(--card);border:1px solid var(--line)}.g span{font-size:12px;color:var(--mut);padding:4px 6px}
.g button{font:inherit;font-size:12px;padding:4px 10px;border:0;border-radius:6px;background:none;color:var(--fg);cursor:pointer}.g button.on{background:var(--acc);color:#fff}
.dd{position:relative}.dd summary{list-style:none;cursor:pointer;padding:4px 10px;border:1px solid var(--line);border-radius:8px;background:var(--card);font-size:12px}.dd summary::-webkit-details-marker{display:none}
.pop{position:absolute;z-index:6;top:100%%;left:0;margin-top:4px;background:var(--card);border:1px solid var(--line);border-radius:8px;padding:8px 10px;display:flex;flex-direction:column;gap:6px;min-width:300px;box-shadow:0 6px 24px #0005;font-size:13px}
.pop button{font:inherit;text-align:left;padding:5px 8px;border:1px solid var(--line);border-radius:6px;background:none;color:var(--fg);cursor:pointer}.pop button:disabled{opacity:.5;cursor:default}.pop label{display:flex;gap:6px;align-items:center}.pop hr{width:100%%;border:0;border-top:1px solid var(--line);margin:2px 0}.tg{display:inline-flex;gap:6px;align-items:center;padding:4px 10px;border:1px solid var(--line);border-radius:8px;background:var(--card);font-size:12px;cursor:pointer}.reset{order:99;margin-left:auto;font-size:15px;line-height:1;padding:4px 9px;border:1px solid var(--line);border-radius:8px;background:none;color:var(--fg);cursor:pointer}.cancel{order:98;font-size:12px;border:1px solid var(--bad);color:var(--bad);background:none;border-radius:6px;cursor:pointer}

h1.pt{font-size:18px;margin:14px 0 2px}section>h1{font-size:15px;margin:18px 0 0}h3.grp{font-size:12px;text-transform:uppercase;letter-spacing:.06em;color:var(--mut);margin:26px 0 4px;padding-bottom:4px;border-bottom:1px solid var(--line)}
.scr{background:var(--sec);border:1px solid var(--secl);border-radius:12px;padding:2px 14px 4px;margin:12px 0}.scr h2{margin:12px 0 4px}.rk{font-size:11px;font-weight:400;color:var(--mut);border:1px solid var(--line);border-radius:10px;padding:0 7px;margin-left:4px;vertical-align:middle}
button:focus-visible,summary:focus-visible,input:focus-visible,a:focus-visible{outline:2px solid var(--acc);outline-offset:2px}.reset:disabled{opacity:.45;cursor:default}.dd summary.dirty{border-color:var(--acc);color:var(--acc)}
@media(max-width:760px){.row{flex-direction:column;align-items:stretch}figure{max-width:none!important;flex:none}.pop{min-width:min(300px,86vw)}}
figure.ph{--fl:.9}.phb{border:1px dashed var(--line);border-radius:8px;padding:26px 14px;text-align:center;color:var(--mut);font-size:13px;min-height:110px;display:flex;align-items:center;justify-content:center;box-sizing:border-box}
[hidden]{display:none!important}
body.nat .row{flex-wrap:wrap}body.nat figure{flex:none!important;max-width:none!important;width:calc(var(--pw) * 1px)}body.nat.crop figure[data-f]{width:calc(var(--pw) * var(--cw) * 1px)}
#st{font-size:13px;color:var(--mut)}#st:not(:empty){margin-top:4px}.old{color:var(--bad)}#stand{margin:6px 0 0}.re{font-size:12px;border:1px solid var(--line);border-radius:6px;background:none;color:var(--acc);cursor:pointer;padding:0 6px}
#box{position:fixed;inset:0;background:#000;display:none;flex-direction:column;align-items:center;justify-content:center;gap:8px;cursor:zoom-out;z-index:5}
#strip{display:flex;gap:12px;align-items:flex-start;justify-content:center}#strip img{max-height:84vh;width:auto;object-fit:contain;border:0}#box.on{display:flex}#stack{position:relative;cursor:default}#stack img{max-width:96vw;max-height:84vh;width:auto;border:0}
#stack img+img{position:absolute;inset:0;width:100%%;height:100%%}#box div{color:#fff;font-size:13px}#cur{width:min(480px,80vw)}</style>
<div id="box"><div id="strip" hidden></div><div id="stack"><img alt=""><img alt=""></div><input id="cur" type="range" min="0" max="100" value="50" hidden><div id="cap"></div></div>
<header id="top"><nav id="f"></nav><nav id="f2"></nav><nav id="f3"></nav><div id="st"></div></header>
<h1 class="pt">%s</h1>
%s
<script>
const PC=String.fromCharCode(37),strip=document.getElementById("strip"),box=document.getElementById("box"),imgs=box.querySelectorAll("#stack img"),cap=document.getElementById("cap"),cur=document.getElementById("cur"),bar=document.getElementById("f"),bar2=document.getElementById("f2"),bar3=document.getElementById("f3");
const all=[...document.querySelectorAll(".scr")],secs=[...document.querySelectorAll("section[data-p]")],figs=[...document.querySelectorAll("figure[data-m]")],sbs=document.getElementById("sbs");
const st={p:"",r:new Set([1,2,3]),m:"light",i:"",z:"",c:"",v:"plat",view:"split",pl:""};
const resets=[];let jq,jl,rbtn,v0="plat";
function seg(label,opts,key,init){const g=document.createElement("div");g.className="g";g.setAttribute("role","group");g.setAttribute("aria-label",label);const l=document.createElement("span");l.textContent=label;g.append(l);
const mark=()=>[...g.querySelectorAll("button")].forEach((x,i)=>{const on=String(opts[i][0])===String(st[key]);x.className=on?"on":"";x.setAttribute("aria-pressed",on)});
opts.forEach(([v,t])=>{const b=document.createElement("button");b.textContent=t;b.onclick=()=>{st[key]=v;mark();apply()};g.append(b)});st[key]=init;mark();bar.append(g);resets.push(()=>{st[key]=init;mark()});return g}
if(sbs){v0=secs.length>1?"sbs":"plat";seg("Ansicht",[["sbs","nebeneinander"],["plat","je Plattform"]],"v",v0)}
{const g=seg("Plattform",[["","alle"],["macos","macOS"],["ipad","iPad"],["iphone","iPhone"]],"p","");
g.querySelectorAll("button").forEach((b,i)=>{const n=["","macos","ipad","iphone"][i];if(n&&!secs.some(e=>e.dataset.p===n)){b.disabled=true;b.style.opacity=".45";b.title="noch keine Bilder: oben bei Neu erzeugen starten"}})}
seg("Modus",[["light","hell"],["dark","dunkel"],["","beide"]],"m","light");
function menu(label,host){const d=document.createElement("details");d.className="dd";const sm=document.createElement("summary");sm.textContent=label;const b=document.createElement("div");b.className="pop";d.append(sm,b);(host||bar2).append(d);return b}
document.addEventListener("click",e=>document.querySelectorAll("details.dd[open]").forEach(d=>{if(!d.contains(e.target))d.open=false}));
function chk(parent,label,on,fn,hint){const l=document.createElement("label");const c=document.createElement("input");c.type="checkbox";c.checked=on;c.onchange=()=>{fn(c.checked);apply()};resets.push(()=>{c.checked=on;fn(on)});l.append(c," "+label);if(hint)l.title=hint;if(parent===bar2)l.className="tg";parent.append(l)}
if(document.querySelector("figure[data-f]"))chk(bar2,"nur Ausschnitt",false,on=>st.c=on?"crop":"","Schneidet das macOS-Bild auf den Bereich zu, um den es geht (z. B. nur die Buchungsliste), und lässt Seitenleiste, Werkzeugleiste und Reiter weg. Aus: das ganze Fenster.");
chk(bar2,"Originalgröße",false,on=>st.z=on?"nat":"","Originalgröße statt Fensterbreite");
chk(bar2,"Technische Details",false,on=>st.i=on?"info":"","ID, Quelle und Startweg unter jedem Screen");
{const rb=document.createElement("button");rb.textContent="↺";rb.className="reset";rb.title="Zurücksetzen: alle Anzeige-Einstellungen auf den Startzustand";rb.setAttribute("aria-label","Zurücksetzen");rb.onclick=()=>{resets.forEach(f=>f());apply()};bar2.append(rb);rbtn=rb}
{const jp=menu("Springen zu ▾",bar3);jp.closest("details").classList.add("jump");jq=document.createElement("input");jq.type="search";jq.placeholder="Screen suchen …";jq.className="jq";jq.oninput=nav;jl=document.createElement("div");jl.className="jl";jp.append(jq,jl);
jp.closest("details").addEventListener("toggle",e=>{if(e.target.open){jq.value="";nav();jq.focus()}})}
function apply(){const side=st.v==="sbs";secs.forEach(e=>e.hidden=side||(!!st.p&&e.dataset.p!==st.p));if(sbs)sbs.hidden=!side;all.forEach(e=>e.hidden=!st.r.has(+e.dataset.r));
document.body.classList.toggle("showinfo",!!st.i);document.body.classList.toggle("nat",!!st.z);document.body.classList.toggle("crop",!!st.c);
figs.forEach(f=>f.hidden=(!!st.m&&f.dataset.m!==st.m)||(!!st.p&&!!f.dataset.pl&&f.dataset.pl!==st.p));document.querySelectorAll(".row").forEach(r=>r.hidden=!!st.m&&!!r.dataset.m&&r.dataset.m!==st.m);if(typeof nav==="function")nav();
const dirty=st.z||st.i||st.p||st.m!=="light"||st.v!==v0||(!!st.c);
if(rbtn)rbtn.disabled=!dirty;
document.querySelectorAll(".grp").forEach(h=>{h.hidden=![...h.parentElement.querySelectorAll('.scr[data-k="'+h.dataset.k+'"]')].some(e=>!e.hidden)})}
const shown=()=>all.filter(e=>!e.closest("[hidden]"));
function nav(){if(!jl)return;const q=jq.value.trim().toLowerCase(),names={main:"Hauptscreens",settings:"Einstellungen",sheet:"Dialoge",helper:"Hilfsmittel",state:"Zustände"};jl.replaceChildren();
Object.keys(names).forEach(k=>{const es=shown().filter(e=>e.dataset.k===k&&(!q||e.querySelector("h2").firstChild.textContent.toLowerCase().includes(q)));if(!es.length)return;const h=document.createElement("h3");h.textContent=names[k];jl.append(h);
es.forEach(e=>{const a=document.createElement("a");a.href="#"+e.id;a.textContent=e.querySelector("h2").firstChild.textContent;a.onclick=()=>{jl.closest("details").open=false};jl.append(a)})});
document.documentElement.style.setProperty("--top",document.getElementById("top").offsetHeight+12+"px")}
apply();
let sc=null,mode="light";
function pick(s,m,extra){const q='figure[data-m="'+m+'"]'+extra+" img";return s.querySelector(q)}
function pair(s,m){const pl=st.pl?'[data-pl="'+st.pl+'"]':"",one=s.querySelector('figure[data-m="'+m+'"]:not([data-s])'+pl+" img")||s.querySelector('figure[data-m="'+m+'"]:not([data-s]) img');
return{before:pick(s,m,'[data-s="before"]'),after:pick(s,m,'[data-s="after"]'),one}}
const modes=s=>[...new Set([...s.querySelectorAll("figure[data-m]")].map(f=>f.dataset.m))];
function render(){const side=!!sc.closest("#sbs"),pr=pair(sc,mode),cmp=!side&&!!(pr.before||pr.after),v=cmp?st.view:"after";
document.getElementById("stack").hidden=side;strip.hidden=!side;cur.hidden=side||!(cmp&&v==="split");
if(side){strip.replaceChildren();const fs=[...sc.querySelectorAll('figure[data-m="'+mode+'"]')].filter(f=>(!st.p||f.dataset.pl===st.p)&&f.querySelector("img"));  /* der Modus-Filter gilt hier nicht: Pfeiltasten vergleichen hell und dunkel */
fs.forEach(f=>{const i=document.createElement("img");i.title=f.dataset.pl;i.style.maxWidth="none";i.onload=fit;i.src=f.querySelector("img").src;strip.append(i)});
cap.textContent=sc.querySelector("h2").textContent+" · "+({light:"hell",dark:"dunkel"}[mode]||mode)+" · "+fs.map(f=>f.dataset.pl).join(" | ")+"   ← → hell/dunkel · ↑ ↓ Screen · Esc zu"}
else{const a=pr.before||pr.one,b=pr.after||pr.one;imgs[0].src=(a||b||{}).src||"";imgs[1].src=(b||a||{}).src||"";
const f=cmp?null:sc.querySelector('figure[data-m="'+mode+'"]'+(st.pl?'[data-pl="'+st.pl+'"]':"")+":not([data-s])"),stack=document.getElementById("stack"),cs=f&&st.c&&f.dataset.f?getComputedStyle(f):null;
imgs.forEach(i=>{["position","left","top","right","bottom","width","height","maxWidth","maxHeight"].forEach(k=>i.style[k]="")});stack.style.cssText="";
if(cs){const g=n=>parseFloat(cs.getPropertyValue(n)),rc=g("--rc"),x=g("--x"),y=g("--y"),wf=g("--wf"),r=g("--r");
stack.style.overflow="hidden";stack.style.aspectRatio=String(rc);stack.style.width="min(96vw, calc(84vh * "+rc+"))";
imgs.forEach(i=>{i.style.position="absolute";i.style.right="auto";i.style.bottom="auto";i.style.maxWidth="none";i.style.maxHeight="none";i.style.width=(100/wf)+PC;i.style.height="auto";i.style.left=(-x/wf*100)+PC;i.style.top=(-y*rc/(wf*r)*100)+PC})}
imgs[0].style.visibility=v==="after"&&cmp?"hidden":"visible";imgs[1].style.display=(cmp&&v==="before")||!cmp?"none":"block";
imgs[1].style.clipPath=v==="split"?"inset(0 0 0 "+cur.value+PC+")":"none";
const pl=sc.closest("section[data-p]");cap.textContent=(pl?pl.dataset.p+" · ":"")+sc.querySelector("h2").textContent+" · "+({light:"hell",dark:"dunkel"}[mode]||mode)+(cmp?" · "+{before:"vorher",split:"Split",after:"nachher"}[v]:"")+"   ← → hell/dunkel · ↑ ↓ Screen"+(cmp?" · 1 2 3 vorher/Split/nachher":"")+" · Esc zu"}
box.classList.add("on")}
function fit(){const l=[...strip.children].filter(i=>i.naturalHeight);if(!l.length)return;const r=l.reduce((a,i)=>a+i.naturalWidth/i.naturalHeight,0),h=Math.min(innerHeight*0.84,(innerWidth*0.94-12*l.length)/r);l.forEach(i=>i.style.height=h+"px")}
function open(s,m,pl){sc=s;mode=m;st.pl=pl||"";render()}
cur.oninput=render;
function step(d){const l=modes(sc);let j=l.indexOf(mode)+d;if(j<0)j=l.length-1;if(j>=l.length)j=0;mode=l[j];render()}
function jump(d){const l=shown(),i=l.indexOf(sc)+d;if(i<0||i>=l.length)return;sc=l[i];if(!modes(sc).includes(mode))mode=modes(sc)[0];render()}
figs.forEach(f=>{if(f.querySelector("img"))f.addEventListener("click",e=>{e.preventDefault();open(f.closest(".scr"),f.dataset.m,f.dataset.pl)})});
box.addEventListener("click",e=>{if(e.target===box)box.classList.remove("on")});
document.addEventListener("keydown",e=>{if(!box.classList.contains("on"))return;
const k={ArrowLeft:()=>step(-1),ArrowRight:()=>step(1),ArrowUp:()=>jump(-1),ArrowDown:()=>jump(1),Escape:()=>box.classList.remove("on"),"1":()=>{st.view="before";render()},"2":()=>{st.view="split";render()},"3":()=>{st.view="after";render()}}[e.key];if(k){e.preventDefault();k()}});
/* Neu erzeugen: nur wenn die Seite von `ui-shots.py serve` kommt */
const J={"Content-Type":"application/json","X-UI-Shots":"1"};let was=false,lastp=null;
function live(s){const stx=document.getElementById("st");
function handle(r){return r.json().then(s=>{if(r.ok||r.status===409)poll(s);else stx.textContent="Nicht gestartet: "+(s.error||("HTTP "+r.status))}).catch(()=>{stx.textContent="Nicht gestartet: keine Antwort vom Server"})}
const g=menu("Neu erzeugen ▾"),note=document.createElement("div");note.className="s";note.textContent="Zeiten auf einem Apple M4 gemessen";g.append(note);
const est={all:"etwa 20 bis 22 Min",macos:"etwa 4 Min",iphone:"etwa 8 Min, beim ersten Mal länger (App wird gebaut)",ipad:"etwa 10 Min, beim ersten Mal länger (App wird gebaut)"},names={all:"Alle drei",macos:"macOS",ipad:"iPad",iphone:"iPhone"};
Object.keys(names).forEach(v=>{const b=document.createElement("button");b.dataset.run=v;b.onclick=()=>{g.parentNode.open=false;fetch("/api/run?platform="+v,{method:"POST",headers:J}).then(handle)};g.append(b)});
const pb=document.createElement("button");pb.textContent="Review-PDF";pb.className="pdfb";pb.title="Eine Datei zum Hochladen: je Screen eine Seite (hell oben, dunkel unten, alle Plattformen nebeneinander)";
pb.onclick=()=>{pb.disabled=true;stx.textContent="PDF wird erzeugt …";fetch("/api/pdf",{method:"POST",headers:J}).then(r=>r.json().then(s=>({ok:r.ok,s}))).then(({ok,s})=>{pb.disabled=false;stx.textContent="";
if(!ok){const m=document.createElement("div");m.className="m";m.textContent="PDF nicht erzeugt: "+(s.error||"unbekannter Fehler");stx.append(m);return}
s.files.forEach((f,i)=>{const a=document.createElement("a");a.href=f.url;a.target="_blank";a.textContent=f.url;stx.append(i?" · ":"",a," ("+f.label+", "+(f.bytes/1048576).toFixed(0)+" MB)")});stx.append(" · "+s.files[0].pages+" Seiten")}).catch(()=>{pb.disabled=false;stx.textContent="PDF nicht erzeugt: keine Antwort vom Server"})};bar2.append(pb);
const c=document.createElement("button");c.textContent="Abbrechen";c.hidden=true;c.className="cancel";c.onclick=()=>fetch("/api/cancel",{method:"POST",headers:J});bar2.append(c);
document.querySelectorAll(".scr").forEach(sc=>{const sec=sc.closest("section[data-p]"),side=sc.id.startsWith("sbs-");if(!sec&&!side)return;
const ps=sec?[sec.dataset.p]:[...new Set([...sc.querySelectorAll("figure[data-pl]")].filter(f=>f.querySelector("img")||/noch nicht erzeugt|fehlgeschlagen/.test(f.textContent)).map(f=>f.dataset.pl))],only=sec?sc.id.slice(sec.dataset.p.length+1):sc.id.slice(4);
ps.forEach(p=>{const b=document.createElement("button");b.textContent="↻ "+(side?names[p]:"neu erzeugen");b.title="nur diesen Screen neu erzeugen ("+names[p]+"), hell und dunkel";b.className="re";b.dataset.run="1";
b.onclick=()=>fetch("/api/run?platform="+p+"&only="+encodeURIComponent(only),{method:"POST",headers:J}).then(handle);sc.querySelector("h2").append(" ",b)})});
function show(s){g.querySelectorAll("button[data-run]").forEach(b=>{const t=(s.took||{})[b.dataset.run];b.textContent=names[b.dataset.run]+" · "+est[b.dataset.run]+(t?" · zuletzt hier "+t+" Min":"")});document.querySelectorAll("[data-run]").forEach(b=>b.disabled=s.running);c.hidden=!s.running;
if(s.running){was=true;if(lastp&&s.platform!==lastp){location.reload();return}lastp=s.platform;stx.textContent=s.done+" von "+s.total+" Bildern · "+s.platform+" · "+s.line}
else if(was&&s.exit===0){stx.textContent="fertig, Seite wird neu geladen";setTimeout(()=>location.reload(),600)}
else if(s.exit){stx.textContent="";const m=document.createElement("div");m.className="m";m.textContent=s.platform+": Lauf endete mit Exit "+s.exit+(s.tail.length?"; letzte Zeilen:":"");const pre=document.createElement("pre");pre.className="s";pre.textContent=s.tail.join("\\n");stx.append(m,pre)}}
window.poll=function(s){show(s);if(s.running)setTimeout(()=>fetch("/api/status").then(r=>r.json()).then(poll),1000);else show(s)};
poll(s)}
if(location.protocol.startsWith("http"))fetch("/api/status").then(r=>r.ok?r.json():null).then(s=>{if(s)live(s)}).catch(()=>{});
</script>
"""


def table_meta():
    out = subprocess.run([sys.executable, "-I", os.path.join(ROOT, "scripts/ui-screens.py"), "list", "--json"], capture_output=True, text=True, check=True).stdout
    return {(r["kind"], r["view"]): r for r in json.loads(out)}


def load(d):
    try:
        with open(os.path.join(d, "manifest.json"), encoding="utf-8") as f:
            m = json.load(f)
    except (OSError, ValueError) as e:
        sys.exit(f"{d}: kein lesbares manifest.json ({e})")
    meta = table_meta()  # Klarname und Ausschnitt gelten immer nach der aktuellen Tabelle, auch für ältere Läufe
    for s in m.get("shots", []):
        r = meta.get((s["kind"], s["view"]))
        if r:
            s["title"] = r["title"]
            s["focus"] = r["focus"] if m.get("platform") == "macos" and s["kind"] == "main" else "window"
        s["old"] = bool(s.get("commit")) and s.get("commit") != m.get("repo_commit")  # Bild stammt von einem anderen Commit als der letzte Lauf
    return m, {s["name"]: s for s in m.get("shots", []) if s.get("ok") and os.path.isfile(os.path.join(d, s["file"]))}


def older(shot):
    return f' · <span class="old" title="Bild von Commit {html.escape(str(shot.get("commit")))}, nicht vom letzten Lauf">älter</span>' if shot.get("old") else ""


def figure(base, d, shot, label, mode, side="", pl=""):
    attrs = f' data-m="{mode}"' + (f' data-s="{side}"' if side else "") + (f' data-pl="{pl}"' if pl else "")
    if not shot:
        return f'<figure{attrs}><figcaption class="m">{html.escape(label)}: fehlt</figcaption></figure>'
    src = html.escape(os.path.relpath(os.path.join(d, shot["file"]), base).replace(os.sep, "/"), quote=True)
    px = shot.get("pixels")
    if px and px[1]:  # Breite nach Seitenverhältnis: alle Bilder einer Zeile gleich hoch, die Zeile ganz gefüllt (Stil in der Kopfzeile der Seite)
        r = px[0] / px[1]
        vars_ = f"--r:{r:.4f};--rc:{r:.4f};--pw:{px[0] // 2};--ph:{px[1] // 2}"
        box = FOCUS.get(shot.get("focus", "window"))
        if box:
            x, y, w, h = box
            attrs += f' data-f="{shot["focus"]}"'
            vars_ = f"--r:{r:.4f};--rc:{r * w / h:.4f};--x:{x};--y:{y};--wf:{w};--pw:{px[0] // 2};--ph:{px[1] // 2};--cw:{w}"
        attrs += f' style="{vars_}"'
    return f'<figure{attrs}><a class="cw" href="{src}"><img loading="lazy" src="{src}" alt="{html.escape(shot["name"], quote=True)}"></a><figcaption>{html.escape(label)}{older(shot)}</figcaption></figure>'


def info(shot, prefix=""):
    if not shot:
        return ""
    return f'<div class="info">{prefix + ": " if prefix else ""}{shot["kind"]}-{shot["view"]} · {html.escape(shot["source"])} · {html.escape(" ".join(shot["launch"][1:]))}</div>'


def titles(shots):
    return {(s["kind"], s["view"]): s.get("title") or s["view"] for s in shots}


def order(shots):
    return sorted({(s["rank"], s["kind"], s["view"]) for s in shots})


def sort_key(meta):
    """Reihenfolge der Screens: Rang, Art, Reihenfolge der Tabelle."""
    pos, kinds = {k: i for i, k in enumerate(meta)}, list(KIND_NAME)
    return lambda r: (r[0], kinds.index(r[1]) if r[1] in kinds else 99, pos.get((r[1], r[2]), 999), r[2])


def write_page(path, title, body):
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    fd, tmp = tempfile.mkstemp(prefix="page.", suffix=".tmp", dir=os.path.dirname(os.path.abspath(path)))
    try:
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(PAGE % (html.escape(title), html.escape(title), body))
        os.replace(tmp, path)
    finally:
        if os.path.lexists(tmp):
            os.remove(tmp)
    print(path)


PLAT_TABLE = {"macos": "macos", "ipad": "ipados", "iphone": "ios"}


def why(row, pl, shot):
    """Warum ein Bild fehlt, als Satz für die Seite."""
    if shot and not shot.get("ok"):
        return "Technisch nicht möglich oder fehlgeschlagen: " + (shot.get("error") or "unbekannter Fehler")[:90]
    if row is None:
        return "Steht nicht mehr in der Tabelle"
    if PLAT_TABLE[pl] not in row["platforms"]:
        if row["exclusive"]:  # z. B. Einstellungen: Dokumente: im Code nur für macOS
            return f"Gibt es auf {PLAT_NAME[pl]} nicht (nur auf {' und '.join(PLAT_NAME[k] for k, v in PLAT_TABLE.items() if v in row['platforms'])})"
        if row["launch"] and row["test"]:
            return f"Auf {PLAT_NAME[pl]} aktuell nicht möglich: kein Startweg, nur per UI-Test erreichbar ({row['test']})"
        if row["launch"]:  # `platforms` nennt bei einem Startweg nur die Plattformen, auf denen er geprüft funktioniert
            return f"Startweg funktioniert auf {PLAT_NAME[pl]} nicht (oder ist dort nicht geprüft)"
        return f"Gibt es auf {PLAT_NAME[pl]} nicht"
    if not row["launch"]:
        return "Kein Startweg" + (f": nur per UI-Test erreichbar ({row['test']})" if row["test"] else "")
    return "Noch nicht erzeugt"


def placeholder(text, label, mode="", pl=""):
    attrs = (f' data-m="{mode}"' if mode else "") + (f' data-pl="{pl}"' if pl else "")
    return f'<figure class="ph"{attrs}><div class="phb">{html.escape(text)}</div><figcaption>{html.escape(label)}</figcaption></figure>'


def when(iso):
    try:
        return datetime.datetime.fromisoformat(iso).strftime("%d.%m. %H:%M")
    except (TypeError, ValueError):
        return str(iso or "")


def index(dirs, out, empty_ok=False):
    dirs = dirs or [os.path.join(ROOT, "build/ui-shots", p) for p in ("macos", "ipad", "iphone")
                    if os.path.isfile(os.path.join(ROOT, "build/ui-shots", p, "manifest.json"))]
    if not dirs and not empty_ok:
        sys.exit("keine Läufe in build/ui-shots: erst `ui-shots.py macos|ipad|iphone` ausführen")
    out = out or os.path.join(ROOT, "build/ui-shots/index.html")
    base, body = os.path.dirname(os.path.abspath(out)), []
    meta = table_meta()
    loaded = {}  # Plattform -> (Ordner, Manifest, gute Bilder, alle Einträge nach Name)
    for d in dirs:
        m, shots = load(d)
        loaded[m.get("platform", os.path.basename(d))] = (d, m, shots, {x["name"]: x for x in m.get("shots", [])})
    if loaded:
        head = git("rev-parse", "--short", "HEAD")
        stand = []
        for plat, (d, m, shots, byname) in loaded.items():
            fr = m.get("full_run")
            t = f"{PLAT_NAME.get(plat, plat)}: " + (f"vollständig {when(fr['created'])} · {fr['commit']}" if fr else "noch kein vollständiger Lauf")
            if fr and not fr["commit"].startswith(head):
                t += " (seitdem neuer Commit)"
            if not fr or (fr["created"], fr["commit"]) != (m.get("created"), m.get("repo_commit")):
                t += f" · letzter Lauf {when(m.get('created'))} · {m.get('repo_commit', '')}"
            stand.append(html.escape(t))
        body.append('<p class="s" id="stand">' + "<br>".join(stand) + "</p>")
    if not dirs:
        body.append('<p class="s">Noch keine Bilder: oben „Neu erzeugen“ wählen.</p>')

    key = sort_key(meta)
    universe = {(r["rank"], r["kind"], r["view"]) for r in meta.values()}
    for _, (_, _, shots, _) in loaded.items():
        universe |= set(order(shots.values()))

    def title(kind, view):
        return html.escape((meta.get((kind, view)) or {}).get("title") or view)

    for plat, (d, m, shots, byname) in loaded.items():
        body.append(f'<section data-p="{html.escape(plat, quote=True)}"><h1>{PLAT_NAME.get(plat, plat)} <span class="s">{html.escape(str(m.get("device", "")))} · {html.escape(str(m.get("repo_commit", "")))} · {html.escape(str(m.get("created", "")))}</span></h1>')
        last = None
        for rank, kind, view in sorted(universe, key=key):
            row = meta.get((kind, view))
            have = any(f"{kind}-{view}-{mode}" in shots for mode in MODES)
            if not have and not (row and PLAT_TABLE.get(plat) in row["platforms"]):
                continue  # gibt es auf dieser Plattform nicht: erscheint nur in der Ansicht nebeneinander
            if kind != last:
                body.append(f'<h3 class="grp" data-k="{kind}">{KIND_NAME.get(kind, kind)}</h3>')
                last = kind
            if have:
                inner = "".join(figure(base, d, shots.get(f"{kind}-{view}-{mode}"), MODE_NAME[mode], mode) if f"{kind}-{view}-{mode}" in shots
                                else placeholder(why(row, plat, byname.get(f"{kind}-{view}-{mode}")), MODE_NAME[mode], mode) for mode in MODES)
            else:
                inner = placeholder(why(row, plat, byname.get(f"{kind}-{view}-light") or byname.get(f"{kind}-{view}-dark")), "")
            first = shots.get(f"{kind}-{view}-light") or shots.get(f"{kind}-{view}-dark")
            body.append(f'<div class="scr" id="{html.escape(plat, quote=True)}-{kind}-{view}" data-k="{kind}" data-r="{rank}"><h2>{title(kind, view)} <span class="rk">Rang {rank}</span></h2>{info(first)}<div class="row">{inner}</div></div>')
        body.append("</section>")
    if loaded:  # dieselben Screens aller Plattformen in einer Zeile; was fehlt, steht mit Grund da
        body.append('<div id="sbs" hidden>')
        last = None
        for rank, kind, view in sorted(universe, key=key):
            row = meta.get((kind, view))
            if kind != last:
                body.append(f'<h3 class="grp" data-k="{kind}">{KIND_NAME.get(kind, kind)}</h3>')
                last = kind
            rows_ = ""
            for mode in MODES:
                cells = ""
                for pl in PLAT_NAME:
                    label = f"{PLAT_NAME[pl]} · {MODE_NAME[mode]}"
                    if pl in loaded and f"{kind}-{view}-{mode}" in loaded[pl][2]:
                        cells += figure(base, loaded[pl][0], loaded[pl][2][f"{kind}-{view}-{mode}"], label, mode, pl=pl)
                    else:
                        cells += placeholder(why(row, pl, loaded[pl][3].get(f"{kind}-{view}-{mode}") if pl in loaded else None), label, mode, pl)
                rows_ += f'<div class="row" data-m="{mode}">{cells}</div>'
            infos = "".join(info(loaded[pl][2].get(f"{kind}-{view}-light"), PLAT_NAME[pl]) for pl in PLAT_NAME if pl in loaded)
            body.append(f'<div class="scr" id="sbs-{kind}-{view}" data-k="{kind}" data-r="{rank}"><h2>{title(kind, view)} <span class="rk">Rang {rank}</span></h2>{infos}{rows_}</div>')
        body.append("</div>")
    write_page(out, "UI-Bilder", "\n".join(body))
    return 0


def compare(before, after, out, show_all):
    (mb, sb), (ma, sa) = load(before), load(after)
    out = out or os.path.join(ROOT, "build/ui-shots/compare.html")
    base, body, same = os.path.dirname(os.path.abspath(out)), [], 0

    def digest(d, shot):
        if not shot:
            return None
        with open(os.path.join(d, shot["file"]), "rb") as f:
            return hashlib.sha256(f.read()).hexdigest()
    names = {**sb, **sa}
    for rank, kind, view in order(names.values()):
        parts = []
        for mode in MODES:
            n = f"{kind}-{view}-{mode}"
            b, a = sb.get(n), sa.get(n)
            if digest(before, b) == digest(after, a) and not show_all:
                same += 1
                continue
            parts.append(f'<div class="row" data-m="{mode}">{figure(base, before, b, f"vorher · {MODE_NAME[mode]}", mode, "before")}{figure(base, after, a, f"nachher · {MODE_NAME[mode]}", mode, "after")}</div>')
        if parts:
            body.append(f'<div class="scr" id="{kind}-{view}" data-k="{kind}" data-r="{rank}"><h2>{html.escape(titles(names.values())[(kind, view)])} <span class="rk">Rang {rank}</span></h2>{"".join(parts)}</div>')
    head = (f'<p class="s">vorher: {html.escape(str(mb.get("repo_commit", "")))} ({html.escape(before)}) · '
            f'nachher: {html.escape(str(ma.get("repo_commit", "")))} ({html.escape(after)}) · {same} Bilder unverändert, nicht gezeigt</p>')
    write_page(out, "UI-Vergleich", head + "\n".join(body))
    return 0


# ---- Review-PDF: ein Screen je Seite (Querformat), hell oben, dunkel unten, die Plattformen nebeneinander ----
PDF_W, PDF_H, PDF_M, PDF_GAP = 1600, 900, 32, 18
PDF_PROFILES = (("review.pdf", 1800, 92, "hochauflösend"), ("review-klein.pdf", 900, 85, "klein"))  # Datei, lange Bildseite in px, JPEG-Qualität, Name; ~53 MB (Gemini: bis 100) und ~19 MB (GitHub-Discussion: bis 25)
PDF_AR_MISSING = 0.8  # Seitenverhältnis der Spalte einer Plattform ohne Bild: schmal, damit die Bilder daneben groß bleiben


def jpeg_size(path):
    """Breite und Höhe aus dem SOF-Block einer JPEG-Datei."""
    with open(path, "rb") as f:
        data = f.read()
    i = 2
    while i + 9 < len(data):
        if data[i] != 0xFF:
            i += 1
            continue
        marker = data[i + 1]
        if marker in (0xC0, 0xC1, 0xC2):
            h, w = struct.unpack(">HH", data[i + 5:i + 9])
            return w, h
        i += 2 + struct.unpack(">H", data[i + 2:i + 4])[0]
    raise ValueError(f"{path}: kein JPEG")


def to_jpeg(png, dst, max_px, quality, crop=None):
    """PNG nach JPEG (macOS `sips`), höchstens max_px an der langen Seite, nie hochskaliert; `crop` = Ausschnitt als Anteile (x, y, Breite, Höhe)."""
    size = png_size(png) or [0, 0]
    if crop:
        cw, ch = round(size[0] * crop[2]), round(size[1] * crop[3])
        oy, ox = round(size[1] * crop[1]), round(size[0] * crop[0])
        if not oy and not ox:  # sips liest den Versatz 0 0 als „nicht angegeben“ und schneidet aus der Mitte aus
            oy = 1
        cmd = ["sips", "-c", str(ch), str(cw), "--cropOffset", str(oy), str(ox), png, "--out", dst + ".png"]
        p = subprocess.run(cmd, capture_output=True, text=True)
        if p.returncode or not os.path.isfile(dst + ".png"):
            sys.exit(f"sips konnte {png} nicht zuschneiden: {last_line(p)}")
        png, size = dst + ".png", [cw, ch]
    cmd = ["sips", "-s", "format", "jpeg", "-s", "formatOptions", str(quality)] + (["-Z", str(max_px)] if max(size) > max_px else []) + [png, "--out", dst]
    p = subprocess.run(cmd, capture_output=True, text=True)
    if crop and os.path.exists(png):
        os.remove(png)
    if p.returncode or not os.path.isfile(dst):
        sys.exit(f"sips konnte {png} nicht umwandeln: {last_line(p)}")
    return jpeg_size(dst)


def pdf_text(text):
    """Text für einen PDF-String in Klammern (WinAnsi: Umlaute und „ “ – · gehen)."""
    return text.encode("cp1252", "replace").replace(b"\\", b"\\\\").replace(b"(", b"\\(").replace(b")", b"\\)")


def pdf_width(text, size, bold=False):
    return len(text) * size * (0.56 if bold else 0.52)  # Näherung für Helvetica


def pdf_wrap(text, size, width):
    lines, line = [], ""
    for word in text.split():
        if line and pdf_width(line + " " + word, size) > width:
            lines.append(line)
            line = word
        else:
            line = f"{line} {word}".strip()
    return lines + [line] if line else lines


class PdfPage:
    def __init__(self):
        self.ops, self.images = [], []

    def text(self, x, y, size, text, bold=False, gray=0.0, right=False):
        if right:
            x -= pdf_width(text, size, bold)
        self.ops.append(b"BT /F%d %g Tf %g g %g %g Td (" % (2 if bold else 1, size, gray, x, y) + pdf_text(text) + b") Tj ET")

    def box(self, x, y, w, h, dash=False):
        self.ops.append(b"q 0.5 w 0.75 G " + (b"[4 3] 0 d " if dash else b"") + b"%g %g %g %g re S Q" % (x, y, w, h))

    def image(self, obj, x, y, w, h):
        self.images.append(obj)
        self.ops.append(b"q %g 0 0 %g %g %g cm /Im%d Do Q" % (w, h, x, y, len(self.images)))
        self.box(x, y, w, h)


def pdf_write(path, pages, images):
    """Schreibt ein PDF 1.4: `pages` sind PdfPage, `images` Name -> (jpeg-Bytes, Breite, Höhe)."""
    objs = []

    def add(body):
        objs.append(body)
        return len(objs)
    add(b"")  # 1: Katalog
    add(b"")  # 2: Seitenbaum
    add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")
    add(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>")
    image_obj = {}
    for name, (data, w, h) in images.items():
        image_obj[name] = add(b"<< /Type /XObject /Subtype /Image /Width %d /Height %d /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length %d >>\nstream\n" % (w, h, len(data)) + data + b"\nendstream")
    kids = []
    for page in pages:
        content = zlib.compress(b"\n".join(page.ops))
        c = add(b"<< /Filter /FlateDecode /Length %d >>\nstream\n" % len(content) + content + b"\nendstream")
        xo = b" ".join(b"/Im%d %d 0 R" % (i + 1, image_obj[n]) for i, n in enumerate(page.images))
        kids.append(add(b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 %d %d] /Contents %d 0 R /Resources << /Font << /F1 3 0 R /F2 4 0 R >> /XObject << %s >> >> >>" % (PDF_W, PDF_H, c, xo)))
    objs[0] = b"<< /Type /Catalog /Pages 2 0 R >>"
    objs[1] = b"<< /Type /Pages /Count %d /Kids [%s] >>" % (len(kids), b" ".join(b"%d 0 R" % k for k in kids))
    out, offsets = bytearray(b"%PDF-1.4\n"), []
    for n, body in enumerate(objs, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n" % n + body + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objs) + 1) + b"".join(b"%010d 00000 n \n" % o for o in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objs) + 1, xref)
    os.makedirs(os.path.dirname(os.path.abspath(path)), exist_ok=True)
    fd, tmp = tempfile.mkstemp(prefix="review.", suffix=".tmp", dir=os.path.dirname(os.path.abspath(path)))
    try:
        with os.fdopen(fd, "wb") as f:
            f.write(out)
        os.replace(tmp, path)
    finally:
        if os.path.lexists(tmp):
            os.remove(tmp)


def screen_ranks(meta, loaded):
    """Jeder Screen einmal, mit dem Rang der aktuellen Tabelle (sonst dem aus dem Manifest): ein inzwischen geänderter Rang gäbe sonst zwei Seiten."""
    ranks = {(r["kind"], r["view"]): r["rank"] for r in meta.values()}
    for _, (_, _, shots, _) in loaded.items():
        for rank, kind, view in order(shots.values()):
            ranks.setdefault((kind, view), rank)
    return {(rank, kind, view) for (kind, view), rank in ranks.items()}


def pdf(dirs, out, max_px=1800, quality=92):
    """Review-PDF aus den Läufen: je Screen eine Seite 1600 × 900 pt, Zeile 1 hell, Zeile 2 dunkel, Spalten macOS | iPad | iPhone."""
    if not shutil.which("sips"):
        sys.exit("Das Review-PDF braucht macOS (`sips` wandelt die Bilder in JPEG um).")
    if dirs is None:  # ohne Angabe die Läufe in build/ui-shots; eine leere Liste (der Server ohne Läufe) bleibt leer
        dirs = [os.path.join(ROOT, "build/ui-shots", p) for p in PLAT_NAME if os.path.isfile(os.path.join(ROOT, "build/ui-shots", p, "manifest.json"))]
    if not dirs:
        sys.exit("keine Läufe: erst `ui-shots.py macos|ipad|iphone` ausführen")
    out = out or os.path.join(ROOT, "build/ui-shots/review.pdf")
    meta, loaded = table_meta(), {}
    for d in dirs:
        m, shots = load(d)
        loaded[m.get("platform", os.path.basename(d))] = (d, m, shots, {x["name"]: x for x in m.get("shots", [])})
    universe = screen_ranks(meta, loaded)
    stand = " · ".join(f"{PLAT_NAME.get(pl, pl)} {m.get('repo_commit', '')} {when(m.get('created'))}" for pl, (_, m, _, _) in loaded.items())
    pages, images = [], {}
    with tempfile.TemporaryDirectory(prefix="girocrab-review-pdf.") as tmp:
        def jpg(pl, shot, crop=None):
            if shot["name"] + pl not in images:
                dst = os.path.join(tmp, f"{pl}-{shot['name']}.jpg")
                w, h = to_jpeg(os.path.join(loaded[pl][0], shot["file"]), dst, max_px, quality, crop)
                with open(dst, "rb") as f:
                    images[shot["name"] + pl] = (f.read(), w, h)
                os.remove(dst)
            return shot["name"] + pl
        for rank, kind, view in sorted(universe, key=sort_key(meta)):
            row = meta.get((kind, view))
            if not any(f"{kind}-{view}-{mode}" in loaded[pl][2] for pl in loaded for mode in MODES):
                continue  # nirgends ein Bild: keine Seite
            page = PdfPage()
            title = (row or {}).get("title") or view
            page.text(PDF_M, PDF_H - 50, 28, title, bold=True)
            page.text(PDF_W - PDF_M, PDF_H - 46, 13, f"{KIND_NAME.get(kind, kind)} · Rang {rank}", gray=0.4, right=True)
            first = next((loaded[pl][2][f"{kind}-{view}-{mode}"] for pl in loaded for mode in MODES if f"{kind}-{view}-{mode}" in loaded[pl][2]), None)
            page.text(PDF_M, PDF_H - 70, 10, f"{kind}-{view} · {first['source']} · {' '.join(first['launch'][1:])}", gray=0.4)
            page.text(PDF_M, 14, 9, stand, gray=0.5)
            page.text(PDF_W - PDF_M, 14, 9, f"Seite {len(pages) + 1}", gray=0.5, right=True)
            # Spaltenbreite je Plattform: alle Bilder einer Zeile gleich hoch, beide Zeilen gleich
            ar = {}
            for pl in PLAT_NAME:
                sizes = [s["pixels"] for mode in MODES if pl in loaded and (s := loaded[pl][2].get(f"{kind}-{view}-{mode}")) and s.get("pixels") and s["pixels"][1]]
                crop = PDF_CROP.get((row or {}).get("focus"), {}).get(pl)
                ar[pl] = max(w * (crop[2] if crop else 1) / (h * (crop[3] if crop else 1)) for w, h in sizes) if sizes else PDF_AR_MISSING
            top, bottom = PDF_H - 86, 34
            row_h = (top - bottom - PDF_GAP) / 2
            h = min(row_h - 18, (PDF_W - 2 * PDF_M - 2 * PDF_GAP) / sum(ar.values()))
            x0 = PDF_M + (PDF_W - 2 * PDF_M - (sum(ar.values()) * h + 2 * PDF_GAP)) / 2
            for r, mode in enumerate(MODES):
                y_top = top - r * (row_h + PDF_GAP)
                x = x0
                for pl in PLAT_NAME:
                    w = ar[pl] * h
                    page.text(x, y_top - 12, 11, f"{PLAT_NAME[pl]} · {MODE_NAME[mode]}", gray=0.35)
                    shot = loaded[pl][2].get(f"{kind}-{view}-{mode}") if pl in loaded else None
                    if shot:
                        key = jpg(pl, shot, PDF_CROP.get((row or {}).get("focus"), {}).get(pl))
                        _, iw, ih = images[key]
                        dw, dh = (w, w * ih / iw) if w * ih / iw <= h else (h * iw / ih, h)
                        page.image(key, x, y_top - 18 - dh, dw, dh)
                    else:
                        page.box(x, y_top - 18 - h, w, h, dash=True)
                        reason = why(row, pl, loaded[pl][3].get(f"{kind}-{view}-{mode}") if pl in loaded else None)
                        for i, line in enumerate(pdf_wrap(reason, 12, w - 24)):  # linksbündig: die Breite ist nur geschätzt, Zentrieren säße schief
                            page.text(x + 12, y_top - 18 - 24 - i * 15, 12, line, gray=0.4)
                    x += w + PDF_GAP
            pages.append(page)
        if not pages:
            sys.exit("keine Bilder in den Läufen")
        pdf_write(out, pages, images)
    print(out)
    return len(pages)


def serve(port, passthrough, root=None, open_page=False):
    root = os.path.abspath(root or os.path.join(ROOT, "build/ui-shots"))
    os.makedirs(root, exist_ok=True)
    job = {"running": False, "platform": "", "done": 0, "total": 0, "line": "", "exit": None, "tail": [], "took": {}}
    lock, box = threading.Lock(), {}

    def rebuild():
        dirs = [os.path.join(root, n) for n in ("macos", "ipad", "iphone") if os.path.isfile(os.path.join(root, n, "manifest.json"))]
        try:
            index(dirs, os.path.join(root, "index.html"), empty_ok=True)
        except (SystemExit, Exception) as e:  # eine kaputte Tabelle darf weder den Server noch einen Lauf beenden
            print(f"Seite nicht neu gebaut: {e}", file=sys.stderr)

    def runner(platforms, only):
        codes = []
        try:
            for platform in platforms:
                if box.get("cancel"):
                    break
                with lock:
                    job["platform"] = platform
                started = time.monotonic()
                p = subprocess.Popen([sys.executable, "-I", os.path.abspath(__file__), platform, "--out", os.path.join(root, platform)]
                                     + (["--only", only] if only else []) + passthrough, cwd=ROOT,
                                     stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
                box["p"] = p
                if box.get("cancel"):  # Abbrechen kam, bevor der Prozess lief
                    p.send_signal(signal.SIGINT)
                for line in p.stdout:
                    line = line.rstrip()
                    with lock:
                        job["line"] = line
                        job["tail"] = (job["tail"] + [line])[-12:]
                        job["done"] += line.startswith(("ok   ", "FEHLT"))
                codes.append(p.wait())
                if not only and not codes[-1]:  # nur ein vollständiger Lauf sagt etwas über die Dauer
                    with lock:
                        job["took"][platform] = round((time.monotonic() - started) / 60, 1)
                rebuild()  # die Seite zeigt jede fertige Plattform sofort
        except Exception as e:  # der Lauf darf nie als „läuft noch“ hängen bleiben
            codes.append(1)
            with lock:
                job["tail"] = (job["tail"] + [f"Fehler im Server: {e}"])[-12:]
        finally:
            rebuild()
            with lock:
                job.update(running=False, exit=next((c for c in codes if c), 0))

    class Handler(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *a, **k):
            super().__init__(*a, directory=root, **k)

        def log_message(self, *a):
            pass

        def host_ok(self):
            return self.headers.get("Host", "") in (f"127.0.0.1:{self.server.server_port}", f"localhost:{self.server.server_port}")

        def reply(self, code, obj):
            data = json.dumps(obj).encode()
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            if not self.host_ok():
                return self.reply(403, {"error": "Host"})
            path = urllib.parse.urlparse(self.path).path
            if path == "/api/status":
                with lock:
                    return self.reply(200, dict(job))
            if path == "/":
                self.path = "/index.html"
            return super().do_GET()

        def do_POST(self):
            url = urllib.parse.urlparse(self.path)
            origin = self.headers.get("Origin")
            if not self.host_ok() or self.headers.get("X-UI-Shots") != "1" or (origin and origin != f"http://{self.headers.get('Host')}"):
                return self.reply(403, {"error": "nicht erlaubt"})
            if url.path == "/api/cancel":
                with lock:
                    if job["running"]:
                        box["cancel"] = True
                        p = box.get("p")
                        if p and p.poll() is None:  # nur ein noch laufender Prozess; wie Strg-C räumt er den Simulator auf
                            p.send_signal(signal.SIGINT)
                    status = dict(job)
                return self.reply(200, status)
            if url.path == "/api/pdf":
                with lock:
                    if job["running"] or box.get("pdf"):
                        return self.reply(409, {"error": "ein Lauf oder ein PDF ist noch in Arbeit"})
                    box["pdf"] = True
                try:
                    dirs = [os.path.join(root, n) for n in TABLE_NAME if os.path.isfile(os.path.join(root, n, "manifest.json"))]
                    files = []
                    for name, max_px, quality, label in PDF_PROFILES:
                        out = os.path.join(root, name)
                        pages = pdf(dirs, out, max_px, quality)
                        files.append({"url": name, "label": label, "pages": pages, "bytes": os.path.getsize(out)})
                    return self.reply(200, {"files": files})
                except (SystemExit, Exception) as e:  # kein Lauf, kein sips …: als Text zurück, der Server läuft weiter
                    return self.reply(500, {"error": str(e.code if isinstance(e, SystemExit) else e)})
                finally:
                    with lock:
                        box["pdf"] = False
            q = urllib.parse.parse_qs(url.query)
            platform, only = q.get("platform", [""])[0], q.get("only", [""])[0]
            platforms = list(TABLE_NAME) if platform == "all" else [platform]
            if url.path != "/api/run" or not all(x in TABLE_NAME for x in platforms) or (only and (platform == "all" or not re.fullmatch(r"[A-Za-z0-9]+(-[A-Za-z0-9]+)*", only))):
                return self.reply(404, {"error": "unbekannt"})
            todo = [r for x in platforms for r in rows(x) if r["launch"] and (not only or only in (r["view"], f"{r['kind']}-{r['view']}"))]
            if not todo:
                return self.reply(404, {"error": "keine passende Zeile"})
            with lock:
                if job["running"] or box.get("pdf"):  # während das PDF entsteht, dürfen keine Bilder ersetzt werden
                    return self.reply(409, dict(job))
                box["cancel"] = False
                box["p"] = None
                job.update(running=True, platform=platforms[0], done=0, total=2 * len(todo), line="startet …", exit=None, tail=[])
            threading.Thread(target=runner, args=(platforms, only), daemon=True).start()
            return self.reply(200, dict(job))

    try:
        server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
    except OSError as e:  # läuft schon ein Server (z. B. zweiter Doppelklick): die vorhandene Seite öffnen
        print(f"Port {port} ist belegt ({e.strerror}); läuft schon ein Server? Dann ist die Seite unter http://127.0.0.1:{port}/ erreichbar.", file=sys.stderr)
        if open_page and port:
            subprocess.run(["open", f"http://127.0.0.1:{port}/"], check=False)
        return 1
    print(f"http://127.0.0.1:{server.server_port}/", flush=True)
    rebuild()
    if open_page:
        subprocess.run(["open", f"http://127.0.0.1:{server.server_port}/"], check=False)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        if box.get("p") and job["running"]:
            box["p"].send_signal(signal.SIGINT)
            box["p"].wait()
    return 0


def main():
    signal.signal(signal.SIGINT, signal.default_int_handler)  # aus dem Hintergrund (`&`) gestartet wäre SIGINT sonst ignoriert: Abbrechen ginge nicht
    if len(sys.argv) > 1 and sys.argv[1] == "serve":
        ap = argparse.ArgumentParser(prog="ui-shots.py serve")
        ap.add_argument("--port", type=int, default=8765)
        ap.add_argument("--dir", help="Ordner für Bilder und Seite (Standard: build/ui-shots)")
        ap.add_argument("--open", action="store_true", help="die Seite im Standardbrowser öffnen (macOS)")
        ap.add_argument("--bin")
        ap.add_argument("--device")
        ap.add_argument("--app")
        ap.add_argument("--orientation", choices=("landscape", "portrait"))
        a = ap.parse_args(sys.argv[2:])
        extra = [x for k, v in (("--bin", a.bin), ("--device", a.device), ("--app", a.app), ("--orientation", a.orientation)) if v for x in (k, v)]
        sys.exit(serve(a.port, extra, a.dir, a.open))
    if len(sys.argv) > 1 and sys.argv[1] == "site":  # Werbe-Screenshots für README und Website: scripts/site_shots.py
        spec = importlib.util.spec_from_file_location("site_shots", os.path.join(ROOT, "scripts/site_shots.py"))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        sys.exit(mod.main(sys.argv[2:], prog="ui-shots.py site"))
    if len(sys.argv) > 1 and sys.argv[1] == "pdf":
        ap = argparse.ArgumentParser(prog="ui-shots.py pdf")
        ap.add_argument("dirs", nargs="*")
        ap.add_argument("--out")
        ap.add_argument("--max-px", type=int, help="lange Bildseite höchstens so viele Pixel (Standard 1800; auf der Seite sind die Bilder etwa 380 pt hoch)")
        ap.add_argument("--quality", type=int, help="JPEG-Qualität 1–100 (Standard 92)")
        a = ap.parse_args(sys.argv[2:])
        if a.out or a.max_px or a.quality:  # eigene Werte: eine Datei
            pdf(a.dirs or None, a.out, a.max_px or 1800, a.quality or 92)
        else:  # ohne Angaben dieselben zwei Dateien wie der Knopf
            for name, max_px, quality, _ in PDF_PROFILES:
                pdf(a.dirs or None, os.path.join(ROOT, "build/ui-shots", name), max_px, quality)
        sys.exit(0)
    if len(sys.argv) > 1 and sys.argv[1] in ("index", "compare"):
        ap = argparse.ArgumentParser(prog=f"ui-shots.py {sys.argv[1]}")
        if sys.argv[1] == "index":
            ap.add_argument("dirs", nargs="*")
        else:
            ap.add_argument("before")
            ap.add_argument("after")
            ap.add_argument("--all", action="store_true", help="auch unveränderte Bilder zeigen")
        ap.add_argument("--out")
        a = ap.parse_args(sys.argv[2:])
        sys.exit(index(a.dirs, a.out) if sys.argv[1] == "index" else compare(a.before, a.after, a.out, a.all))
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("platform", choices=list(TABLE_NAME))
    ap.add_argument("--out")
    ap.add_argument("--modes", default="light,dark")
    ap.add_argument("--arg", action="append", default=[], help="zusätzliches Startargument für jede Zeile (wiederholbar, z. B. --arg=--surface-style --arg=neutral)")
    ap.add_argument("--rank", type=int, choices=(1, 2, 3), default=3, help="nur Zeilen bis zu diesem Rang (Standard: alle der Tabelle)")
    ap.add_argument("--only", help="nur diese Zeile: view oder kind-view (z. B. main-documents)")
    ap.add_argument("--bin", help="macOS: Pfad zu GiroCrabMac")
    ap.add_argument("--width", type=int, default=1440)
    ap.add_argument("--height", type=int, default=900)
    ap.add_argument("--device", help="iPhone/iPad: Name oder UDID des Simulators")
    ap.add_argument("--app", help="iPhone/iPad: fertig gebautes GiroCrab.app mit der Bundle-ID " + APP_ID)
    ap.add_argument("--orientation", choices=("landscape", "portrait"), default="landscape",
                    help="iPad: Ausrichtung (Standard: Querformat, mit einem Bild-Build nur dieser Ausrichtung; iPhone bleibt hoch)")
    ap.add_argument("--wait", type=float, default=40, help="iPhone/iPad: höchstens so viele Sekunden bis der Bildschirm stabil ist")
    args = ap.parse_args()
    sys.exit(capture(args.platform, args))


if __name__ == "__main__":
    main()
