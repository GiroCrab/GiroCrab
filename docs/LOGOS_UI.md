# Logos (UI-Aufbau)

Diese Seite beschreibt, wie GiroCrab Logos aus dem Internet lädt und zeigt: den Abschnitt **Einstellungen › Darstellung ›
Logos** (`LogoSettingsSection`) und die Stellen, an denen ein Logo erscheint. Sie gilt für macOS. Die Zuordnung eines
Instituts zu seiner Domain liegt im Kern (`girocrab-core/src/institutions.rs`), das Laden und Zwischenspeichern in
`insights.rs` (`fetch_logo`, `get_merchant_logo_png`).

## Grundprinzip

Ein Logo gehört zu einer Einheit, die über eine **Website-Domain** gefunden wird. Es gibt **einen** Schalter, **einen**
Anbieter und **einen** Cache für alle Einheiten. Aus ist der Standard; dann zeigt GiroCrab mitgelieferte Markenzeichen,
sonst Monogramme und Symbole, und es geht kein Netzzugriff hinaus.

| Einheit | Wo das Logo erscheint | Wie die Domain gefunden wird |
| --- | --- | --- |
| Händler | Buchungsliste, Inspektor, Sparpläne | Händlerverzeichnis nach Name (`merchants.tsv`, `HAENDLER_UI.md`) |
| Bank, Broker, Zahlungsdienst | Gruppenkopf in „Nach Bank“, Liste „Verbundene Banken“ (`BANKEN_EINSTELLUNGEN_UI.md`) | Stabile Kennung des Zugangs, siehe unten |
| Wertpapierposition (ETF, Fonds, Aktie) | Positionstabelle in Depot und Vermögen (`DEPOT_UND_VERMOEGEN_UI.md`) | ISIN oder WKN, sonst der Name der Position im Verzeichnis, siehe unten |

Konto- und Depotzeilen (die Konten selbst) zeigen das Logo ihrer Bank, solange „Bank-Logos in der Seitenleiste“ an ist (Standard), sonst das Symbol ihrer Kontoart; siehe unten. Ein Symbol, das der Nutzer unter „Symbol & Farbe“ selbst gewählt hat, geht dem Logo vor; „Standardsymbol“ bringt das Logo zurück. Wo die Zuordnung unklar ist, das Logo fehlt oder ein Fehler
auftritt, bleibt das Symbol beziehungsweise die Kachel.

## Einstellungen › Darstellung › Logos

| Element | Inhalt |
| --- | --- |
| Logos aus dem Internet laden | Aus, DuckDuckGo oder Google (Einstellung `merchants.online_logos` im Tresor, auf allen Plattformen derselbe Schlüssel) |
| Bank-Logos in der Seitenleiste | An: ein Konto zeigt in der Seitenleiste das Logo seiner Bank statt seines Symbols (macOS und iOS/iPadOS). Ein selbst gewähltes Kontosymbol bleibt (`Account.custom_symbol`, auch unter Linux); sonst bleibt das Symbol, solange das Logo lädt, fehlt oder die Bank unbekannt ist. Nicht bei „Nach Bank“: dort trägt schon der Gruppenkopf das Logo. Kompakte und großzügige Dichte zeigen es gleich. Tresor-Einstellung `logos.accounts`, Standard an, nur wirksam mit Anbieter (`AppModel.accountLogos`). Aus: das Symbol des Kontos, das der Nutzer selbst wählen kann |
| Logos in der Depotansicht | siehe „Wertpapierpositionen“ |
| Logo-Cache leeren | Leert die zwischengespeicherten Logos aller Einheiten |

Gesendet wird nur die Website-Domain (zum Beispiel `lidl.de`), keine Beträge, keine Kontodaten, kein Name des Nutzers. Der
Fußtext nennt die Stellen und weist darauf hin, dass, wer die Händler-Logos schon eingeschaltet hat, damit auch die Logos der
Banken sieht. Wer „Aus“ wählt, sieht auch schon zwischengespeicherte Logos sofort nicht mehr. Ein Anbieterwechsel zeigt vorhandene
Logos weiter und lädt fehlende vom neuen Anbieter; der Cache gilt je Domain, nicht je Anbieter. Findet ein Anbieter kein Logo,
merkt sich der Tresor das 7 Tage lang, aber nur für diesen Anbieter.

Der Schalter hängt nicht an der Händlererkennung: Auch bei ausgeschalteter Erkennung erscheinen die Logos der Banken.

## Wie ein Institut erkannt wird

