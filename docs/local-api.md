# Externe Analyse: lokale Schnittstelle (#136)

Für Entwicklung, Bündelung und lokale Tests siehe [local-api-entwicklung.md](local-api-entwicklung.md).

GiroCrab kann ausgewählte Konten, Buchungen, Kategorien und Summen für Programme auf demselben Mac
lesbar machen, etwa für eigene Auswertungen oder einen KI-Assistenten. Die Schnittstelle ist
standardmäßig aus und lesend: keine Zahlungen, keine Zugangsdaten. Ändern lassen sich nur Kategorien
und Tags von Buchungen, und anlegen lassen sich nur Regeln für geteilte Konten, beides nur, wenn es
eigens erlaubt ist (siehe „Änderungen“).

## Einschalten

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

Programme wie KI-Assistenten können geteilte Daten an einen Cloud-Dienst übertragen. Teilen Sie nur,
was dort verarbeitet werden darf.

## Wann der Zugriff besteht

Nur solange GiroCrab läuft, der eigene Tresor entsperrt ist und angezeigt wird (nie mit den
Demo-Daten, nicht solange noch der Sperrbildschirm zu sehen ist), die Schnittstelle eingeschaltet ist und
ein Zugangsschlüssel existiert. Nur auf dem Mac. Beim Sperren, beim
Wechsel zur Demo und beim Beenden wird der Socket geschlossen und seine Datei entfernt (bleibt sie nach
einem Absturz liegen, erkennt der nächste Start sie über `girocrab.sock.lock` als verwaist und ersetzt sie).

## Verbindung

- Unix-Domain-Socket, kein Netzwerkport:
  `~/Library/Application Support/GiroCrab/local-api/girocrab.sock`
  (Ordner `0700`, Socket `0600`; Verbindungen anderer Benutzer werden sofort geschlossen).
- Eine JSON-Anfrage pro Zeile, eine JSON-Antwort pro Zeile; mehrere Anfragen pro Verbindung. Eine
  letzte Anfrage ohne Zeilenende wird noch beantwortet, bevor die Verbindung endet.
- Höchstens 4 Verbindungen, 64 KiB pro Anfrage; eine Anfrage muss innerhalb von 10 Sekunden vollständig
  ankommen, Verbindungen ohne Anfrage enden nach einer Minute.
- Anfragen werden nacheinander beantwortet; die nächste beginnt erst nach einer Pause so lang wie die
  vorige (höchstens 0,25 s): Die App bleibt bedienbar, auch wenn ein Programm ständig abfragt.
- `girocrab.sock.lock` neben dem Socket legt fest, welche GiroCrab-Instanz ihn bereitstellt.

```
→ {"v":1,"token":"gcapi_…","method":"transactions","params":{"date_from":"2026-01-01","limit":50}}
← {"v":1,"result":{"transactions":[…],"next_cursor":"2026-03-14:4711"}}
```

Fehler: `{"v":1,"error":{"code":"…","message":"…"}}` mit `disabled`, `unauthorized`, `locked`,
`unsupported_version`, `unknown_method`, `invalid_params`, `not_shared`, `read_only` (Änderungen sind
nicht erlaubt), `busy` (zu viele Verbindungen, später erneut versuchen), `internal`. Ohne gültigen Schlüssel verrät keine Antwort etwas über die
Freigabe oder die Daten: Anfragen mit gültigem Format erhalten `unauthorized`, auch wenn die Freigabe
ausgeschaltet ist. Fehlerhafte oder zu große Anfragen, eine fremde Version, `busy` und `locked` werden vor der
Schlüsselprüfung beantwortet.

## Methoden (Version 1)

