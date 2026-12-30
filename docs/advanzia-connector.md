# Advanzia-Konnektor

<!-- sync:connector-note:start -->
> **Hinweis / Note:** Dieser Connector ist ein unabhängiges Community-Projekt und steht in keiner Verbindung zum Anbieter Advanzia Bank. Schnittstelle: inoffiziell. Bei inoffiziellen Schnittstellen kann die Nutzung gegen die Nutzungsbedingungen des Anbieters verstoßen.
> This connector is an independent community project and is not affiliated with Advanzia Bank. Interface: unofficial. Using unofficial interfaces may violate the provider's terms of service.
>
> **Funktionen / Features:** Umsätze ✓ · Salden ✓ · Depot – · Depot-Aktivitäten – · Überweisung – · Dauerauftrag – · PDF/Postfach ✓
> Features: Transactions ✓ · Balances ✓ · Securities – · Securities activity – · Transfers – · Standing orders – · PDF/post box ✓
<!-- sync:connector-note:end -->

Der Konnektor unterstützt drei getrennte Advanzia-Portale:

- Kreditkarten über `https://mein.advanzia.com/`
- Gebührenfrei-Kreditkarten über `https://mein.gebuhrenfrei.com/`
- Tagesgeldkonto über `https://mein.advanziakonto.com/`

Das Portal wird bei der Einrichtung ausdrücklich gewählt und bleibt an den Zugang
gebunden. Die Unterstützung richtet sich nach dem verwendeten Portal, nicht nach
dem Namen auf der Karte. Andere Advanzia-Portale sind nicht abgedeckt.

Das Gebührenfrei-Portal hat dieselbe Anmeldeseite und dieselben Schnittstellen wie
`mein.advanzia.com`, aber eigene Adressen. Es nutzt deshalb denselben
Kreditkartenabruf, fest an seine eigenen Adressen gebunden.

Ein Gebührenfrei-Zugang hat im Tresor eine eigene Kennung
(`advanzia:gebuhrenfrei`). Derselbe Benutzername bei beiden Kreditkartenportalen
ergibt deshalb zwei Zugänge, auch nach dem Abgleich zwischen Geräten. App-Versionen
ohne dieses Portal zeigen den Zugang nicht an und rufen ihn nicht ab; die bereits
geladenen Konten und Umsätze bleiben dort sichtbar. Zugänge aus
den ersten Testständen ohne eigene Kennung werden beim Öffnen des Tresors umgestellt.

## Funktionsumfang

- Ersteinrichtung mit Benutzername, Passwort, Portalauswahl (Kreditkarte,
  Gebührenfrei oder Tagesgeld) und Auswahl SMS oder Advanzia-App.
- Optionale lokale Passwortspeicherung im Apple-Schlüsselbund.
- Derselbe Hintergrundablauf bei Einrichtung und späteren Abrufen.
- Native Eingabe eines SMS-Codes beziehungsweise Hinweis auf die App-Freigabe.
- Explizit zugeordnetes Kreditkarten- oder Tagesgeldkonto, Bankkontostand und
  Umsätze.
- Beim Tagesgeldkonto ist die IBAN die stabile Kontokennung; Umsätze der letzten
  24 Monate werden aus dem Deposit-Portal geladen.
- Stabile Buchungskennungen und konservative Behandlung von Vormerkungen.

- PDF-Monatsabrechnungen beim regulären Abruf und manuell unter
  „Dokumente / Kontoauszüge“ auf macOS, iOS und Linux.

Der Kreditkartenzugang unterstützt eine Karte pro Login; der Tagesgeldzugang
ein Konto pro Login. macOS und iOS nutzen WebKit, Linux das sichtbare
Qt-WebEngine-Fenster mit manueller Bank-Anmeldung; Gebührenfrei- und
Tagesgeldportal sind derzeit in der macOS-/iOS-App verfügbar, die
Linux-Oberfläche führt weiterhin nur `mein.advanzia.com`. Der Konnektor bleibt in der Bankmatrix als
`TestingWanted` gekennzeichnet.

## Einstellungen und Kreditrahmen

Benutzername, Passwortspeicherung, Portal und Freigabeverfahren werden unter
**Einstellungen › Banken** am Advanzia-Zugang gepflegt. Dort lässt sich auch die
gespeicherte Web-Sitzung löschen. Das gilt für Kreditkarte und Tagesgeld.