Immer über eine stabile Kennung, nie über den Namen, den der Nutzer sieht. In dieser Reihenfolge (Kern,
`institution_domain`):

1. **Konnektor des Kontos** (Broker, Direktbanken, Bausparkassen, Zahlungsdienste; Bitcoin-Wallets bekommen das Logo von bitcoin.org). Eine Kartenanmeldung zählt nur für
   Karten; PayPal und Amazon hinter einem fremden Login werden bei Zahlungsdiensten über den genauen Bankname erkannt.
2. **BIC-Institutscode:** Aus der BIC, die zur IBAN des Kontos gehört (nachgeschlagen im Bundesbank-Verzeichnis), zählen die ersten vier Zeichen der BIC. Das gilt nur für Institute, deren Code ihnen allein gehört.
3. **Marke einer Gruppe**, wenn die Bank im Bundesbank-Verzeichnis „Sparkasse“ oder „Volksbank“ / „Raiffeisenbank“ /
   „VR Bank“ oder „Sparda“ heißt: Sparkasse Frankfurt zeigt das Logo der Sparkassen, Volksbank Göttingen das der Volks- und
   Raiffeisenbanken, Sparda-Bank Hessen das der Sparda-Banken. Eine Bausparkasse zählt nicht als Sparkasse.

In der Liste „Verbundene Banken“ zählt nur der Konnektor des Zugangs (`institution_domain_for_connection`); ein allgemeiner
FinTS-Zugang nennt sein Institut nicht. Eine **Gruppe** in „Nach Bank“ bekommt ein Logo nur, wenn alle ihre Konten dieselbe
Domain nennen. Die Gruppe richtet sich nach dem Bankname des Kontos (ersatzweise dem Anzeigenamen des Zugangs). Ein eigener
Bankname aus den Kontoeinstellungen („Bank in der Seitenleiste“, `KONTO_EINSTELLUNGEN_UI.md`) ändert nur die Zeile unter dem
Kontonamen: weder die Gruppe noch ihr Logo hängen daran.

**Bewusste Doppelung:** Banken, PayPal und Amazon stehen auch im Händlerverzeichnis, mit derselben Domain. Das
Verzeichnis findet sie über Buchungstext, die Zuordnung der Institute über eine feste Kennung. Ein Folge-Schritt kann die
Domain aus dem Verzeichnis ableiten.

## Wertpapierpositionen

Die Zuordnung liegt im Kern (`institutions::security_logo_domain`, FFI `securityLogoDomain(isin:wkn:name:)`) und nutzt
dasselbe Verzeichnis wie die Händler (`merchants.tsv`). Reihenfolge:

1. **ISIN oder WKN** einer Zeile des Händlerverzeichnisses (ETF, Emittent, Aktie).
2. **ISIN** (oder, wenn das Depot keine liefert wie bei comdirect, die 6-stellige **WKN**) in `securities.tsv`: eine Zeile je Wertpapier mit der Website des Unternehmens oder des ETF-Anbieters (`girocrab-core/data/`, nach ISIN
   sortiert, nur Hostnamen). Ein exakter Treffer ohne Suchwörter, sie erfasst also nie einen Buchungstext. Die Datei steckt in der App,
   es wird nichts nachgeladen. Sie wird von Hand gepflegt (siehe unten).
3. **Name der Position**, wie ein Buchungstext verglichen: „iShares Core MSCI World UCITS ETF (Acc)“ trifft die ETF-Zeile,
   „Xtrackers MSCI World Swap UCITS ETF 1C“ den Emittenten. Eine genauere ETF-Zeile steht vor ihrem Emittenten. Suchwörter
   gelten ab dem Wortanfang; Emittentenzeilen tragen deshalb nur lange, eindeutige Namen, keine kurzen Kürzel.
   Die Kurzformen, in denen Banken ETF-Namen liefern (`ISHSIII-…`, `X(IE)-…`, `VANG.FTSE…`), stehen in
   `SECURITY_NAME_PREFIXES` (`merchants.rs`): Sie zählen nur am Anfang eines Positionsnamens, nie in einem Buchungstext, und
   gehen den Suchwörtern vor.
4. Sonst **kein Logo**. Es wird nicht geraten, ein falsches Logo ist schlimmer als das Klassensymbol.

