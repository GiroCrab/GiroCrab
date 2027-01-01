# Externe Analyse: lokale Schnittstelle (#136)

Für Entwicklung, Bündelung und lokale Tests siehe [local-api-entwicklung.md](local-api-entwicklung.md).

GiroCrab kann ausgewählte Konten, Buchungen, Kategorien und Summen für Programme auf demselben Rechner
lesbar machen, etwa für eigene Auswertungen oder einen KI-Assistenten. Die Schnittstelle ist
standardmäßig aus und nach dem Einschalten zunächst nur lesend. Zahlungen und der Abruf von
Bankzugangsdaten sind ausgeschlossen. Für geteilte Konten können Sie Änderungen an Kategorien und
Tags, Änderungen an Aufteilungen und das Anlegen von Regeln getrennt erlauben (siehe „Änderungen“).

Programme wie KI-Assistenten können geteilte Daten an einen Cloud-Dienst übertragen. Teilen Sie nur,
was dort verarbeitet werden darf.

## Einschalten

### Windows

Starten Sie GiroCrab und den MCP-Client unter demselben Windows-Benutzerkonto. Der Client startet
`girocrab-mcp.exe` selbst. [Installer und portable ZIP](windows.md#installation) liefern das Programm
im selben Ordner wie `girocrab.exe` mit.

1. Öffnen Sie im eigenen, entsperrten Tresor **Import, Export & Einstellungen › Analyse** und aktivieren
   Sie **Lokalen Zugriff für externe Programme erlauben**.
2. Wählen Sie unter **Konten** und **Zusätzliche Felder** aus, was der Client abrufen darf.
   Datum, Beträge und Salden gehören zu jedem freigegebenen Konto. Prüfen Sie die vorausgewählten
   Felder für Empfänger, Auftraggeber, Verwendungszweck und Buchungstext. Kategorien und Tag-Namen sind
   auch ohne freigegebenes Konto sichtbar. Für eine reine Auswertung lassen Sie alle Schalter unter
   **Änderungen für freigegebene Konten erlauben** aus.
3. Wählen Sie **Schlüssel erzeugen**, dann **MCP-Konfiguration kopieren**. Fügen Sie den Eintrag im
   MCP-Client ein. Er enthält den absoluten Programmpfad und den Schlüssel im Klartext als
   `GIROCRAB_API_TOKEN`. Halten Sie die Konfiguration geheim. GiroCrab versucht, die Kopie nach
   60 Sekunden aus der Zwischenablage zu löschen, beim Beenden sofort. Fügen Sie sie deshalb ein,
   bevor Sie GiroCrab beenden.
4. **Verbindung testen** prüft die lokale Schnittstelle und den neuen Schlüssel. Testen Sie auch
   die Einrichtung im Client mit `get_info` und `list_accounts`.

GiroCrab speichert nur den Hash des Schlüssels. Nach Verlassen des Reiters prüft die App nur noch
die Erreichbarkeit. Wenn Sie die Konfiguration erneut kopieren, ersetzen Sie den Platzhalter
`gcapi_…` durch Ihren Schlüssel.

Sobald Sie **Widerrufen** oder **Schlüssel ersetzen** bestätigen oder den Zugriff ausschalten,
verliert der Schlüssel für alle Clients seine Gültigkeit. Beim erneuten Einschalten müssen Sie Konten
und Schreibrechte neu freigeben und einen neuen Schlüssel erzeugen. Der Privatmodus blendet die
Freigaben nur aus.

### Linux

Aktivieren Sie den Zugriff unter **Einstellungen › Analyse**, wählen Sie Konten und Felder und
erzeugen Sie einen Zugangsschlüssel. Übernehmen Sie den Eintrag unter **Für KI-Assistenten**,
sofern vorhanden. Fehlt der Adapter, bauen Sie ihn im Quellverzeichnis mit
`cargo build --release --locked -p girocrab-mcp` und tragen Sie den absoluten Pfad zu
`target/release/girocrab-mcp` im Client ein.

Unter Linux hat der Adapter keinen Standardpfad für den Socket. Geben Sie den unter **Socket**
angezeigten absoluten Pfad über `GIROCRAB_API_SOCKET` oder `--socket` an. Er liegt unter
`$XDG_RUNTIME_DIR/girocrab/girocrab.sock`, bei Flatpak unter
`$XDG_RUNTIME_DIR/app/de.girocrab.GiroCrab/local-api/girocrab.sock`.

### macOS

Einstellungen › Analyse:

1. „Lesenden Zugriff für Programme auf diesem Mac erlauben“ einschalten.
2. Unter „Geteilte Konten“ die Konten auswählen. Neue Konten sind erst geteilt, wenn sie hier
   ausgewählt werden; gelöschte Konten fallen aus der Auswahl heraus.
3. Unter „Geteilte Felder“ festlegen, ob Empfänger/Auftraggeber, Verwendungszweck/Buchungstext,
   IBANs/Kontonummern und Notizen mitgehen. IBANs/Kontonummern und Notizen sind standardmäßig aus;
   dann werden IBANs und Ziffernfolgen ab sechs Stellen auch in Texten und Kontonamen unkenntlich
   gemacht.
4. Optional unter „Änderungen“: „Kategorien und Tags ändern erlauben“, „Aufteilungen ändern erlauben“ und „Regeln anlegen erlauben“
   (alle drei standardmäßig aus).
5. „Zugangsschlüssel erzeugen“ und den Schlüssel im Programm eintragen. Er wird nur einmal angezeigt;
   gespeichert wird nur sein Hash. „Zugriff widerrufen“, ein neuer Schlüssel oder das Ausschalten des Zugriffs sperren den alten sofort; zum erneuten Einschalten braucht es einen neuen Schlüssel.

## Wann der Zugriff besteht

Nur solange GiroCrab läuft, der eigene Tresor entsperrt ist und angezeigt wird (nie mit den
Demo-Daten, nicht solange noch der Sperrbildschirm zu sehen ist), die Schnittstelle eingeschaltet ist und
ein Zugangsschlüssel existiert. Beim Sperren, beim Wechsel zur Demo und beim Beenden schließt GiroCrab
die Schnittstelle. Auf dem Mac wird die Socket-Datei entfernt (bleibt sie nach
einem Absturz liegen, erkennt der nächste Start sie über `girocrab.sock.lock` als verwaist und ersetzt sie).

## Verbindung

- **Windows:** lokale Named Pipe `\\.\pipe\girocrab-<SID>` ohne Netzwerkport. Nur das eigene
  Windows-Konto erhält Zugriff. Vor dem Senden des Schlüssels prüft der Adapter, ob der Server
  unter demselben Konto läuft. Auch andere Programme dieses Kontos können diese Prüfung bestehen.
- **macOS:** Unix-Domain-Socket, kein Netzwerkport:
  `~/Library/Application Support/GiroCrab/local-api/girocrab.sock`
  (Ordner `0700`, Socket `0600`; Verbindungen anderer Benutzer werden sofort geschlossen).
- Eine JSON-Anfrage pro Zeile, eine JSON-Antwort pro Zeile. Mehrere Anfragen pro Verbindung sind
  möglich. Am Unix-Socket wird auch eine letzte Anfrage ohne Zeilenende beantwortet.
- Höchstens 4 Verbindungen, 64 KiB pro Anfrage; eine Anfrage muss innerhalb von 10 Sekunden vollständig
  ankommen, Verbindungen ohne Anfrage enden nach einer Minute.
- Anfragen werden nacheinander beantwortet; die nächste beginnt erst nach einer Pause so lang wie die
  vorige (höchstens 0,25 s): Die App bleibt bedienbar, auch wenn ein Programm ständig abfragt.
- Pro Windows-Konto kann nur eine GiroCrab-Instanz die Pipe bereitstellen. Auf dem Mac legt
  `girocrab.sock.lock` neben dem Socket fest, welche Instanz ihn bereitstellt.

```
→ {"v":1,"token":"gcapi_…","method":"transactions","params":{"date_from":"2026-01-01","limit":50}}
← {"v":1,"result":{"transactions":[…],"next_cursor":"2026-03-14:4711"}}
```

Fehler: `{"v":1,"error":{"code":"…","message":"…"}}` mit `disabled`, `unauthorized`, `locked`,
`unsupported_version`, `unknown_method`, `invalid_params`, `not_shared`, `conflict` (die Änderung beruht
auf einem veralteten Stand, nichts wurde geändert), `read_only` (Änderungen sind
nicht erlaubt), `busy` (zu viele Verbindungen, später erneut versuchen), `internal`. Ohne gültigen Schlüssel verrät keine Antwort etwas über die
Freigabe oder die Daten: Anfragen mit gültigem Format erhalten `unauthorized`, auch wenn die Freigabe
ausgeschaltet ist. Fehlerhafte oder zu große Anfragen, eine fremde Version, `busy` und `locked` werden vor der
Schlüsselprüfung beantwortet.

## Methoden (Version 1)

| Methode | Parameter | Ergebnis |
|---|---|---|
| `info` | – | Version, Anzahl geteilter Konten, geteilte Felder, `allows_edits`, `allows_split_edits`, `allows_rule_edits`, letzter Abruf |
| `accounts` | – | geteilte Konten mit Saldo, Art, Währung, letztem Abruf; `offline` ist `true` bei Offline-Konten, also Konten ohne Bankverbindung, auf denen die App eigene Buchungen annimmt: auch importierte Giro- und Sparkonten, nicht aber Depots, Sachwerte, Wallets und Darlehen, die nicht als Offline-Konto angelegt sind. Archivierte (`archived`) behalten das Kennzeichen, nehmen in der App aber keine Buchungen an |
| `categories` | – | Kategorienbaum (`id`, `parent_id`, `name`, `path`, `depth`, `role`, `effective_role`) |
| `tags` | – | Tags (`id`, `name`, `booking_count`: nur Buchungen geteilter Konten) |
| `account_groups` | – | eigene Kontogruppen, soweit die geteilten Konten sie zeigen: `groups` und `ungrouped_account_ids` (siehe „Kontogruppen“) |
| `transactions` | `account_ids`, `date_from`, `date_to`, `category_id`, `include_subcategories`, `uncategorized_only`, `direction` (`income`/`expense`/`all`), `search`, `cursor`, `limit` (1–500, Standard 100; größere Werte werden auf 500 begrenzt) | Buchungen, neueste zuerst, mit `next_cursor` |
| `summary` | `date_from`, `date_to` (höchstens drei Jahre), `account_ids` | Einnahmen/Ausgaben je Währung, Netto-Summen je Kategorie |
| `set_category` | `transaction_ids` (1–500), `category_id` (`null` entfernt sie), `overwrite_manual` | je Buchung `status`, vorherige Kategorie und Quelle |
| `set_tags` | `transaction_ids` (1–500), `add`, `remove` (Tag-Namen) | angelegte Tags, je Buchung `status` |
| `set_splits` | `transaction_id`, `parts` (Liste aus `amount_cents`, optional `uuid`, `category_id`, `note`, `tags`; `[]` hebt die Aufteilung auf), `expected_split_state` (Pflicht bei einer aufgeteilten Buchung), `overwrite_manual` | die geänderte Buchung im Format von `transactions` |
| `rules` | – | Regeln, die ein geteiltes Konto erreichen, in der Reihenfolge, in der sie greifen (siehe „Regeln“) |
| `create_rule` | `name`, `pattern`, `account_ids` (Pflicht), `category_id`, `field`, `match_kind`, `case_sensitive`, `min_amount_cents`, `max_amount_cents`, `tags`, `apply` | `id` der neuen Regel, bei `apply` auch `changed_transactions` |

Geteilte Konten können zusätzlich `credit_limit_cents` (Kreditlimit) und
`available_credit_cents` (von der Bank gemeldeter verfügbarer Kreditrahmen) enthalten.
Fehlende Werte werden weggelassen. `last_sync_unix` und `balance_date` helfen beim Einordnen des Datenstands.
Die Kreditrahmenwerte werden unabhängig von der Anzeigeoption geliefert. `balance_cents` ist weiterhin der Kontosaldo;
der verfügbare Rahmen wird für diese Ausgabe nicht aus Limit und Saldo berechnet.

Daten im Format `YYYY-MM-DD`, Beträge in Cent (`amount_cents`, negativ = Ausgang). Buchungs-IDs bleiben
für die Lebensdauer einer Buchung gleich. Die Suche (`search`) findet nur, was das Programm
auch lesen darf: Felder, die nicht geteilt sind, und unkenntlich gemachte Nummern durchsucht sie nicht. Alle
Suchwörter müssen vorkommen, in einem oder mehreren Texten der Buchung (auch in Kategorie, Name, IBAN
und Nummer des Kontos und den Notizen ihrer Teile) oder als Betrag. Sind alle vier Felder geteilt, sucht eine reine Ziffernfolge ab sechs Stellen
oder eine ganze IBAN nur in IBANs und Kontonummern; sonst sind höchstens 50 verschiedene Wörter möglich.

Jede Buchung nennt `category_source`: `none`, `rule` (von einer Regel gesetzt, die sie wieder ändern
kann) oder `manual` (vom Nutzer gesetzt), dazu ihre `tags` als Namen.

Jede Buchung nennt ihre Art in `flow`: `consumption`, `income`, `investment`, `transfer` oder
`loan`. Eine aufgeteilte Buchung hat keine eigene Art, sie nennt `split` und listet in `parts` jeden Teil
mit `uuid`, `amount_cents`, `category_id`, `category_path`, seiner eigenen `flow`, seinen `tags` und
optional seiner `note` (nur mit geteilten Notizen, sonst oder wenn leer weggelassen), so wie
`summary` und die App ihn zählen. Die Teile ergeben zusammen den Betrag der Buchung; die `tags` der
Buchung sind die all ihrer Teile. `parts` enthält immer alle Teile, auch wenn
ein Kategoriefilter nur zu einem davon passt; andere Buchungen haben kein `parts`. Dazu nennt eine
aufgeteilte Buchung `split_state`, den Stand ihrer Aufteilung. Der Wert ist nur zum Zurückschicken an
`set_splits` gedacht und gilt bis zum nächsten Start der App.

Jede Kategorie nennt ihre Rolle in Auswertungen ([ADR 0003](adr/0003-category-roles.md)): `consumption`,
`income`, `salary`, `investment`, `loan` oder `neutral`. `role` ist die an der Kategorie gesetzte Rolle,
`null`, wenn sie die Rolle der Kategorie darüber übernimmt; `effective_role` ist die Rolle, die gilt (ohne
Rolle bis zur obersten Ebene `consumption`). Die Werte sind nicht dieselben wie `flow` einer Buchung
(Buchungen einer `neutral`-Kategorie haben zum Beispiel `transfer`). Nur ohne Kategorie richtet sich
`flow` nach Händler, Kontoart und Buchungstext. Zahlungen, die mit einem Darlehen verknüpft sind, haben
`loan`, ohne Freigabe des Darlehenskontos `transfer`. Eine Erstattung in einer `consumption`-Kategorie hat `flow`
`consumption` mit positivem Betrag, Geld aus einer `income`- oder `salary`-Kategorie `income` mit negativem
Betrag.

## Änderungen

Nur mit dem jeweiligen Schalter unter „Änderungen“, sonst antworten `set_category` und `set_tags` (Schalter „Kategorien und Tags ändern erlauben“) bzw. `set_splits` (Schalter „Aufteilungen ändern erlauben“) mit `read_only`. Alle wirken nur auf Buchungen geteilter Konten; unbekannte, gelöschte oder
nicht geteilte Buchungen melden bei `set_category`/`set_tags` `not_found` und bei `set_splits`
`not_shared`. Alle Änderungen einer Anfrage laufen in einer Transaktion und gehen wie Änderungen in der
App bei aktiviertem iCloud-Abgleich an die anderen Geräte.

- `set_category`: Eine so gesetzte Kategorie gilt als vom Nutzer gesetzt (`manual`), Regeln ändern sie
  nicht mehr (nur „Speichern & anwenden › Alle Buchungen“ einer Regel kann sie ersetzen). Das gilt auch,
  wenn eine Regel schon dieselbe Kategorie vergeben hatte: Sie wird dann übernommen (`changed`). Eine von Hand gesetzte Kategorie bleibt (`skipped_manual`), außer mit
  `"overwrite_manual": true`; eine von einer Regel gesetzte wird ersetzt. Aufgeteilte Buchungen melden
  `split` (die Kategorie gehört zu den Teilen). Sonst `changed` oder `unchanged`.
- `set_tags`: Tags nach Namen, ohne Unterschied von Groß- und Kleinschreibung. Ein Tag aus `add`, den es
  noch nicht gibt, wird angelegt (`created_tags`); unbekannte Namen in `remove` werden übergangen. Derselbe
  Tag in `add` und `remove` ist ein Fehler (`invalid_params`). Aufgeteilte Buchungen melden `split` (die
  Tags gehören zu den Teilen). Sonst `changed` oder `unchanged`.
- `set_splits` (#2770, #2886): Nur mit „Aufteilungen ändern erlauben“ (`allow_split_edits`), sonst
  `read_only`. Ersetzt alle Teile einer Buchung (`parts` mit mindestens zwei Teilbeträgen ungleich 0,
  deren Summe dem Buchungsbetrag entspricht) oder hebt die Aufteilung auf (`"parts": []`, lässt die
  Buchung ohne Kategorie; bei Bedarf anschließend `set_category` aufrufen). Eine von Hand gesetzte
  Kategorie einer ungeteilten Buchung (`category_source: "manual"`) wird nur mit
  `"overwrite_manual": true` durch eine Aufteilung ersetzt. Ein Teil mit vorhandener `uuid` behält seine
  Kennung (und seine Tags/Verknüpfungen); wird `note` bei einem beibehaltenen Teil weggelassen (oder in
  seiner maskierten Form zurückgeschickt), bleibt die gespeicherte Notiz unverändert erhalten
  (`"note": null` oder `""` löscht sie). Fehlt `category_id`, behält ein beibehaltener Teil seine Kategorie
  (#4096); beim ersten Aufteilen übernimmt der Teil die Kategorie der Buchung, ein neuer Teil einer schon
  aufgeteilten Buchung bleibt ohne Kategorie. `"category_id": null` entfernt sie. Neue Teile erben
  die gemeinsamen Tags der Buchung. Mit `tags: ["Urlaub"]` ersetzt der Client die Tags dieses Teils
  durch vorhandene Namen (Groß-/Kleinschreibung egal), mit `tags: []` entfernt er sie. Beides erfordert
  zusätzlich „Kategorien und Tags ändern erlauben“ (`allow_edits`), sonst `read_only`. Unbekannte oder nicht eindeutige
  Namen und `tags: null` führen zu `invalid_params`. Dann bleibt die gesamte Aufteilung unverändert.
  `note` höchstens 2000 Zeichen. Ungültige Summen, unbekannte
  Kategorien oder UUIDs sowie vorgemerkte oder einem Darlehen zugeordnete Buchungen ergeben
  `invalid_params`. Antwort ist die geänderte Buchung im Format von `transactions`.
  Ist die Buchung schon aufgeteilt, muss `expected_split_state` dem `split_state` entsprechen, mit dem sie
  gelesen wurde. Fehlt der Wert, ist er `null` oder haben sich Teile, Notizen, Tags oder Verknüpfungen seitdem geändert,
  antwortet `set_splits` mit `conflict` und ändert nichts. Dann die Buchung neu lesen und die Änderung
  auf dieser Grundlage wiederholen (#4049).

Nach einer Änderung lädt GiroCrab die Anzeige neu.

## Regeln (#3101)

`rules` braucht keinen Schalter. Jede Regel nennt `id`, `name`, `category_id` (`null`: die Regel vergibt
nur Tags), `field` (`any` = Empfänger, Verwendungszweck und Buchungstext, `counterparty`, `purpose`,
`booking_text`, `counterparty_iban`), `match_kind` (`keyword` = Wörter getrennt durch `|`, `regex`,
`expression` = Suchausdruck, `counter_booking` = Umbuchungen zwischen eigenen Konten, nur lesbar),
`pattern`, `case_sensitive`, `min_amount_cents`, `max_amount_cents`,
`account_ids`, `priority` (kleiner = früher), `enabled`, `match_count` und `tags` (Namen).

- Aufgeführt wird eine Regel, die ein geteiltes Konto erreicht: ohne Kontobeschränkung (`account_ids`
  leer = alle Konten, auch nicht geteilte) oder mit mindestens einem geteilten Konto. `account_ids` nennt
  nur die geteilten, `match_count` zählt nur Buchungen geteilter Konten. Ist kein Konto geteilt, ist
  die Liste leer.
- Ein Muster kann einen Namen oder eine IBAN enthalten: `pattern` ist `null`, wenn das Feld der Regel
  nicht geteilt ist (`any` braucht Empfänger und Verwendungszweck, ein Suchausdruck alle vier Felder), und wird sonst wie Buchungstexte unkenntlich gemacht. `name` ist oft der Name eines Empfängers
  und wird nur mit Empfänger und Verwendungszweck geteilt, sonst `null`.

- Umbuchungsregeln (`counter_booking`) berücksichtigen alle eigenen Konten, auch nicht geteilte. An
  Kategorie und `flow` einer geteilten Buchung lässt sich deshalb erkennen, dass es eine Gegenbuchung
  auf einem eigenen Konto gibt. Trägt sie eine neutrale Kategorie, übernimmt die geteilte Buchung sie;
  ihr Name kann auf das Konto hinweisen. Steht die Umbuchungsregel nicht am Ende der Liste, kann auch
  `changed_transactions` von nicht geteilten Konten abhängen. Eine geänderte Kategorie kann beim nächsten Abruf
  auch die Zuordnung der Gegenbuchung zurücknehmen.

`create_rule` nur mit „Regeln anlegen erlauben“, sonst `read_only`:

- `account_ids` ist Pflicht und nennt nur geteilte Konten (sonst `not_shared`): Eine Regel ohne
  Kontobeschränkung würde auch Buchungen nicht geteilter Konten kategorisieren.
- Die Regel darf nur geteilte Felder durchsuchen, nach denselben Regeln wie oben (sonst `not_shared`).
- Ohne geteilte IBANs/Kontonummern nimmt `create_rule` nur Stichwortregeln (`keyword`) auf `any`,
  `counterparty`, `purpose` oder `booking_text` an, deren Muster kein Ziffernzeichen enthält (auch keine
  Ziffer einer anderen Schrift, kein „²“, „½“ oder Zahlzeichen wie „Ⅷ“) und in denen jedes Stichwort
  mindestens einen Buchstaben hat. Stichwörter trennt `|`, ein Komma oder ein Zeilenumbruch; jedes wird
  wörtlich gesucht. Beispiel: `Sparplan ISIN|WP-ABRECHNUNG`. `not_shared` ergeben: reguläre Ausdrücke,
  Suchausdrücke, Muster mit Ziffern, ein Stichwort ohne Buchstaben (etwa nur `-`, `/` oder `.`) und das
  Feld `counterparty_iban`. Ein Muster nur aus Trennzeichen (`|`) enthält kein Stichwort: Es wird wie mit
  geteilten Kontonummern angenommen und trifft nie. Der Grund: Eine Regel durchsucht die vollständigen
  Texte, in denen die Schnittstelle lange Ziffernfolgen sonst unkenntlich macht, und ein Programm sieht,
  welche Buchungen eine Regel trifft. Mit Mustern wie `^Vertrag 1`, `^Vertrag 12` ließe sich eine Nummer
  Ziffer für Ziffer ablesen. Ein wörtlich gesuchtes Stichwort ohne Ziffern reicht in keine solche
  Ziffernfolge hinein.
- Bekannter Rest: was `[IBAN]` außer Ziffern verbirgt. Ein Stichwort ohne Ziffern kann das
  Länderkennzeichen einer im Text genannten IBAN treffen (auch von außen hinein: `an NL`) und eine
  Buchstabenfolge darin (einen Bankcode aus Buchstaben, Buchstaben einer alphanumerischen Kontonummer).
  Die Erkennung nimmt außerdem manchmal Wörter mit, die auf eine IBAN-ähnliche Zeichenfolge folgen
  (`Rechnung AB12 vom Kunden Hans Meier 2024 0815` erscheint als `Rechnung [IBAN]`); auch sie trifft ein
  Stichwort (`Hans Meier`). Eine Ziffer trifft es nie. Jeder solche Versuch legt eine Regel an, die in
  der Regelliste der App steht.
- Die Windows-App koppelt „Regeln anlegen“ weiterhin an „IBANs und Kontonummern“: Der Schalter lässt sich
  dort nur mit dieser Freigabe einschalten und geht mit ihr aus. Regeln ohne geteilte Kontonummern lassen
  sich über ihre Einstellungen deshalb nicht erlauben.
- `field` ist standardmäßig `any`, `match_kind` `keyword`. `name` höchstens 200, `pattern` höchstens 1000
  Zeichen. Ein ungültiges Muster, eine unbekannte Kategorie, ein unbekannter Tag (`tags` nennt
  vorhandene Tags; anders als `set_tags` legt `create_rule` keine an) oder eine Regel ohne Kategorie und
  ohne Tags ergibt `invalid_params`.
- Die Regel ist eingeschaltet und greift nach allen vorhandenen Regeln, also nie vor einer des Nutzers.
  Ausnahme: Steht am Ende der Liste eine Umbuchungsregel wie die Startregel „Umbuchungen erkennen“,
  kommt die neue Regel davor.
  Die neue Regel gilt auch für künftig abgerufene Buchungen. Vorhandene Buchungen ändert ein Abruf
  nur in Ausnahmen, etwa wenn die Bank den Empfänger nachliefert oder die Gegenbuchung einer Umbuchung
  eintrifft; für alle anderen gibt es `apply`.
- `apply`: `none` (Standard) oder `uncategorized`: Die Regel ordnet dann sofort die passenden Buchungen
  ohne Kategorie zu und vergibt ihre Tags, wie „Regeln jetzt anwenden“; gesetzte Kategorien bleiben.
  `changed_transactions` nennt, wie viele Buchungen sich geändert haben.
- Ändern und Löschen von Regeln geht nur in der App.

## Kontogruppen

`account_groups` braucht keinen Schalter und liefert die eigenen Gruppen der Ansicht „Nach Gruppe“:

- `groups` ist der Baum in der Reihenfolge der Seitenleiste, jede Gruppe direkt gefolgt von ihren
  Untergruppen: `id` (bleibt für die Lebensdauer der Gruppe gleich), `parent_id` (`null` = oberste Ebene),
  `name`, `depth`, `position` (Platz unter den aufgeführten Gruppen derselben Ebene, ab 0), `symbol`
  (Name des Symbols, wie die App ihn speichert), `color` (`#RRGGBB` oder `null`) und `account_ids`: die
  eigenen geteilten Konten der Gruppe (ohne die ihrer Untergruppen) in der Reihenfolge der Seitenleiste,
  mit den `id` aus `accounts`.
- `ungrouped_account_ids` nennt die geteilten Konten ohne Gruppe („Ohne Gruppe“).
- Aufgeführt wird eine Gruppe, die selbst oder in einer Untergruppe ein geteiltes Konto enthält. Leere
  Gruppen und Gruppen mit nur nicht geteilten Konten erscheinen nicht. Nicht geteilte Konten werden weder
  genannt noch gezählt.
- Gruppennamen werden wie Kontonamen behandelt: Ohne geteilte IBANs/Kontonummern werden lange Ziffernfolgen
  darin unkenntlich gemacht.
- Die festen Abschnitte der Ansicht „Nach Kontoart“ sind keine eigenen Gruppen und werden nicht geliefert;
  `accounts` nennt die Art jedes Kontos in `kind`.

## MCP-Adapter (`girocrab-mcp`)

Für KI-Assistenten und andere MCP-Clients gibt es einen kleinen Adapter, den der Client selbst startet
und über stdio anspricht (JSON-RPC 2.0, eine Nachricht pro Zeile). Er leitet jeden Tool-Aufruf als
Anfrage an die lokale Schnittstelle weiter. Er öffnet den Tresor nie und hängt nicht vom Core ab.

Unter [Windows](#windows) verwendet der Adapter die feste Pipe und ausschließlich
`GIROCRAB_API_TOKEN`. Entfernen Sie `--socket`, `GIROCRAB_API_SOCKET` und `--token-file` aus
übernommenen Konfigurationen. Mit diesen Optionen startet der Adapter unter Windows nicht.

Auf dem Mac liegt der Adapter der App bei: `GiroCrab.app/Contents/Helpers/girocrab-mcp` (signiert und notarisiert
mit der App). Einstellungen › Analyse › „Für KI-Assistenten“ zeigt den fertigen Eintrag für die
MCP-Konfiguration mit diesem Pfad, direkt nach dem Erzeugen eines Schlüssels auch mit dem Schlüssel, und
kopiert ihn auf Knopfdruck (mit Schlüssel wird die Zwischenablage nach 60 Sekunden geleert, beim Beenden sofort).
„Verbindung testen“ startet das Hilfsprogramm so, wie es der Client tut, und meldet, ob Socket und
Schlüssel passen. In Entwickler-Builds: `cargo build --release -p girocrab-mcp` (→ `target/release/`).

Beispiel für **Linux** (Form je nach Client). Ersetzen Sie beide Pfade und den Schlüssel.
Auf dem Mac genügt beim Standard-Socket der Schlüssel in `env`. Unter [Windows](#windows)
verwenden Sie den kopierten Eintrag ohne Socket.

```json
{
  "mcpServers": {
    "girocrab": {
      "command": "/Pfad/zu/girocrab-mcp",
      "env": {
        "GIROCRAB_API_SOCKET": "/run/user/1000/girocrab/girocrab.sock",
        "GIROCRAB_API_TOKEN": "gcapi_…"
      }
    }
  }
}
```

Verbindung von der Kommandozeile prüfen: `girocrab-mcp --check` (mit `--json` als eine JSON-Zeile mit
`problem` und `message`; Exit-Codes und Namen nennt `girocrab-mcp --help`).

Den Schlüssel nie als Argument übergeben (die Befehlszeile ist für andere Programme sichtbar):
`GIROCRAB_API_TOKEN` im Client-Eintrag verwenden. Nur unter Unix sind auch `--token-file <Datei>`
(Datei nur für Sie lesbar) sowie `--socket` oder `GIROCRAB_API_SOCKET` für den Socket-Pfad möglich.

| Tool | Methode | Hinweis |
|---|---|---|
| `get_info` | `info` | |
| `list_accounts` | `accounts` | Ergebnis als `items` in `structuredContent` |
| `list_categories` | `categories` | Ergebnis als `items` in `structuredContent` |
| `list_transactions` | `transactions` | gleiche Parameter wie die Methode |
| `get_summary` | `summary` | `date_from` und `date_to` sind Pflicht |
| `list_tags` | `tags` | Ergebnis als `items` in `structuredContent` |
| `set_category` | `set_category` | nur mit erlaubten Änderungen |
| `set_tags` | `set_tags` | nur mit erlaubten Änderungen |
| `set_splits` | `set_splits` | nur mit erlaubten Aufteilungsänderungen |
| `list_rules` | `rules` | Ergebnis als `items` in `structuredContent` |
| `list_account_groups` | `account_groups` | |
| `create_rule` | `create_rule` | nur mit erlaubtem Anlegen von Regeln |

Alle Tools außer `set_category`, `set_tags`, `set_splits` und `create_rule` sind als nur lesend markiert
(`readOnlyHint`); `set_category` und `set_tags` tragen `destructiveHint: true` (eine Kategorie kann
ersetzt werden) und `idempotentHint: true`, `set_splits` trägt `destructiveHint: true` und
`idempotentHint: false` (wird nach einer Verbindung ohne Antwort nicht erneut geschickt), `create_rule` `destructiveHint: false` und
`idempotentHint: false` (jeder Aufruf legt eine weitere Regel an). Beschreibungen und Eingabeschemas liefert
`tools/list`. Ist GiroCrab gesperrt, ausgeschaltet oder nicht gestartet, sind alle Verbindungen belegt
(`busy`) oder passt bzw. fehlt der Schlüssel, liefert der Tool-Aufruf einen lesbaren Fehler (`isError`),
den der Assistent weitergeben kann. Unterstützte MCP-Versionen: 2025-06-18, 2025-03-26, 2024-11-05.
