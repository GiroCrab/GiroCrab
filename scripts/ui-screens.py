#!/usr/bin/env python3
"""Hauptscreens der Apple-App (macOS, iOS, iPadOS) mit Rang und Startweg im Simulator.

`docs/ui-screens.tsv` hält je Screen:
  kind       main (Hauptbereich der App), settings (Einstellungs-Tab oder -Sheet)
  view       Name der Ansicht, je Art einmalig; bei `main` heißen die Bereiche wie die `MainColumn`-Fälle (AppModelTypes.swift)
  source     Swift-Datei in GiroCrabApp/Sources/GiroCrabUI, in der der Screen lebt
  launch     Startargumente nach `--demo-seed`, z. B. `--view geplant`; `-` = keiner
  platforms  wo der Startweg funktioniert (bei `-`: wo es den Screen gibt)
  test       XCUITest (läuft auf iPhone/iPad), der den Screen öffnet, oder `-`
  rank       Review-Priorität, kleinere Zahl = wichtiger (kein Maß für Nutzungshäufigkeit):
             1 Hauptscreen: immer prüfen und im Simulator erreichbar (Startweg oder XCUITest)
             2 Aufgabe, die Daten ändert, Geld bewegt oder anmeldet: prüfen, wenn die Änderung ihren Bereich berührt
             3 Hilfsmittel (Picker, Popover, Vorschau): nur prüfen, wenn berührt
Die Tabelle führt bewusst nur Rang 1. Ob ein Startweg den Screen wirklich öffnet, zeigt nur ein Lauf auf der Plattform.

  python3 -I scripts/ui-screens.py list [--platform macos|ios|ipados] [--rank N] [--json]
"""
import argparse, json, os, shlex, sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TABLE = os.path.join(ROOT, "docs/ui-screens.tsv")
PLATFORMS = {"macos", "ios", "ipados"}
HEADER = "kind\tview\tsource\tlaunch\tplatforms\ttest\trank"


def rows():
    with open(TABLE, encoding="utf-8") as f:
        lines = f.read().splitlines()
    return (lines[0] if lines else ""), [(n, l.split("\t")) for n, l in enumerate(lines[1:], 2) if l]


def table():
    """Zeilen der Tabelle; ein Formatfehler beendet mit Datei und Zeile (Exit 1), damit nichts wie eine leere Liste aussieht."""
    try:
        header, data = rows()
    except OSError as e:
        sys.exit(f"docs/ui-screens.tsv: {e.strerror}")
    errors = [] if header == HEADER else [f"docs/ui-screens.tsv:1: Kopfzeile muss lauten: {HEADER!r}"]
    for n, c in data:
        if len(c) != 7 or not all(x.strip() for x in c) or c[6] not in ("1", "2", "3"):
            errors.append(f"docs/ui-screens.tsv:{n}: 7 Spalten ohne leere Werte und Rang 1 bis 3 erwartet")
            continue
        try:
            shlex.split(c[3])
        except ValueError as e:
            errors.append(f"docs/ui-screens.tsv:{n}: Startweg nicht lesbar: {e}")
    if not data and not errors:
        errors.append("docs/ui-screens.tsv: keine Zeilen")
    if errors:
        sys.exit("\n".join(errors))
    return data


def listing(platform, rank, as_json):
    out = []
    for _, (kind, view, source, launch, platforms, test, r) in table():
        if (platform and platform not in platforms.split(",")) or int(r) > rank:
            continue
        out.append({"kind": kind, "rank": int(r), "view": view, "source": source, "platforms": platforms.split(","),
                    "source_path": f"GiroCrabApp/Sources/GiroCrabUI/{source}",
                    "launch": None if launch == "-" else ["--demo-seed"] + shlex.split(launch),
                    "test": None if test == "-" else test, "test_platforms": [] if test == "-" else ["ios", "ipados"]})
    if as_json:
        print(json.dumps(out, ensure_ascii=False, indent=1))
    else:
        for o in out:
            route = shlex.join(o["launch"][1:]) if o["launch"] else "-"
            test = f"  [{o['test']} auf {','.join(o['test_platforms'])}]" if o["test"] else ""
            print(f"{o['rank']} {o['kind']:8} {o['view']:24} {','.join(o['platforms']):16} {o['source']:30} {route}{test}")
        print(f"{len(out)} Einträge")
    return 0


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    ls = sub.add_parser("list", help="Zeilen ausgeben")
    ls.add_argument("--platform", choices=sorted(PLATFORMS))
    ls.add_argument("--rank", type=int, choices=(1, 2, 3), default=3)
    ls.add_argument("--json", action="store_true")
    a = ap.parse_args(argv)
    return listing(a.platform, a.rank, a.json)


if __name__ == "__main__":
    sys.exit(main())