In den Kontoeinstellungen einer einzelnen Advanzia-Kreditkarte lässt sich
**Beanspruchten Kreditrahmen anzeigen** aktivieren. Der Betrag kann offene
Autorisierungen enthalten. Fehlende oder ältere Bankwerte lassen den offiziellen
Saldo in der Anzeige stehen. Limit und Verfügbarkeit müssen aus demselben
vollständigen Abruf stammen. Fehlt das Limit im Abruf, kann das zuletzt bekannte
Limit gespeichert bleiben. Die Verfügbarkeit für den Abgleich fehlt bis zum
nächsten vollständigen Abruf. Die lokale API liefert die zugrunde liegenden
Bankwerte unabhängig von der Anzeigeoption (siehe [lokale API](local-api.md)).

## Architektur und Sicherheitsgrenzen

`connectors/advanzia.rs` stellt einen Browseradapter für `BankConnector` bereit.
Der normale Rust-Anmeldepfad signalisiert `BrowserLoginRequired`. Die Swift-Oberfläche
führt die WebKit-Anmeldung aus und importiert Kreditkartendaten über
`Vault.import_advanzia_capture` sowie Tagesgelddaten über
`Vault.import_advanzia_tagesgeld_capture` – jeweils ausschließlich ausgewählte
Felder und einen geprüften Bankkontostand. Beim Kreditkartenabruf liefert
`/api/accounts/…/details` zusätzlich `creditLimit` (Kreditrahmen) und `openToBuy`
(aktuell verfügbar). Der gemeinsame Kontospeicher übernimmt gültige Werte getrennt
vom Saldo. Fehlt der verfügbare Betrag im neuen Abruf, wird der vorige Wert
verworfen. Fehlende oder ungültige optionale Beträge blockieren den Abruf nicht.
Ein fehlender Kontostand wird nicht geschätzt. Ein gemeldeter Nullsaldo ist gültig.
Die Tagesgeld-API liefert Beträge als Euro-Dezimalzahlen; der Core wandelt sie
streng in Cent um. Datum, Währung, IBAN und Buchungsreferenz werden validiert.

`AdvanziaWorkflow` besitzt den Ablauf unabhängig vom sichtbaren Dialog. Die
WebKit-Ansicht bleibt im Hintergrund eingebettet. Die vollständige Bankseite
öffnet sich nur nach ausdrücklicher Auswahl als Ausweichmöglichkeit. Der Workflow
übernimmt Daten nach Anmeldung und Kontozuordnung automatisch; ein fehlgeschlagener
Import wird nicht in einer Schleife wiederholt.

Jeder Zugang erhält im verschlüsselten Tresor einen zufälligen Profil-Namensraum.
Dieser trennt WebKit-Sitzungen und Schlüsselbundeinträge. Ein geänderter Benutzername
wechselt den Namensraum. Tresorwechsel und Abbruch beenden den laufenden Workflow.
Passwörter bleiben lokal, sind nicht synchronisierbar und werden nicht in den
Rust-Konnektor, Umsatzdaten oder Protokolle übernommen. Tests verwenden einen
injizierten Schlüsselbund im Arbeitsspeicher.

Die Automatisierung prüft die exakten HTTPS-Ursprünge des gewählten Portals:
`id.advanzia.com`/`mein.advanzia.com` und
`id.gebuhrenfrei.com`/`mein.gebuhrenfrei.com` für Kreditkarten sowie
`id.advanziakonto.com`/`mein.advanziakonto.com` für Tagesgeld. Ein SMS-Code wird
ausschließlich nach manueller Eingabe an ein eindeutig erkanntes Formular
übergeben. Er wird nicht ausgelesen, gespeichert oder protokolliert. Der
zusätzliche Abruf innerhalb der angemeldeten Sitzung verwendet GET und folgt
keinen Weiterleitungen.

Neue Zugriffe sind die WebKit-Verbindung zu diesen Bankdiensten, ein lokaler
WebKit-Datenspeicher und der lokale Apple-Schlüsselbund. Neue Prozesse und neue
Paketabhängigkeiten werden dafür nicht eingeführt.

## Kontozuordnung, Duplikate und Vormerkungen

Das erste Bankkonto wird ausdrücklich einem neuen oder geeigneten vorhandenen
Kreditkarten- beziehungsweise Tagesgeldkonto zugeordnet. Unterschiedliche Bankkennungen dürfen nicht
unbemerkt auf dasselbe Konto zeigen. Bekannte Konto- und Buchungskennungen aus
früheren experimentellen Versionen werden bei eindeutig bestätigter Zuordnung
erhalten. Gelöschte Buchungen und widersprüchliche Kennungen werden berücksichtigt.
Die Duplikaterkennung beruht nicht allein auf Betrag, Datum und Händler.