| Methode | Parameter | Ergebnis |
|---|---|---|
| `info` | – | Version, Anzahl geteilter Konten, geteilte Felder, `allows_edits`, `allows_split_edits`, `allows_rule_edits`, letzter Abruf |
| `accounts` | – | geteilte Konten mit Saldo, Art, Währung, letztem Abruf |
| `categories` | – | Kategorienbaum (`id`, `parent_id`, `name`, `path`, `depth`, `role`, `effective_role`) |
| `tags` | – | Tags (`id`, `name`, `booking_count`: nur Buchungen geteilter Konten) |
| `transactions` | `account_ids`, `date_from`, `date_to`, `category_id`, `include_subcategories`, `uncategorized_only`, `direction` (`income`/`expense`/`all`), `search`, `cursor`, `limit` (1–500, Standard 100; größere Werte werden auf 500 begrenzt) | Buchungen, neueste zuerst, mit `next_cursor` |
| `summary` | `date_from`, `date_to` (höchstens drei Jahre), `account_ids` | Einnahmen/Ausgaben je Währung, Netto-Summen je Kategorie |
| `set_category` | `transaction_ids` (1–500), `category_id` (`null` entfernt sie), `overwrite_manual` | je Buchung `status`, vorherige Kategorie und Quelle |
| `set_tags` | `transaction_ids` (1–500), `add`, `remove` (Tag-Namen) | angelegte Tags, je Buchung `status` |
| `set_splits` | `transaction_id`, `parts` (Liste aus `amount_cents`, optional `uuid`, `category_id`, `note`; `[]` hebt die Aufteilung auf), `overwrite_manual` | die geänderte Buchung im Format von `transactions` |
| `rules` | – | Regeln, die ein geteiltes Konto erreichen, in der Reihenfolge, in der sie greifen (siehe „Regeln“) |
| `create_rule` | `name`, `pattern`, `account_ids` (Pflicht), `category_id`, `field`, `match_kind`, `case_sensitive`, `min_amount_cents`, `max_amount_cents`, `tags`, `apply` | `id` der neuen Regel, bei `apply` auch `changed_transactions` |

Geteilte Konten können zusätzlich `credit_limit_cents` (Kreditlimit) und
`available_credit_cents` (von der Bank gemeldeter verfügbarer Kreditrahmen) enthalten.
Fehlende Werte werden weggelassen. `last_sync_unix` und `balance_date` helfen beim Einordnen des Datenstands.
Die Kreditrahmenwerte werden unabhängig von der Anzeigeoption geliefert. `balance_cents` ist weiterhin der Kontosaldo;
der verfügbare Rahmen wird für diese Ausgabe nicht aus Limit und Saldo berechnet.

Daten im Format `YYYY-MM-DD`, Beträge in Cent (`amount_cents`, negativ = Ausgang). Buchungs-IDs bleiben
für die Lebensdauer einer Buchung gleich. Die Suche steht nur zur Verfügung, wenn Empfänger,
Verwendungszweck, Kontonummern und Notizen geteilt sind, weil sie auch diese Felder durchsucht (Notizen
auch die der Teile einer Splitbuchung).

Jede Buchung nennt `category_source`: `none`, `rule` (von einer Regel gesetzt, die sie wieder ändern
kann) oder `manual` (vom Nutzer gesetzt), dazu ihre `tags` als Namen.

Jede Buchung nennt ihre Art in `flow`: `consumption`, `income`, `investment`, `perk`, `transfer` oder
`loan`. Eine aufgeteilte Buchung hat keine eigene Art, sie nennt `split` und listet in `parts` jeden Teil
mit `uuid`, `amount_cents`, `category_id`, `category_path`, seiner eigenen `flow`, seinen `tags` und
optional seiner `note` (nur mit geteilten Notizen, sonst oder wenn leer weggelassen), so wie
`summary` und die App ihn zählen. Die Teile ergeben zusammen den Betrag der Buchung; die `tags` der
Buchung sind die all ihrer Teile. `parts` enthält immer alle Teile, auch wenn
ein Kategoriefilter nur zu einem davon passt; andere Buchungen haben kein `parts`.

