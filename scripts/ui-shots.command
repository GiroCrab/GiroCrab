#!/bin/bash
# Doppelklick (Finder) oder `scripts/ui-shots.command`: startet die Bildübersicht der Screens im Browser.
# Danach oben "Neu erzeugen" wählen. Beenden: Strg-C oder dieses Fenster schließen.
cd "$(dirname "$0")/.." || exit 1
if [ ! -x GiroCrabApp/.build/debug/GiroCrabMac ]; then
  echo "GiroCrabMac fehlt, baue die macOS-App (einmalig, dauert) …"
  (cd GiroCrabApp && swift build -q) || { echo "Bau fehlgeschlagen: siehe Meldung oben."; read -r -p "Enter zum Schließen"; exit 1; }
fi
exec python3 -I scripts/ui-shots.py serve --open