Vormerkungen beeinflussen den gemeldeten Bankkontostand und dessen laufende
Salden nicht. Der frisch geladene aktuelle Abruf liefert den vollständigen
Bestand offener Vormerkungen je Karte. Ältere Umsatzseiten liefern ausschließlich
gebuchte Umsätze. Nach einem erfolgreichen Abruf blendet GiroCrab Vormerkungen
aus, die in der aktuellen Antwort fehlen. Eine gültige leere Liste blendet alle
bisherigen Vormerkungen der Karte aus. Bei einem Fehler bleiben sie erhalten.

Wenn Advanzia eine ausgeblendete Vormerkung unter derselben Kennung erneut als
offen meldet, wird sie mitsamt ihren bisherigen Angaben wieder sichtbar. Die
Tresorsynchronisierung übernimmt den neueren gemeldeten Stand. Eine dauerhaft
gelöschte Vormerkung bleibt gelöscht. Bereits vorhandene Löschmarkierungen ohne
Herkunftsangabe bleiben ebenfalls erhalten. Der gemeldete Kartensaldo bleibt in
allen diesen Fällen maßgeblich.

GiroCrab importiert endgültige Buchungen anhand ihrer Bankreferenz. Nur beim
ersten Import einer Buchung ordnet GiroCrab ihr automatisch eine passende
Vormerkung zu und übernimmt deren manuell gesetzte Kategorie und Notiz.
Trifft die Vormerkung erst danach ein, holt GiroCrab diese Zuordnung bei
späteren Abrufen nicht automatisch nach.

Auf derselben Karte müssen Verwendungszweck, Betrag, Währung und
Transaktionsdatum übereinstimmen. Ist der Verwendungszweck leer oder besteht
er nur aus Leerzeichen, gibt es weder eine automatische Zuordnung noch einen
Vorschlag zur manuellen Bestätigung. Beim Vergleich ignoriert GiroCrab die
Groß- und Kleinschreibung für A bis Z. Das Paar muss unter den bereits
gespeicherten Umsätzen eindeutig sein. Advanzia bestätigt die Zuordnung
nicht durch eine gemeinsame Referenz. Trifft später eine weitere identische
Zahlung ein, kann sich die ursprüngliche Zuordnung als falsch erweisen.

Die Übernahme kann stattfinden, während die Vormerkung noch als offen gemeldet
wird. Sobald die Kategorie tatsächlich übernommen wurde, wird sie an der
Vormerkung entfernt. Ihre Notiz bleibt. Bereits auf der Buchung gesetzte
manuelle Angaben haben Vorrang. Weitere Buchungen mit denselben Merkmalen
werden regulär importiert und erhalten keine Angaben aus der Vormerkung.
Prüfmarkierungen und Tags bleiben am jeweiligen Eintrag.

Der Tresor speichert die Zuordnung unabhängig von späteren Textkorrekturen.
Bei der Tresorsynchronisierung hat eine direkte Änderung oder Löschung von
Kategorie oder Notiz auf der Buchung Vorrang. Eine auf einem zweiten Gerät
geänderte Kategorie der Vormerkung wird nur übernommen, solange die Kategorie
der Buchung noch vom Abgleich verwaltet wird. Andernfalls bleibt die Änderung
an der Vormerkung erhalten. Spätere Änderungen der Notiz an der Vormerkung
werden bei einer bestehenden Zuordnung nicht auf die Buchung übertragen.

Haben zwei Tresorkopien widersprüchliche Paare
zugeordnet, nimmt der Abgleich nur seine eigenen, unbearbeiteten Änderungen
zurück. Unterschiedliche Advanzia-Bankkennungen bleiben auch beim
Tresor-Merge getrennte Umsätze.

Beim Synchronisieren zählt die neueste manuelle Änderung der Kategorie an der
Vormerkung. Wurde sie ausdrücklich gelöscht, entfernt GiroCrab die unveränderte
automatische Kopie auf der Buchung, auch wenn eine Regel die Vormerkung inzwischen
wieder kategorisiert hat. Eine direkt an der Buchung gesetzte Kategorie bleibt erhalten.

