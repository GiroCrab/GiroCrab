# Android-Alpha über Obtainium installieren / Install the Android alpha via Obtainium

[Deutsch](#-deutsch) · [English](#-english)

## 🇩🇪 Deutsch

Die Android-Alpha lässt sich statt per Hand auch mit [Obtainium](https://github.com/ImranR98/Obtainium) installieren und aktualisieren — die App holt APK-Updates dann selbstständig von den GitHub-Releases:

1. [Obtainium](https://github.com/ImranR98/Obtainium) installieren (APK aus dessen Releases; „Apps aus unbekannten Quellen installieren" für Obtainium erlauben).
2. In Obtainium unten auf **➕ hinzufügen** tippen.
3. Als Quelle **GitHub** wählen und `GiroCrab/GiroCrab` eintragen (Anbieter `github.com`, oder den Link `https://github.com/GiroCrab/GiroCrab/releases/latest` einfügen — Obtainium erkennt das automatisch).
4. Unter „Filter nach APK-Dateinamen" `GiroCrab-Android-alpha.apk` eintragen, damit nur die Android-Alpha gezählt wird (Release-Ordner enthält auch DMG/EXE/DEB, die Obtainium ignorieren soll). „Ereignisse prüfen" kann auf „Releases und Releases mit Assets" bleiben; Versionserkennung auf „Standard (APK-Version)" lassen.
5. **App hinzufügen** → Obtainium lädt die APK → Installation bestätigen (Android fragt einmalig nach „unbekannte App installieren" für Obtainium).

**Updates:** Die Alpha-APK ist mit einem **festen Signaturschlüssel** signiert — Android akzeptiert Updates, ohne dass die App einmal deinstalliert werden muss. Jede Release-APK trägt die Version ihres `v*`-Tags (Versionsname) und einen mit jedem Commit wachsenden Versionscode — Obtainium vergleicht genau diese eingebettete Version und meldet Updates von selbst.

## 🇬🇧 English

Instead of installing the Android alpha by hand, [Obtainium](https://github.com/ImranR98/Obtainium) can install and update it — it fetches APK updates from the GitHub releases on its own:

1. Install [Obtainium](https://github.com/ImranR98/Obtainium) (APK from its releases; allow "install apps from unknown sources" for Obtainium).
2. In Obtainium, tap **➕ add app** at the bottom.
3. Pick **GitHub** as the source and enter `GiroCrab/GiroCrab` (or paste `https://github.com/GiroCrab/GiroCrab/releases/latest` — Obtainium detects the provider automatically).
4. Under "Filter APK filenames" enter `GiroCrab-Android-alpha.apk` so only the Android alpha is matched (the release also carries DMG/EXE/DEB assets that Obtainium should ignore). Leave "Check for events" on "Releases and Releases with Assets" and version detection on "Standard (APK version)".
5. Tap **add app** → Obtainium downloads the APK → confirm the install (Android asks once for "install unknown apps" for Obtainium).

**Updates:** The alpha APK is signed with a **stable signing key** — Android accepts updates without a one-time uninstall. Every release APK carries the version of its `v*` tag (version name) and a version code that grows with every commit — Obtainium compares exactly this embedded version and reports updates on its own.