Aus dem Händlerverzeichnis zählen nur ETF-, Emittenten- und Aktienzeilen; die Marke eines Händlers (Amazon, Netflix) leiht einer Position kein Logo.
Eigene Sachwerte fragen nie nach einem Logo, ihr Name ist persönlich. Bei eingeschalteten Logos steht die Kachel immer vor dem Namen (30 pt): mit
Logo das Logo, sonst das Symbol der Klasse (ETF und Fonds Kurve, Aktie Balken, Anleihe Prozent, Krypto Münze), damit die
Zeilen im Raster bleiben, auch während ein Logo nachlädt. Wie der Name wird sie bei verdeckten Bezeichnungen ausgeblendet
(`.sensitive(.labels)`).

Schalter: Einstellungen › Darstellung › Logos › „Logos in der Depotansicht“ (Tresor-Einstellung `logos.positions`, Standard an).
Aus, oder ohne Logo-Anbieter, hat die Tabelle gar keine Kachel (reine Tabelle) und fragt nach nichts (`AppModel.positionLogos`).
Der Schalter gilt nur für Positionen; Händler folgen allein dem Anbieter, die Konten der Seitenleiste haben einen eigenen Schalter. Der Text unter „Logos“ nennt die Positionen, weil mit der Domain eines Emittenten oder Unternehmens erkennbar wird, welches Wertpapier jemand hält.

### `securities.tsv` pflegen

Die Datei ist eine von Hand geprüfte Startliste (Stand 2026-12-01, 58 Zeilen), kein Erzeugnis eines Skripts im Repo. Entstanden ist sie so:
- **Auswahl:** zwei Listen aus den Registern der ESMA (FIRDS und FITRS, Vollständige Dateien vom 2026-11-28): die 30 Aktien (Stamm-, Vorzugs-,
  Wandelaktien, Hinterlegungsscheine) mit der höchsten durchschnittlichen Geschäftszahl pro Tag (Kennzahl der ESMA für den wichtigsten Markt der ISIN; nur Aktien, die an einem
  deutschen Handelsplatz gehandelt werden), und die 30 Aktien mit ISIN-Präfix DE, gleich gerankt. Das misst Handelsaktivität, nicht die Bestände deutscher Depots; die zweite
  Liste gleicht aus, dass oben sonst fast nur US-Werte stehen. Die Kopfzeile der Datei nennt Quelle und Umgestaltung, wie es die
  Weiterverwendungsbedingungen der ESMA verlangen. Es wurde kein Index nachgebaut und keine Indexzusammensetzung übernommen.
- **Website:** die offizielle Website zur ISIN aus Wikidata (CC0), gekürzt auf die Hauptdomain. Alle Zeilen wurden angesehen. Wo die Quellen
  mehrere Adressen nannten, veraltet waren oder auf eine Landesseite, Tochter oder Marke zeigten, gilt **die Seite des börsennotierten
  Emittenten**. Übernommene, privatisierte und aufgelöste Firmen, alte Kennungen und Anleihen stehen nicht darin. Zwei Titel der Listen fehlen,
  weil die Wikidata-Abfrage keine verwendbare Website zur ISIN lieferte; eine Domain wird nicht geraten.

**Eine Zeile ergänzen oder ändern:** eine Zeile je Schlüssel (`Schlüssel<Tab>Domain<Tab>Name`), nur der Host der Hauptdomain. Der Schlüssel ist
eine ISIN, oder die 6-stellige WKN für ein Depot, das keine ISIN liefert (comdirect); beide stehen sortiert in derselben Spalte. Die Zeile
trägt die Website des Unternehmens, bei einem ETF mit einem Namen ohne Anbieter die des ETF-Anbieters. Der Test `securities` prüft Format,
Sortierung und Eindeutigkeit. Vorher die Domain gegen die Seite des Emittenten prüfen und das Logo im Anbieter ansehen: ein falsches Logo ist
schlimmer als keins. ETFs, deren Name den Anbieter nennt, gehören nicht hierher: der Anbieter steht als Zeile (`EtfIssuer`) in
`merchants.tsv` und findet sie über den Namen. Ohne Treffer im Verzeichnis (ISIN/WKN in `merchants.tsv`, ISIN oder WKN hier, Name des
Emittenten) zeigt die Position das Klassensymbol, nie ein geratenes Logo.

## Darstellung

Das Logo ersetzt das Symbol im Gruppenkopf in „Nach Bank“ (`SectionHeader`, `InstitutionLogoIcon`, 20 pt, wächst mit der
Schriftgröße, weiße Kachel mit Rand) und die Kachel mit Kürzel in „Verbundene Banken“ (30 pt). Kompakt und Großzügig ändern
daran nichts. Im Bug-Report-Bild (#301) bleiben Logos bekannter Marken sichtbar wie Konnektor- und Banknamen.
