# Konzept: Kontoauszüge aus der ING-Post-Box

Status: **umgesetzt; Anmeldung, Liste und Download an einem echten Zugang geprüft, vollständiger Abruf über die App steht aus** (`girocrab-core/src/connectors/ing_postbox.rs`, #1465) · Bezug: Dokumentenabruf-Konzept (Diskussion #2321)\
Grundlage: ein Abrufprotokoll eines Web-Abrufs der ING-Post-Box (Dezember 2026) und der vorhandene Code
(`opel.rs`, `comdirect_postbox.rs`). Alle Namen, Nummern und Werte
unten sind Platzhalter.

## 1. Kurzfassung

- **FinTS liefert bei der ING keine Kontoauszüge.** In den Bankparametern (BPD) fehlen HKEKA, HKEKP und HKKAA. Die
  Meldung von GiroCrab, dass der Abruf über FinTS nicht möglich ist, stimmt.
- **Die PDFs liegen in der Post-Box des Online-Bankings** (`banking.ing.de`). Man kommt nur über eine Web-Anmeldung mit
  Freigabe in der ING-App heran.
- **Vorschlag:** Ein optionaler Post-Box-Abruf neben dem FinTS-Zugang, nach dem Muster von `FintsWithPostbox`
  (comdirect, #838). Seiten und Formulare liest er wie `opel.rs`. Er legt keine Konten und Umsätze an. Schlägt er fehl,
  werden nur die Dokumente übersprungen, der FinTS-Abruf läuft weiter.
- **Kosten für den Nutzer:** eine zusätzliche Freigabe in der ING-App pro Post-Box-Abruf. Deshalb läuft er nur nach
  Zustimmung, höchstens alle 7 Tage und nie im Hintergrund.

## 2. Ablauf im Online-Banking (beobachtet)

Die Anwendung ist mit Apache Wicket gebaut. URLs mit `?x=…` oder `?<n>-…` sind Wicket-Seitenversionen und gelten nur
für die laufende Sitzung: Man muss sie aus der jeweils letzten Seite lesen, nie fest einbauen.

```
GET  https://banking.ing.de/app/obligo
     -> 302 zu https://access.ing.de/delogin/oauth/authorize?client_id=ibbr&scope=…&code_challenge=…(S256)&state=…&nonce=…
     -> 302 zu https://access.ing.de/delogin/w/login
GET  /delogin/w/login                       -> Wicket-Formular: view:alias:alias (Zugangsnummer),
                                               view:secret:secret (PIN), Knopf view:next-inline
POST <action des Formulars>                 -> Seite „Log-in bestätigen“ (Freigabe in der ING-App)
                                               oder Fehlerseite (falsche Daten, gesperrt)
POST/GET <Wicket-Ajax-URL …userInteraction-status…>  (etwa alle 1–2 s)
                                            -> <ajax-response> ohne Weiterleitung, solange offen;
                                               <ajax-response><redirect>…/oauth/authorize…</redirect> nach Freigabe
GET  <redirect>                             -> 302 zu banking.ing.de/app/login/oauth2/code/ibbr?code=…&state=…
                                            -> /app/obligo -> /app/postlogin?redirectUri=…&checks=…
GET  /app/postlogin/process                 -> Kontoübersicht (obligo); u. U. eine zweite Prüfrunde (checks=SCA)
GET  /app/obligo/postbox?x=…                -> /app/postbox/postbox?irtref=… (Post-Box)
     Auswahlchips je Inhaber (Einzel- und Gemeinschaftskonten), Wechsel über den href des Chips
POST <Wicket-Ajax> Auswahl erweiterterFilter:zeitraum:zeitraum = MONATE12
     (Werte: MONATE3, MONATE6, MONATE12, MONATE120, DATUM)
                                            -> Tabelle neu: Zeilen `ibbr-table-row`, ungelesen mit `postbox-unread`
     Spalten: Dokumentart („Kontoauszug“ …), Betreff (Produkt, Kontonummer, IBAN), Eingangsdatum, Link „Download“
GET  ./postbox?x=…  (href des Download-Links)
                                            -> application/pdf mit Dateiname im Content-Disposition
```

Beobachtet: Der Download markiert das Dokument als gelesen. Das Skript lud nur ungelesene Kontoauszüge und wechselte
danach in die zweite Post-Box (Gemeinschaftskonto).

Offen: ob die Ajax-Abfrage die üblichen Wicket-Header (`Wicket-Ajax: true`, `Wicket-Ajax-BaseURL`) braucht, wie die
Abmeldung aussieht und welche weiteren `checks` bei `postlogin` vorkommen (AGB-Zustimmung, Hinweise, Werbung).

## 3. Einbau in GiroCrab

### 3.1 Struktur

- Neues Modul `girocrab-core/src/connectors/ing_postbox.rs` mit der Web-Seite des Abrufs.
- `FintsWithPostbox` in `comdirect_postbox.rs` wird verallgemeinert: Es umhüllt heute schon einen FinTS-Connector und
  bekommt die Dokumente über die Schnittstelle `PostboxSource` (`begin`/`respond`/`list`/`download`/`stub`/`finish`).
  Die ING bekommt eine eigene `PostboxSource`. Fortschrittsschritte, Fehlertoleranz und Kontozuordnung bleiben
  gemeinsam.
- `persist.rs`: Wo heute `is_comdirect_fints` den Wrapper einsetzt, kommt die ING (BLZ 50010517) dazu. Schalter,
  „zuletzt abgerufen“ und Intervall (`POSTBOX_DAYS`) je Zugang werden von comdirect auf beide Banken verallgemeinert,
  statt einen zweiten Satz Einstellungen anzulegen.
- Seiten lesen mit denselben Hilfsfunktionen wie `opel.rs` (`attr`, `attrs`, `text`, `INPUT` aus `uberspace.rs`), HTTP
  über `http_client` mit eigenem Cookie-Speicher nur für diese Sitzung.

### 3.2 Anmeldung und Freigabe

1. OAuth-Start über `/app/obligo`, den Weiterleitungen folgen (PKCE, `state` und `nonce` erzeugt die Bank selbst).
2. Formular lesen, Zugangsnummer und PIN eintragen, abschicken.
   *Annahme:* Es sind dieselben Zugangsdaten wie beim FinTS-Zugang. Im Prototyp prüfen. Falls nicht, ein eigenes,
   im Tresor gespeichertes Feld.
3. Seite „Log-in bestätigen“ → `Phase::Challenge` mit Hinweis „Bitte in der ING-App freigeben“, so wie bei der
   App-Freigabe in `opel.rs`. Das Warten läuft im Core: Abfrage alle ~1,5 s, Abbruch nach 5 Minuten, sofort
   abbrechbar.
4. Weiterleitung folgen, `postlogin` abarbeiten. **Nie automatisch zustimmen:** Verlangt eine Prüfseite eine
   Zustimmung (z. B. neue AGB), bricht der Abruf mit dem Hinweis ab, sich einmal im Browser anzumelden.
5. Am Ende abmelden (best effort), Cookies und Tokens verwerfen (`zeroize`), nichts davon speichern.

Zwei Freigaben pro Abruf (FinTS und Web) sind unschön, lassen sich aber nicht vermeiden: Die Web-Sitzung kennt die
FinTS-Freigabe nicht. Deshalb nur alle 7 Tage und nur, wenn eingeschaltet.

### 3.3 Liste und Download

- Alle Post-Boxen nacheinander (eine je Inhaberkombination). Zeitraum: beim ersten Abruf
  10 Jahre, danach der kleinste, der das Abruffenster abdeckt. Ist die Liste nicht vollständig lesbar (Zeitraum nicht
  einstellbar, weitere Seiten), scheitert der Abruf und bleibt fällig.
- **Nicht nur ungelesene laden.** Wer ein Dokument im Browser geöffnet hat, soll es trotzdem in GiroCrab bekommen. Wir
  laden jede Zeile, deren Schlüssel noch nicht gespeichert ist.
- Schlüssel (`source_url`): `ing:postbox:<Hash aus Datum und Zeilentext>`. Wicket-Links eignen sich nicht, sie
  ändern sich mit jeder Sitzung. Nennt die Zeile kein Konto, gehen Zugang und Post-Box in den Hash ein. Gleiche Zeilen
  eines Tages bekommen eine laufende Nummer, gezählt ab der ältesten.
- Dokumentart abbilden: „Kontoauszug“ → Kontoauszug, Depot- und Steuerdokumente → entsprechende Typen, sonst
  „Post-Box“. Alle Arten werden geladen, wie beim Online-Archiv der Consorsbank.
- Kontozuordnung: Kontonummer oder IBAN aus dem Betreff gegen die FinTS-Konten des Zugangs abgleichen. Klappt das
  nicht, greift die vorhandene Suche im PDF-Text (`assign_account`).
- Nebenwirkung offen benennen: Der Download markiert Dokumente in der ING-Post-Box als gelesen. Das steht als Hinweis
  am Schalter.

## 4. Datenschutz und Sicherheit

- Keine HTML-Seiten, Formularwerte, Cookies, Tokens oder URL-Parameter (`code`, `state`, `x`, `irtref`) ins Log. Im
  Abruf-Protokoll stehen nur Schritte wie „Anmeldung“, „Freigabe erteilt“, „3 Dokumente geladen“.
- Fehlertexte, die in einen Fehlerbericht gehen können, laufen durch `sanitize_report_text`. Neue Log-Felder bekommen
  einen Test in `report_sanitizer.rs`.
- Die PIN verlässt den Tresor nur für den einen POST und wird danach überschrieben.
- Neue Netzwerkziele: `banking.ing.de` und `access.ing.de`, beide nur über HTTPS. Keine neuen Abhängigkeiten geplant,
  `THIRD_PARTY_NOTICES.md` bleibt unverändert.
- UI: Der neue Schalter zeigt keine personenbezogenen Daten. Die geladenen Dokumente erscheinen in den vorhandenen
  Belege-Ansichten, die bereits `.sensitive()` tragen.

## 5. Stabilität und Grenzen

- Inoffiziell: Die Bank kann Seiten jederzeit ändern. Der Parser erkennt fehlende Elemente und meldet dann
  „Post-Box-Seite nicht erkannt“, statt still nichts zu liefern.
- Keine Umgehung von Sicherheitsabfragen: Die Freigabe macht immer der Nutzer in der ING-App.
- Kein Abruf im Hintergrund, weil eine Freigabe nötig ist.

## 6. Tests

- Synthetische HTML-Fixtures (selbst geschrieben, keine echten Seiten) für Login-Formular, Freigabeseite,
  Ajax-Antwort mit und ohne Weiterleitung, Post-Box mit zwei Inhabern, Tabelle, Download-Antwort.
- Eine Fake-`PostboxSource` für den Wrapper, wie in `connectors/tests/postbox.rs`.
- Zeitabhängige Tests (Freigabe-Timeout) mit `#[tokio::test(start_paused = true)]`.

## 7. Schritte

1. `FintsWithPostbox` und die Post-Box-Einstellungen von comdirect lösen (ohne Verhaltensänderung, Tests grün).
2. `ing_postbox.rs`: Anmeldung bis Kontoübersicht, mit Fixtures getestet.
3. Post-Box: Inhaber wechseln, Zeitraum setzen, Tabelle lesen, Download.
4. Hookup in `persist.rs` und Schalter in der Zugangs-Einstellung („Kontoauszüge aus der Post-Box abrufen“), Hinweis
   auf die zweite Freigabe und das Gelesen-Markieren.
5. Einmal mit einem echten Zugang prüfen (Freigabe, Zuordnung, keine Dubletten bei zwei Abrufen hintereinander).

## 8. Offene Fragen

- Gleiche Zugangsdaten für FinTS und Web?
- Lässt sich die Web-Sitzung so verlängern, dass Post-Box und weitere Dokumentarten in einem Durchgang gehen?
  (Ja, wenn alles innerhalb einer Anmeldung läuft. Prüfen, wie lange die Sitzung hält.)
- Soll der Abruf auch Dokumente anderer Arten (Depot, Steuer) holen, oder nur Kontoauszüge?
- Einordnung in die geplante Seite **Belege & Postbox › Abruf** aus dem Dokumentenabruf-Konzept.