Jede Kategorie nennt ihre Rolle in Auswertungen ([ADR 0003](adr/0003-category-roles.md)): `consumption`,
`income`, `salary`, `investment`, `loan` oder `neutral`. `role` ist die an der Kategorie gesetzte Rolle,
`null`, wenn sie die Rolle der Kategorie darüber übernimmt; `effective_role` ist die Rolle, die gilt (ohne
Rolle bis zur obersten Ebene `consumption`). Die Werte sind nicht dieselben wie `flow` einer Buchung
(Buchungen einer `neutral`-Kategorie haben zum Beispiel `transfer`), und `flow` richtet sich auch nach
Händler, Kontoart und Buchungstext. Eine Erstattung in einer `consumption`-Kategorie hat `flow`
`consumption` mit positivem Betrag, Geld aus einer `income`- oder `salary`-Kategorie `income` mit negativem
Betrag.

## Änderungen

Nur mit dem jeweiligen Schalter unter „Änderungen“, sonst antworten `set_category` und `set_tags` (Schalter „Kategorien und Tags ändern erlauben“) bzw. `set_splits` (Schalter „Aufteilungen ändern erlauben“) mit `read_only`. Alle wirken nur auf Buchungen geteilter Konten; unbekannte, gelöschte oder
nicht geteilte Buchungen melden bei `set_category`/`set_tags` `not_found` und bei `set_splits`
`not_shared`. Alle Änderungen einer Anfrage laufen in einer Transaktion und gehen wie Änderungen in der
App per iCloud an die anderen Geräte.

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
  (`"note": null` oder `""` löscht sie). Ein Teil ohne `category_id` übernimmt die Kategorie, die die
  Buchung vor dem Aufteilen hatte (`"category_id": null` lässt den Teil ohne Kategorie). Neue Teile erben
  die gemeinsamen Tags der Buchung; `note` höchstens 2000 Zeichen. Ungültige Summen, unbekannte
  Kategorien oder UUIDs sowie vorgemerkte oder einem Darlehen zugeordnete Buchungen ergeben
  `invalid_params`. Antwort ist die geänderte Buchung im Format von `transactions`.

Nach einer Änderung lädt GiroCrab die Anzeige neu.

## Regeln (#3101)

`rules` braucht keinen Schalter. Jede Regel nennt `id`, `name`, `category_id` (`null`: die Regel vergibt
nur Tags), `field` (`any` = Empfänger, Verwendungszweck und Buchungstext, `counterparty`, `purpose`,
`booking_text`, `counterparty_iban`), `match_kind` (`keyword` = Wörter getrennt durch `|`, `regex`,
`expression` = Suchausdruck), `pattern`, `case_sensitive`, `min_amount_cents`, `max_amount_cents`,
`account_ids`, `priority` (kleiner = früher), `enabled`, `match_count` und `tags` (Namen).

- Aufgeführt wird eine Regel, die ein geteiltes Konto erreicht: ohne Kontobeschränkung (`account_ids`
  leer = alle Konten, auch nicht geteilte) oder mit mindestens einem geteilten Konto. `account_ids` nennt
  nur die geteilten, `match_count` zählt nur Buchungen geteilter Konten. Ist kein Konto geteilt, ist
  die Liste leer.
- Ein Muster kann einen Namen oder eine IBAN enthalten: `pattern` ist `null`, wenn das Feld der Regel
  nicht geteilt ist (`any` braucht Empfänger und Verwendungszweck, ein Suchausdruck wie die Suche alle vier
  Felder), und wird sonst wie Buchungstexte unkenntlich gemacht. `name` ist oft der Name eines Empfängers
  und wird nur mit Empfänger und Verwendungszweck geteilt, sonst `null`.

`create_rule` nur mit „Regeln anlegen erlauben“, sonst `read_only`:

- `account_ids` ist Pflicht und nennt nur geteilte Konten (sonst `not_shared`): Eine Regel ohne
  Kontobeschränkung würde auch Buchungen nicht geteilter Konten kategorisieren.
- Die Regel darf nur geteilte Felder durchsuchen, nach denselben Regeln wie oben, und IBANs/Kontonummern
  müssen geteilt sein (sonst `not_shared`): Eine Regel durchsucht die vollständigen Texte, in denen die
  Schnittstelle lange Ziffernfolgen sonst unkenntlich macht; über ihre Treffer ließen sie sich ablesen.
