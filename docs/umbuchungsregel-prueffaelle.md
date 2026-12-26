# Prüffälle für die Umbuchungsregel

Für [#3510](https://github.com/GiroCrab/GiroCrab/issues/3510) vor der Umstellung bestehender Tresore.
[ADR 0003](adr/0003-category-roles.md) beschreibt die gewünschte Einordnung.
Die folgenden Beobachtungen beziehen sich auf die [Startregel](https://github.com/GiroCrab/GiroCrab/pull/3793)
aus `149e3f2a`. Sie wird in neuen Tresoren angelegt. Bestehende Tresore bleiben unverändert.

## Einkauf mit Aufladung und Rückzahlung

In einem neuen Testtresor mit allen Startregeln vier Buchungen in derselben Währung
ohne Kategorie und ohne Gegenkonto-IBAN anlegen. Die Angaben sind synthetisch.

| Tag | Konto | Betrag | Text |
|---|---|---:|---|
| 22 | Giro | −30 € | PayPal |
| 22 | Zahlungsdienst | +30 € | Bankgutschrift |
| 23 | Zahlungsdienst | −30 € | Shop, Bankeinzug |
| 24 | Giro | +30 € | PayPal |

Im [Review](https://github.com/GiroCrab/GiroCrab/pull/3793#discussion_r5041460466)
wurden die beiden Buchungen vom 22. als Umbuchung erkannt. Die ältere Startregel
„Eigene Konten“ erfasst wegen „Bankeinzug“ auch den Einkauf. Die neue Regel kann diese
neutrale Einordnung auf die Rückzahlung übertragen. Mit „Shop“ allein bleiben Einkauf
und Rückzahlung im selben Versuch offen.

Prüfziel für eine vollständige Erstattung: Die Aufladung und ihre Gegenbuchung
bleiben neutral. Der Einkauf zählt einmal als Ausgabe, die Rückzahlung mindert diese
Ausgabe um 30 €. Die beobachtete neutrale Einordnung beider Vorgänge ergibt zwar
denselben Saldo, blendet aber den Einkauf und die Erstattung aus.

Vor einer Änderung beide Varianten mit dem vollständigen Regelsatz vergleichen.
Zusätzlich die Aufladung ohne eingebundenes Girokonto prüfen. Entfällt das Stichwort
in der alten Regel, könnte die Aufladung als Einnahme zählen. Bei einer Migration
auch prüfen, wie `is_untouched_starter` unveränderte und bearbeitete Regeln unterscheidet.

## Kategorie mit Vorrang

Für den [Kaffeekassenfall aus ADR 0003](adr/0003-category-roles.md) eine eigene Regel
vor die Startregel stellen. Sie ordnet die 10 € vom Privatkonto einer Konsumkategorie zu.
Erwartung laut ADR: Die 10 € bleiben Ausgabe. Die Umbuchungsregel lässt beide Seiten
in Ruhe. Außerdem bei zwei gleich plausiblen Gegenbuchungen prüfen, dass keine
willkürliche Zuordnung erfolgt.

## Gleiche Zahl in verschiedenen Währungen

Die beiden Buchungen vom 22. isoliert wiederholen, einmal mit −30 EUR und +30 EUR,
einmal mit −30 EUR und +30 USD. Im zweiten Lauf darf daraus kein Gegenbuchungspaar
entstehen. Auch für die Kartenabrechnung mit unterschiedlichen Währungen prüfen
(siehe `service_and_card_pairs_need_the_same_currency`).

## Welche Regel wird angewendet?

Unter [Windows](https://github.com/GiroCrab/GiroCrab/pull/3793#discussion_r5041460479)
arbeitet der Einzelknopf mit dem Formularentwurf. Für Gegenbuchungen ist er gesperrt.
„Regeln anwenden“ führt alle aktiven Regeln aus und kann weitere Buchungen ändern.
Für einen späteren Einzelaufruf eine zweite aktive Regel mit einem eigenen Treffer
anlegen. Prüfen, dass dieser Treffer unverändert bleibt und dass der Aufruf keine
ungespeicherten Formularänderungen speichert.
