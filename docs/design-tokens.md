# Design-Tokens – eine gemeinsame Ablage für Gestaltungswerte

Ideenskizze zu #3375. Sie schlägt vor, neben den Gestaltungsprinzipien in
[`DESIGN.md`](../DESIGN.md) auch die konkreten **Werte** (Farben, Abstände,
Schriftgrößen, Radien) maschinenlesbar an einer Stelle abzulegen. Das ist ein
Vorschlag zur Diskussion, keine festgelegte Architektur; bis zu einer
Entscheidung bleibt `DESIGN.md` die Beschreibung und der Code die Quelle.

## Ausgangspunkt

#3375 möchte bewährte Gestaltungsentscheidungen festhalten und auf vergleichbare
Ansichten übertragen. Für die Prinzipien gibt es dafür `DESIGN.md`, für die
Arbeitsweise `CLAUDE.md`. Die Werte dahinter werden heute mehrfach von Hand
gepflegt:

- Apple-Client: `GiroCrabUI/Formatting.swift` (`enum Theme`, `ThemeShade`,
  `Theme.surfaces`), `TextSize.swift`, `ViewLayout.swift`
- Linux: `GiroCrabLinux/qml/Theme.qml` („Formatting.swift › enum Theme“)
- Android: `GiroCrabAndroid/app/src/main/java/de/girocrab/app/ui/theme/Theme.kt`
- Dokumentation: der YAML-Kopf von [`DESIGN.md`](../DESIGN.md)

Dass dieselbe Zahl an mehreren Stellen steht, sieht man auch in `DESIGN.md`
selbst:

- Der Kopf nennt `sidebar: #EEF2F7` und `sidebar-dark: #121B2D`. Im Apple-Client
  gibt es diese Werte nicht; auf dem Mac teilt die Seitenleiste die Zeilenfläche
  (`Theme.surfaces`: `#FFFFFF` hell, `#18202D` dunkel im Stil „Akzent“,
  `#1E2024` im Stil „Neutral“).
- `DESIGN.md` nennt für Seitenleisten-Zeilen `34 * scale`. Im Code steht
  `26 * scale` (`SidebarRowMinHeight`, `SidebarView.swift`).

Das sind keine Fehler in der Sache, sondern die Folge davon, dass eine Zahl
mehrere Quellen hat. Von Hand nachtragen hält nur bis zur nächsten Änderung.

## Die Idee: zwei Ebenen

1. **Prinzipien und Regeln** – warum etwas so ist, wie es sich anfühlt und was
   bewusst offenbleibt: bleibt Prosa in `DESIGN.md`.
2. **Werte** – die konkreten Farben, Abstände, Schriftgrößen: als
   **Design-Tokens** in einer Datei, aus der Plattformen und Dokumentation
   abgeleitet werden.

Für die zweite Ebene eignet sich [Style Dictionary](https://styledictionary.com/):
ein Build-Werkzeug, das Tokens im JSON-Format des Design Tokens Community Group
(DTCG) einliest, Verweise auflöst und daraus Zieldateien erzeugt – CSS-Variablen,
Swift-Konstanten, Android-XML, QML und andere.

So könnte ein Token aussehen:

```json
{
  "color": {
    "canvas": {
      "$type": "color",
      "$value": {
        "colorSpace": "srgb",
        "components": [0.9725, 0.9804, 0.9882]
      },
      "$description": "Hintergrund außerhalb der Hauptspalten (Theme.canvasSpec)"
    }
  }
}
```

Die Werte liegen gruppiert wie in `Theme`: Farbe, Fläche, Deckkraft, Schrift,
Abstand, Radius, Größe, Bewegung. Wie im Code hat jede Farbe vier
Erscheinungsbilder (hell, dunkel, je mit „Kontrast erhöhen“); die Flächen der
Hauptspalten kommen zusätzlich je Farbstil (`neutral`, `tinted`) hinzu.

Nicht jede Farbe ist ein fester Wert je Erscheinungsbild: `Theme.accent` folgt
dem vom Nutzer gewählten Systemakzent, und Systemflächen verwenden native
Farben. Solche systemabhängigen Farben bleiben dynamisch und werden nicht als
vier feste Erscheinungsbildwerte abgebildet. Außerdem gibt es Plattformvarianten:
Bei `neutral` und dunklem Erscheinungsbild ist die Seitenleistenfläche auf macOS
`#1E2024`, auf den anderen Apple-Plattformen dagegen `#18191C`; die Tokens
brauchen dafür eine plattformspezifische Zuordnung.

## Was Style Dictionary übernimmt

- **Eine Quelle, viele Ziele:** Apple-Client, Linux, Android und `DESIGN.md`
  lesen nicht mehr vier voneinander abgeschriebene Tabellen.
- **Prüfen statt hoffen:** Ein kleines Skript kann die Tokens gegen die
  Swift-Tabellen halten und in CI anschlagen, wenn eine Änderung nur auf einer
  Seite passiert. Solange der Code die Quelle ist, sind die Tokens sein Abbild.
- **Doku erzeugen:** der YAML-Kopf von `DESIGN.md` (oder eine Tabelle darin)
  könnte aus den Tokens entstehen, statt von Hand gepflegt zu werden.

## Was die Idee nicht ist

- **Keine verbindlichen Pixelvorgaben.** Die Tokens halten fest, was eine
  Plattform heute tut. Abweichungen aus nativen Konventionen, Barrierefreiheit
  oder Platzgründen bleiben erlaubt (#3375).
- **Keine Umstellung der Apps in einem Schritt.** Ein erster Schritt wäre das
  Abbild der heutigen Werte, ohne eine Ansicht zu ändern.
- **Keine Laufzeit-Abhängigkeit.** Style Dictionary läuft beim Bauen. Die Apps
  behalten ihre Konstanten; ob die später aus den Tokens erzeugt werden oder
  von Hand gepflegt und nur geprüft werden, ist eine eigene Frage.
- **Keine automatische Gestaltungsentscheidung.** Ob ein Zustand ein Punkt oder
  ein Haken ist, entscheidet `DESIGN.md`; Tokens beschreiben nur Werte.

## Ein möglicher erster Schritt

1. In #3375 klären, ob eine maschinenlesbare Ablage gewollt ist und ob der
   Apple-Client der Ausgangspunkt sein soll.
2. Ein kleiner PR: nur Farben und Flächen des Apple-Clients als Tokens, dazu das
   Vergleichsskript gegen `Formatting.swift`. Keine Änderung an den Apps.
3. Danach entscheiden, ob weitere Gruppen (Abstände, Schrift, Radien) und
   Plattformen dazukommen – oder ob `DESIGN.md` als Prosaquelle genügt.

## Offene Fragen

- Sollen Tokens langfristig die Quelle sein (Konstanten werden erzeugt) oder
  nur ein geprüftes Abbild des Codes?
- Wer pflegt sie – von Hand mit Prüfskript oder aus dem Code erzeugt?
- Reicht der Apple-Client als Anfang, oder sollen Linux und Android gleich
  mitlaufen?
- Bleibt der Aufwand für Contributors klein genug, wenn ohne CI-Wache niemand
  die Tokens nachträgt?
