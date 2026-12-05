#!/usr/bin/env python3
"""Werbe-Screenshots für README und girocrab.de aus `docs/screenshots/site-shots.tsv` (Demo-Daten). Lokal, nicht für CI.

  python3 -I scripts/ui-shots.py site [--ios] [--out DIR] [--bin PFAD] [--device NAME] [--app PFAD]
      nimmt die Bilder neu auf (macOS immer, iPhone nur mit --ios) und schreibt DIR/index.html: bisher | neu
  python3 -I scripts/site_shots.py apply DIR [--repo PFAD] [--site PFAD]
      kopiert die neuen Bilder nach <repo>/docs/screenshots/ und, falls dort vorhanden, nach
      <site>/img/screenshots/; passt auf der Website width/height der <img> und die Maße in presse.html an.

Die Aufnahme nutzt die Funktionen von `ui-shots.py` (macOS: `--screenshot`, iPhone: eigener Simulator-Build).
"""
import argparse, html, importlib.util, os, re, shlex, shutil, subprocess, sys, types

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
TABLE = os.path.join(ROOT, "docs/screenshots/site-shots.tsv")
COLUMNS = ["file", "platform", "mode", "window", "launch", "width"]


def ui_shots():
    spec = importlib.util.spec_from_file_location("ui_shots", os.path.join(HERE, "ui-shots.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def load(path=TABLE):
    rows = []
    with open(path, encoding="utf-8") as f:
        lines = [ln.rstrip("\n") for ln in f if ln.strip() and not ln.startswith("#")]
    if not lines or lines[0].split("\t") != COLUMNS:
        sys.exit(f"{path}: Kopfzeile muss {' '.join(COLUMNS)} sein")
    for ln in lines[1:]:
        cells = ln.split("\t")
        if len(cells) != len(COLUMNS):
            sys.exit(f"{path}: {len(COLUMNS)} Spalten erwartet: {ln!r}")
        r = dict(zip(COLUMNS, cells))
        if not re.fullmatch(r"[a-z0-9-]+\.png", r["file"]) or r["platform"] not in ("macos", "iphone") \
                or r["mode"] not in ("light", "dark") or not re.fullmatch(r"-|\d+x\d+", r["window"]) \
                or not re.fullmatch(r"-|\d+", r["width"]):
            sys.exit(f"{path}: ungültige Zeile {ln!r}")
        r["launch"] = [] if r["launch"] == "-" else shlex.split(r["launch"])
        if "--screenshot" in r["launch"]:
            sys.exit(f"{path}: {r['file']}: Startargumente ohne --screenshot")
        rows.append(r)
    return rows


def capture(rows, out, args):
    ui = ui_shots()
    os.makedirs(out, exist_ok=True)
    binary = args.bin or os.path.join(ROOT, "GiroCrabApp/.build/debug/GiroCrabMac")
    todo = [r for r in rows if r["platform"] == "macos" or args.ios]
    if any(r["platform"] == "macos" for r in todo) and not os.path.exists(binary):
        sys.exit(f"{binary} fehlt: `swift build -q` in GiroCrabApp/ ausführen")
    done, failed, cleanup, udid = [], [], [], None
    try:
        for r in todo:
            png = os.path.join(out, r["file"])
            if os.path.lexists(png):
                os.remove(png)
            if r["platform"] == "macos":
                size = []
                if r["window"] != "-":
                    w, h = r["window"].split("x")
                    size = ["--window-width", w, "--window-height", h]
                err = ui.shoot_macos(binary, ["--demo-seed"] + r["launch"], size + [f"--{r['mode']}"], png)
            else:
                if udid is None:
                    sim = types.SimpleNamespace(device=args.device, app=args.app, orientation="portrait")
                    udid, _ = ui.prepare_simulator("iphone", sim, cleanup)
                err = "Darstellung setzen" if ui.simctl("ui", udid, "appearance", r["mode"]).returncode \
                    else ui.shoot_ios(udid, r["launch"], png, 40)
            if not err and r["width"] != "-":
                p = subprocess.run(["sips", "--resampleWidth", r["width"], png], capture_output=True, text=True)
                err = p.stderr.strip() if p.returncode else ""
            if err and os.path.lexists(png):  # `apply` übernimmt nur, was hier fertig wurde
                os.remove(png)
            print("ok   " if not err else "FEHLT", r["file"], err, flush=True)
            (failed if err else done).append(r)
    finally:
        for fn in reversed(cleanup):
            msg = fn()
            if msg:
                print(f"WARNUNG: nicht zurückgesetzt: {msg}", file=sys.stderr)
    write_compare(rows, out, done)
    return 1 if failed else 0


def write_compare(rows, out, done):
    new = {r["file"] for r in done}
    parts = []
    for r in rows:
        old = os.path.relpath(os.path.join(ROOT, "docs/screenshots", r["file"]), out)
        cell = (f'<figure><img src="{html.escape(r["file"])}" alt=""><figcaption>neu</figcaption></figure>'
                if r["file"] in new else "<figure><figcaption>nicht neu aufgenommen</figcaption></figure>")
        parts.append(f'<h2>{html.escape(r["file"])}</h2><div class="row"><figure><img src="{html.escape(old)}" alt="">'
                     f"<figcaption>bisher</figcaption></figure>{cell}</div>")
    page = ('<!doctype html><html lang="de"><meta charset="utf-8"><title>Werbe-Screenshots</title><style>'
            "body{font:14px system-ui;margin:16px}.row{display:flex;gap:16px;align-items:flex-start}"
            "figure{flex:1;margin:0}img{width:100%;border:1px solid #ccc}</style>"
            "<h1>Werbe-Screenshots: bisher | neu</h1>" + "".join(parts))
    path = os.path.join(out, "index.html")
    with open(path, "w", encoding="utf-8") as f:
        f.write(page)
    print(path)


def apply(rows, out, repo, site):
    ui = ui_shots()
    changed = []
    for r in rows:
        src = os.path.join(out, r["file"])
        if not ui.good(src):
            continue
        shutil.copyfile(src, os.path.join(repo, "docs/screenshots", r["file"]))
        changed.append(r["file"])
        target = os.path.join(site, "img/screenshots", r["file"]) if site else None
        if not target or not os.path.exists(target):
            continue
        shutil.copyfile(src, target)
        w, h = ui.png_size(src)
        name = re.escape("img/screenshots/" + r["file"])
        for page in ("index.html", "presse.html"):
            p = os.path.join(site, page)
            if not os.path.exists(p):
                continue
            with open(p, encoding="utf-8") as f:
                text = f.read()
            text = re.sub(rf'(<img\b[^>]*src="/?{name}"[^>]*?\bwidth=")\d+("[^>]*?\bheight=")\d+"', r"\g<1>" + str(w) + r"\g<2>" + f'{h}"', text)
            text = re.sub(rf'(href="/?{name}"[^>]*>[^<(]*\()\d+ × \d+\)', r"\g<1>" + f"{w} × {h})", text)
            with open(p, "w", encoding="utf-8") as f:
                f.write(text)
    print(f"übernommen: {', '.join(changed) or 'nichts'}")
    return changed


def main(argv=None, prog="site_shots.py"):
    argv = sys.argv[1:] if argv is None else argv
    if argv[:1] == ["apply"]:
        ap = argparse.ArgumentParser(prog=f"{prog} apply")
        ap.add_argument("dir")
        ap.add_argument("--repo", default=ROOT)
        ap.add_argument("--site", default=os.path.join(ROOT, "../girocrab.de"))
        a = ap.parse_args(argv[1:])
        return 0 if apply(load(), a.dir, a.repo, a.site) else 1
    ap = argparse.ArgumentParser(prog=prog, description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--ios", action="store_true", help="auch die iPhone-Bilder (baut die App für den Simulator, einige Minuten)")
    ap.add_argument("--out", default=os.path.join(ROOT, "build/ui-shots/site"))
    ap.add_argument("--bin")
    ap.add_argument("--device")
    ap.add_argument("--app")
    a = ap.parse_args(argv)
    return capture(load(), a.out, a)


if __name__ == "__main__":
    sys.exit(main())