- `field` ist standardmäßig `any`, `match_kind` `keyword`. `name` höchstens 200, `pattern` höchstens 1000
  Zeichen. Ein ungültiges Muster, eine unbekannte Kategorie, ein unbekannter Tag (`tags` nennt
  vorhandene Tags; anders als `set_tags` legt `create_rule` keine an) oder eine Regel ohne Kategorie und
  ohne Tags ergibt `invalid_params`.
- Die Regel ist eingeschaltet und greift nach allen vorhandenen Regeln, also nie vor einer des Nutzers;
  sie gilt auch für künftig abgerufene Buchungen.
- `apply`: `none` (Standard) oder `uncategorized`: Die Regel ordnet dann sofort die passenden Buchungen
  ohne Kategorie zu und vergibt ihre Tags, wie „Regeln jetzt anwenden“; gesetzte Kategorien bleiben.
  `changed_transactions` nennt, wie viele Buchungen sich geändert haben.
- Ändern und Löschen von Regeln geht nur in der App.

## MCP-Adapter (`girocrab-mcp`)

Für KI-Assistenten und andere MCP-Clients gibt es einen kleinen Adapter, den der Client selbst startet
und über stdio anspricht (JSON-RPC 2.0, eine Nachricht pro Zeile). Er leitet jeden Tool-Aufruf als
Anfrage an den Socket weiter; den Tresor öffnet er nie und er hängt nicht vom Core ab.

Der Adapter liegt der App bei: `GiroCrab.app/Contents/Helpers/girocrab-mcp` (signiert und notarisiert
mit der App). Einstellungen › Analyse › „Für KI-Assistenten“ zeigt den fertigen Eintrag für die
MCP-Konfiguration mit diesem Pfad, direkt nach dem Erzeugen eines Schlüssels auch mit dem Schlüssel, und
kopiert ihn auf Knopfdruck (mit Schlüssel wird die Zwischenablage nach 60 Sekunden geleert).
„Verbindung testen“ startet das Hilfsprogramm so, wie es der Client tut, und meldet, ob Socket und
Schlüssel passen. In Entwickler-Builds: `cargo build --release -p girocrab-mcp` (→ `target/release/`).

Eintrag in der Konfiguration des MCP-Clients (Form je nach Client):

```json
{
  "mcpServers": {
    "girocrab": {
      "command": "/Pfad/zu/girocrab-mcp",
      "env": { "GIROCRAB_API_TOKEN": "gcapi_…" }
    }
  }
}
```

Verbindung von der Kommandozeile prüfen: `girocrab-mcp --check` (mit `--json` als eine JSON-Zeile mit
`problem` und `message`; Exit-Codes und Namen nennt `girocrab-mcp --help`).

Den Schlüssel nie als Argument übergeben (die Befehlszeile ist für andere Programme sichtbar):
`GIROCRAB_API_TOKEN` im Client-Eintrag oder `--token-file <Datei>` (Datei nur für Sie lesbar). Der
Socket-Pfad lässt sich mit `--socket` oder `GIROCRAB_API_SOCKET` ändern.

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
| `create_rule` | `create_rule` | nur mit erlaubtem Anlegen von Regeln |

Alle Tools außer `set_category`, `set_tags`, `set_splits` und `create_rule` sind als nur lesend markiert
(`readOnlyHint`); `set_category` und `set_tags` tragen `destructiveHint: true` (eine Kategorie kann
ersetzt werden) und `idempotentHint: true`, `set_splits` trägt `destructiveHint: true` und
`idempotentHint: false` (wird nach einer Verbindung ohne Antwort nicht erneut geschickt), `create_rule` `destructiveHint: false` und
`idempotentHint: false` (jeder Aufruf legt eine weitere Regel an). Beschreibungen und Eingabeschemas liefert
`tools/list`. Ist GiroCrab gesperrt, ausgeschaltet oder nicht gestartet, sind alle Verbindungen belegt
(`busy`) oder passt bzw. fehlt der Schlüssel, liefert der Tool-Aufruf einen lesbaren Fehler (`isError`),
den der Assistent weitergeben kann. Unterstützte MCP-Versionen: 2025-06-18, 2025-03-26, 2024-11-05.
