# Logos (UI-Aufbau)

Diese Seite beschreibt, wie GiroCrab Logos aus dem Internet lädt und zeigt: den Abschnitt **Einstellungen › Allgemein ›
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

Konto- und Depotzeilen behalten das Symbol ihrer Kontoart. Wo die Zuordnung unklar ist, das Logo fehlt oder ein Fehler
auftritt, bleibt das Symbol beziehungsweise die Kachel.

## Einstellungen › Allgemein › Logos

| Element | Inhalt |
| --- | --- |
| Logos aus dem Internet laden | Aus, DuckDuckGo oder Google (Einstellung `merchants.online_logos` im Tresor, auf allen Plattformen derselbe Schlüssel) |
| Logo-Cache leeren | Leert die zwischengespeicherten Logos aller Einheiten |

Gesendet wird nur die Website-Domain (zum Beispiel `lidl.de`), keine Beträge, keine Kontodaten, kein Name des Nutzers. Der
Fußtext nennt die Stellen und weist darauf hin, dass, wer die Händler-Logos schon eingeschaltet hat, damit auch die Logos der
Banken sieht. Wer „Aus“ wählt, sieht auch schon zwischengespeicherte Logos sofort nicht mehr. Ein Anbieterwechsel zeigt vorhandene
Logos weiter und lädt fehlende vom neuen Anbieter; der Cache gilt je Domain, nicht je Anbieter.

Der Schalter hängt nicht an der Händlererkennung: Auch bei ausgeschalteter Erkennung erscheinen die Logos der Banken.

## Wie ein Institut erkannt wird

Immer über eine stabile Kennung, nie über den Namen, den der Nutzer sieht. In dieser Reihenfolge (Kern,
`institution_domain`):

1. **Konnektor des Kontos** (Broker, Direktbanken, Bausparkassen, Zahlungsdienste). Eine Kartenanmeldung zählt nur für
   Karten; PayPal und Amazon hinter einem fremden Login werden bei Zahlungsdiensten über den genauen Bankname erkannt.
2. **BIC-Institutscode:** Aus der BIC, die zur IBAN des Kontos gehört (nachgeschlagen im Bundesbank-Verzeichnis), zählen die ersten vier Zeichen der BIC. Das gilt nur für Institute, deren Code ihnen allein gehört.
3. **Marke einer Gruppe**, wenn die Bank im Bundesbank-Verzeichnis „Sparkasse“ oder „Volksbank“ / „Raiffeisenbank“ /
   „VR Bank“ heißt: Sparkasse Frankfurt zeigt das Logo der Sparkassen, Volksbank Göttingen das der Volks- und
   Raiffeisenbanken. Eine Bausparkasse zählt nicht als Sparkasse.

In der Liste „Verbundene Banken“ zählt nur der Konnektor des Zugangs (`institution_domain_for_connection`); ein allgemeiner
FinTS-Zugang nennt sein Institut nicht. Eine **Gruppe** in „Nach Bank“ bekommt ein Logo nur, wenn alle ihre Konten dieselbe
Domain nennen. Die Gruppe richtet sich nach dem Bankname des Kontos (ersatzweise dem Anzeigenamen des Zugangs). Ein eigener
Bankname aus den Kontoeinstellungen („Bank in der Seitenleiste“, `KONTO_EINSTELLUNGEN_UI.md`) ändert nur die Zeile unter dem
Kontonamen: weder die Gruppe noch ihr Logo hängen daran.

**Bewusste Doppelung:** Banken, PayPal und Amazon stehen auch im Händlerverzeichnis, mit derselben Domain. Das
Verzeichnis findet sie über Buchungstext, die Zuordnung der Institute über eine feste Kennung. Ein Folge-Schritt kann die
Domain aus dem Verzeichnis ableiten.

## Darstellung

Das Logo ersetzt das Symbol im Gruppenkopf in „Nach Bank“ (`SectionHeader`, `InstitutionLogoIcon`, 20 pt, wächst mit der
Schriftgröße, weiße Kachel mit Rand) und die Kachel mit Kürzel in „Verbundene Banken“ (30 pt). Kompakt und Großzügig ändern
daran nichts. Im Bug-Report-Bild (#301) bleiben Logos bekannter Marken sichtbar wie Konnektor- und Banknamen.