Ist die Vormerkung bereits bei einem früheren Abruf verschwunden, findet keine
automatische Übernahme statt. Im Buchungsinspektor kannst du die Zuordnung
auch nach dem Import der Buchung bestätigen, wenn GiroCrab eine eindeutig
passende, ausgeblendete Vormerkung vorschlägt. Bei der Bestätigung übernimmt
GiroCrab Kategorie und Notiz, soweit die Angaben auf der Buchung noch
unbearbeitet sind. Manuell verworfene Vormerkungen sind davon ausgeschlossen.

## PDF-Monatsabrechnungen (#1975)

Der reguläre Abruf übernimmt nach Saldo und Umsätzen fehlende PDFs aus dem
aktuellen Kalendermonat und den 23 Vormonaten. Manuell stehen „Letzte 12 Monate“
und „Alle Kontoauszüge laden“ zur Auswahl. Die Historie endet beim ältesten
vom Portal gelieferten Dokument. Die Einstellung zum Dokumentenabruf des
Bankzugangs gilt auch für Advanzia.

Bei den Kreditkartenportalen kommt die Abrechnungsliste aus
`/api/accounts/{accountId}/statements`; beim Tagesgeldportal aus
`/api/deposit/statements`. Einzelne PDFs kommen jeweils aus demselben Pfad mit
angehängter `statementId`.
Beide Anfragen laufen in der vorhandenen Sitzung als Same-Origin-GET ohne
Redirects. Die Browser-Bridge begrenzt die Liste auf 512 KiB bzw. 600 Einträge,
und jedes PDF auf 8 MiB. Sie prüft HTTP-Status, MIME-Typ und PDF-Signatur.
Der Core validiert die Daten erneut vor der Ablage. Der Abruf verwendet
das bestätigte Konto und die vorhandene Dokumentenablage des Tresors.

Jahr und Monat werden als letzter Kalendertag des Abrechnungsmonats gespeichert.
Die Bank liefert keinen genauen Abschlusstag. Der Core erkennt vorhandene PDFs
am Hash aus Konto-UUID, Abrechnungsmonat und Dateireferenz. So bleiben mehrere
Dateireferenzen pro Monat erhalten und wechselnde Download-UUIDs verursachen
keinen erneuten Download. Bei einer geänderten Dateireferenz kann das Portal
dieselbe Abrechnung erneut liefern. Die Dateireferenz wird nur zur Wiedererkennung
verwendet. Einzelne PDF-Fehler lassen bereits gespeicherte Abrechnungen sowie
den Umsatz- und Saldoimport verfügbar.

Die inoffizielle API wurde in einer angemeldeten Edge-Sitzung geprüft.
Dabei waren 23 Monatsabrechnungen verfügbar und beide Stichproben hatten die
erwartete PDF-Signatur. Maximale Historie, langfristige Stabilität der
Dateireferenz und vollständige PDF-Integrität sind offen. Das
Gebührenfrei-Portal wurde in der macOS-App mit einem echten Zugang geprüft:
Anmeldung mit SMS-Code, Saldo, Umsätze, PDF-Abrechnungen und ein zweiter Abruf
ohne doppelte Buchungen. Die Freigabe per App und Bank-Live-Tests in Qt WebEngine
stehen aus.

## Tests ohne Bankverbindung

Alle automatisierten Advanzia-Tests verwenden erfundene Daten:

```sh
GIROCRAB_SKIP_SWIFT=1 cargo test -q -p girocrab-core advanzia
node --test scripts/test-advanzia-portal.cjs
cd GiroCrabApp
swift test -q --filter Advanzia
```

Vor Swift-Tests müssen die generierten UniFFI-Bindings zum Rust-Stand passen
(`./build-xcframework.sh --check --need-ios`). WebKit-Tests laden ausschließlich
lokale Testseiten. Abgedeckt sind unter anderem Ursprungskontrolle,
Anmeldezustände, manuelle SMS-Übergabe, App-Auswahl, automatische Übernahme,
Schlüsselbundfehler, Profiltrennung, explizite Kontozuordnung, Nullsaldo,
Kennungskompatibilität, Tombstones, vollständigen Vormerkungsbestand, freigegebene Reservierungen und
gebuchte Umsätze mit abweichendem Betrag. Für das Tagesgeldportal kommen
IBAN-Erkennung, Euro-Beträge, Portalwechsel-Schutz und der Deposit-Auszugspfad
hinzu.

Die Offline-Tests beweisen keine dauerhafte Kompatibilität mit dem Bankportal.
Änderungen am Portal können Anpassungen an Erkennung und Skripten erfordern.
