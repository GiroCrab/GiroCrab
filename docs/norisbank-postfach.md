# norisbank: Dokumente aus dem Postfach (#2379)

Die norisbank bietet Kontoauszüge nicht per FinTS an (`HKEKA`/`HKEKP` fehlen, #2280). Sie liegen nur im
Postfach des Online-Bankings `meine.norisbank.de`. Umsätze kommen weiter per FinTS.

## Ablauf

- Ein FinTS-Bankzugang mit norisbank-Bankleitzahl (Server `fints.norisbank.de`) hat ein Postfach:
  `Vault::postbox_web_url` liefert dann `https://meine.norisbank.de/`, sonst nichts.
- Die App öffnet das Online-Banking in ihrem Browserfenster. Anmeldung und BestSign-Freigabe macht die
  Nutzerin oder der Nutzer selbst; Zugangsdaten und Cookies speichert GiroCrab dafür nicht.
- Jedes PDF, das dort heruntergeladen wird, geht an `Vault::import_postbox_download` statt in den
  Download-Ordner.

## Warum kein automatischer Abruf

Das Postfach (`postfach.norisbank.de`, `POST /api/gateway/wemo/file/v1/getFiles` für die Liste,
`…/getContent` für ein PDF, `…/setReadStatus` danach) verschlüsselt Anfragen und Antworten zusätzlich zu
HTTPS (Header `X-Transport-Iv`) und entschlüsselt sie erst in der Seite. Der Core ruft diese Endpunkte
deshalb nicht auf. Ein späterer automatischer Abruf müsste in der Seite ansetzen und würde jedes Dokument
als gelesen markieren.

## Zuordnung zum Konto

Die Bank nennt einen Auszug `Kontoauszug_<Konto>EUR_<JJJJ-MM-TT>_KK_<…>.pdf`.

1. `<Konto>` (IBAN oder Kontonummer) wählt das Konto des Zugangs.
2. Sonst die IBAN eines Kontos des Zugangs im PDF-Text.
3. Sonst das einzige Girokonto des Zugangs.
4. Sonst bleibt das Dokument ohne Konto und lässt sich von Hand zuordnen.

Passt eine Regel auf mehrere Konten (z. B. zwei IBANs im Text), bleibt das Dokument ohne Konto, statt der
nächsten Regel zu folgen.

Titel ist „Kontoauszug TT.MM.JJJJ“, Datum das aus dem Dateinamen (ohne Datum im Namen bleibt es leer). Derselbe Dateiname wird je Zugang nur
einmal gespeichert.

Dieselbe Postfach-Plattform nutzen laut ihren Sicherheitsangaben auch Deutsche Bank, Postbank, fyrst und
Miles & More; ob Dateinamen und Ablauf dort gleich sind, ist nicht geprüft.
