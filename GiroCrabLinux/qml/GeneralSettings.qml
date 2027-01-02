import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// SettingsView.swift › GeneralSettings.
ScrollView {
    ScrollBar.vertical: ScrollViewBar {}
    id: pane
    contentWidth: availableWidth
    /// LanguagePreference: { choice: "system" | "de" | "en", system, running }.
    property var language: AppModel.run(() => AppModel.core("language_state")) || ({ choice: "system", system: "de", running: "de" })
    /// AppLanguage.nativeName: language names in their own language, as in the system settings.
    function nativeName(code) { return ({ de: "Deutsch", en: "English" })[code] || code }
    readonly property string effectiveLanguage: language.choice === "system" ? language.system : language.choice
    ColumnLayout {
        width: pane.availableWidth - 40
        x: 20
        spacing: 18
        Item { implicitHeight: 2 }
        // LanguagePreference.swift › LanguageSettingsSection
        SettingsFormSection {
            footer: qsTr("„Systemsprache“ folgt der Sprache Ihrer Arbeitsumgebung (z. B. Systemeinstellungen › Region & Sprache).")
            SettingsFormRow {
                label: qsTr("Sprache")
                AppComboBox {
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: [{ id: "system", title: qsTr("Systemsprache (%1)").arg(pane.nativeName(pane.language.system)) },
                            { id: "de", title: pane.nativeName("de") }, { id: "en", title: pane.nativeName("en") }]
                    textRole: "title"; valueRole: "id"
                    currentIndex: ["system", "de", "en"].indexOf(pane.language.choice)
                    onActivated: {
                        AppModel.run(() => AppModel.core("set_language_choice", { choice: currentValue }))
                        pane.language = AppModel.run(() => AppModel.core("language_state")) || pane.language
                    }
                }
            }
            SettingsFormRow {
                visible: pane.effectiveLanguage !== pane.language.running
                label: qsTr("Die neue Sprache wird nach einem Neustart verwendet.")
                Button {
                    text: qsTr("Neu starten")
                    onClicked: { AppModel.run(() => AppModel.core("request_relaunch")); Qt.quit() }
                }
            }
        }
        // SettingsView.swift › AnnouncementsSettingsSection: one switch, on by default (quiet banner only)
        SettingsFormSection {
            title: qsTr("Mitteilungen")
            CheckBox {
                text: qsTr("Mitteilungen des GiroCrab-Projekts anzeigen")
                checked: Announcements.isEnabled
                onToggled: Announcements.setEnabled(checked)
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.callout; color: Theme.secondary
                   text: qsTr("Gelegentliche Neuigkeiten, unabhängig von Updates. GiroCrab lädt dazu eine signierte Textdatei von GitHub, ohne Kennung und ohne Tracking. Mitteilungen erscheinen nie als Fenster und lassen sich jederzeit ausblenden. Sicherheitswarnungen sind davon unabhängig.") }
        }
        SettingsFormSection {
            title: qsTr("Ansicht")
            // Appearance.swift › AppAppearance (GitHub #388)
            SettingsFormRow {
                label: qsTr("Erscheinungsbild")
                AppComboBox {
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: [{ id: "system", title: qsTr("System") }, { id: "light", title: qsTr("Hell") }, { id: "dark", title: qsTr("Dunkel") }]
                    textRole: "title"; valueRole: "id"
                    currentIndex: Math.max(0, ["system", "light", "dark"].indexOf(Theme.appearanceSettings.appearance))
                    onActivated: Theme.appearanceSettings.appearance = currentValue
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Hell oder Dunkel gilt nur für GiroCrab; „System“ folgt der Einstellung des Systems.") }
            // BookingDensity.swift (#542)
            SettingsFormRow {
                label: qsTr("Buchungsdichte")
                AppComboBox {
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: BookingPrefs.densities
                    textRole: "title"; valueRole: "id"
                    currentIndex: BookingPrefs.densities.findIndex(d => d.id === BookingPrefs.density)
                    onActivated: BookingPrefs.setDensity(currentValue)
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Kompakt öffnet die aktive Buchung mit allen Details. Standard zeigt einen kurzen Verwendungszweck. Großzügig zeigt alle Buchungen ausführlich.") }
            // ViewLayout.swift › categoryChipsKey (#3387)
            CheckBox {
                text: qsTr("Kategorie in Buchungen anzeigen")
                checked: BookingPrefs.categoryChips
                onToggled: { BookingPrefs.setCategoryChips(checked); checked = Qt.binding(() => BookingPrefs.categoryChips) }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Zeigt die Kategorie in jeder Buchungszeile. Ausgeschaltet steht sie nur noch in den Details der Buchung. Im Menü eines Kontos lässt sie sich auch nur für dieses Konto ausblenden.") }
            // SidebarDensity.swift (#884): layout of the sidebar's account rows
            SettingsFormRow {
                label: qsTr("Seitenleiste")
                AppComboBox {
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: SidebarModel.densities
                    textRole: "title"; valueRole: "id"
                    currentIndex: SidebarModel.densities.findIndex(d => d.id === SidebarModel.density)
                    onActivated: SidebarModel.setDensity(currentValue)
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Der Saldo steht in beiden Ansichten neben dem Kontonamen. Großzügig zeigt die Bank unter dem Namen und bei mehreren Kontoinhabern deren Initialen. Kompakt verwendet kleinere Kontosymbole und zeigt Konten einzeilig, außer bei gleichnamigen Konten und Suchtreffern.") }
            // TextSize.swift (#343): Schriftgröße
            SettingsFormRow {
                label: qsTr("Schriftgröße")
                AppComboBox {
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: Theme.textSizes
                    textRole: "title"; valueRole: "id"
                    currentIndex: Theme.textSizes.findIndex(s => s.id === Theme.textSize)
                    onActivated: Theme.setTextSize(currentValue)
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Vergrößert die Schrift in der ganzen App. Auch im Menü Darstellung mit %1 / %2 / %3.")
                             .arg(Fmt.keys("Strg+Plus")).arg(Fmt.keys("Strg+Minus")).arg(Fmt.keys("Strg+0")) }
            // InspectorDetail.swift (#3484)
            SettingsFormRow {
                label: qsTr("Detailgrad")
                AppComboBox {
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: InspectorDetail.levels
                    textRole: "title"; valueRole: "id"
                    currentIndex: InspectorDetail.levels.findIndex(l => l.id === InspectorDetail.level)
                    onActivated: InspectorDetail.setLevel(currentValue)
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Einfach zeigt im Inspektor Kopf, Aktionen und eine Zeile je Angabe. Erweitert zeigt alle Abschnitte und lässt sich mit „Anpassen“ ordnen. Der Schalter im Kopf des Inspektors ändert dieselbe Einstellung.") }
            // SettingsView.swift › Toggle("Privatmodus") + Picker("Im Privatmodus ausblenden") (#719)
            CheckBox {
                text: qsTr("Privatmodus")
                checked: PrivacyMode.enabled
                onToggled: PrivacyMode.setEnabled(checked)
            }
            SettingsFormRow {
                label: qsTr("Im Privatmodus ausblenden")
                AppComboBox {
                    Layout.preferredWidth: 260 * Theme.textScale
                    model: PrivacyMode.scopes
                    textRole: "title"; valueRole: "id"
                    currentIndex: PrivacyMode.scopes.findIndex(s => s.id === PrivacyMode.scope)
                    onActivated: PrivacyMode.setScope(currentValue)
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Blendet Beträge, Namen, Kontonummern und Verwendungszwecke aus, wenn du die App jemandem zeigst. Auf Wunsch nur die Beträge.") }
            CheckBox {
                text: qsTr("Auswertungen in der Übersicht anzeigen")
                checked: AppModel.showStatistics
                onToggled: AppModel.showStatistics = checked
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Blendet die Kennzahlen (Konsumausgaben, Investiert, Einnahmen, Fixkosten offen) und die Cashflow-Karte über der Buchungsliste aus. Das Diagramm hat mit „Diagramm anzeigen“ einen eigenen Schalter. Budgets bleiben unabhängig und haben ebenfalls einen eigenen Schalter. Auch im Menü Ansicht umschaltbar.") }
            CheckBox {
                text: qsTr("Budgets anzeigen")
                checked: AppModel.showBudgets
                onToggled: AppModel.showBudgets = checked
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Wer keine Monatsbudgets nutzt, blendet die Budget-Karte und „Monatsbudget festlegen …“ ganz aus. Auch im Menü Ansicht umschaltbar.") }
            // SettingsView.swift › ViewLayout.runningBalanceKey (#577)
            CheckBox {
                text: qsTr("Saldo in der Buchungsliste anzeigen")
                checked: ListBalances.shown
                onToggled: ListBalances.setShown(checked)
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Zeigt den Kontostand nach jeder Buchung und am Ende jedes Tages, zum Abgleich mit dem Kontoauszug. Bei mehreren Konten die Summe der Euro-Konten ohne Depots und Darlehen. Innerhalb eines Tages kann die Reihenfolge von der Bank abweichen, der Tagessaldo stimmt immer. Auch im Menü Ansicht umschaltbar.") }
            CheckBox {
                text: qsTr("Amazon Visa: Verbraucht statt Kontostand anzeigen")
                checked: AppModel.uiDefaults.amazonVisaUsedCredit
                onToggled: AppModel.uiDefaults.amazonVisaUsedCredit = checked
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Zeigt in der Seitenleiste, im Kontokopf, in aktuellen Summen und im heutigen Saldoverlauf den verbrauchten Betrag einschließlich Vormerkungen. Gebuchte Salden, frühere Saldenverläufe und Auswertungen bleiben unverändert.") }
            // SettingsView.swift › ViewLayout.lastFetchKey (#815)
            CheckBox {
                text: qsTr("Letzten Abruf anzeigen")
                checked: LastFetch.shown
                onToggled: LastFetch.setShown(checked)
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Zeigt unter dem Kontostand, wann die Bankverbindung des Kontos zuletzt abgerufen wurde. Der Zeitpunkt gilt je Bankverbindung, Konten derselben Bank zeigen also denselben Wert. Nur in der Ansicht eines einzelnen Kontos und bei ausgeklapptem Kopfbereich. Auch im Menü Ansicht umschaltbar.") }
            // NegativeAmountStyle.swift (#218, #571)
            SettingsFormRow {
                label: qsTr("Negative Beträge")
                AppComboBox {
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: BookingPrefs.negativeStyles
                    textRole: "title"; valueRole: "id"
                    currentIndex: BookingPrefs.negativeStyles.findIndex(s => s.id === BookingPrefs.negativeStyle)
                    onActivated: BookingPrefs.setNegativeStyle(currentValue)
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Farbe von Abbuchungen in der Buchungsliste: neutral wie der übrige Text, rot wie negative Salden in der Seitenleiste oder kontraststark (orange und blau, auch bei Rot-Grün-Schwäche gut unterscheidbar). Das Vorzeichen bleibt immer sichtbar.") }
        }
        SettingsFormSection {
            title: qsTr("Buchungen")
            SettingsFormRow {
                label: qsTr("Als geprüft markieren")
                AppComboBox {
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: AppModel.autoReviewDelays
                    textRole: "title"; valueRole: "id"
                    currentIndex: AppModel.autoReviewDelays.findIndex(d => d.id === AppModel.autoReviewDelay)
                    onActivated: AppModel.autoReviewDelay = currentValue
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: AppModel.autoReviewDelay === "account"
                         ? qsTr("Angeklickte Umsätze werden sofort als gelesen markiert. Beim Wechsel auf ein anderes Konto werden alle übrigen ungelesenen Umsätze des vorherigen Kontos als gelesen markiert, unabhängig von Zeitraum und Filtern.")
                         : qsTr("Eine ausgewählte Buchung gilt nach dieser Zeit als geprüft – wie eine gelesene E-Mail. Bei Mehrfachauswahl nie.") }
            // SettingsView.swift › firstFetchPeriod: core setting `sync.days_back`, `max` (as far as
            // the bank delivers, #1043) or days; stored in the vault
            SettingsFormRow {
                enabled: AppModel.isUnlocked
                label: qsTr("Zeitraum beim ersten Abruf")
                AppComboBox {
                    readonly property string current: { const e = AppModel.settingEntry("sync.days_back"); return e && e.value ? e.value : "max" }
                    readonly property var options: AppModel.historyOptionsWith(current)
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: options
                    textRole: "title"; valueRole: "id"
                    currentIndex: options.findIndex(o => o.id === current)
                    onActivated: AppModel.saveSetting("sync.days_back", currentValue)
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Wie weit GiroCrab beim ersten Abruf eines neuen Zugangs zurückgeht. „Maximum“ reicht so weit zurück, wie Bank und Anbindung es zulassen. Für mehr als 90 Tage verlangen viele Banken eine TAN. Bestehende Zugänge rufen weiter ab ihrem neuesten Umsatz ab.") }
        }
        SettingsFormSection {
            title: qsTr("Auswertungen")
            // refunds/offsets.rs (#714): stored in the vault, so only with an open vault
            CheckBox {
                text: qsTr("Erstattungen mit der Ursprungsbuchung verrechnen")
                enabled: AppModel.isUnlocked
                checked: AppModel.netRefundsInStats
                onToggled: {
                    AppModel.setNetRefundsInStats(checked)
                    checked = Qt.binding(() => AppModel.netRefundsInStats) // a failed write shows the stored value
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Eine verknüpfte Erstattung zählt in Summen, Budgets und Diagrammen nicht als Einnahme, sondern verringert den Betrag ihrer Ursprungsbuchung, auch rückwirkend in deren Monat. Das gilt, wenn Erstattung und Ursprungsbuchung in den betrachteten Konten liegen. Buchungen, Liste und Kontostände bleiben unverändert.") }
        }
        // SettingsView.swift › TransferSettingsSection: opt-in clipboard check (#663), per device
        SettingsFormSection {
            title: qsTr("Überweisungen")
            CheckBox {
                text: qsTr("Zwischenablage beim Öffnen einer Überweisung prüfen")
                checked: AppModel.clipboardCheck
                onToggled: AppModel.clipboardCheck = checked
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Nur bei leerem Formular. Der Inhalt wird nur auf diesem Gerät gelesen, nie gespeichert oder protokolliert. Felder werden erst nach Bestätigung im Hinweis ausgefüllt.") }
        }
        // SettingsView.swift › BalanceChartSettingsSection (GitHub #203): the bar width; the chart
        // type itself is chosen below the chart (#634)
        SettingsFormSection {
            title: qsTr("Saldoverlauf")
            SettingsFormRow {
                label: qsTr("Balken je")
                AppComboBox {
                    Layout.preferredWidth: 200 * Theme.textScale
                    model: BalanceChartPrefs.units
                    textRole: "title"; valueRole: "id"
                    currentIndex: BalanceChartPrefs.units.findIndex(u => u.id === BalanceChartPrefs.barUnit)
                    onActivated: BalanceChartPrefs.setBarUnit(currentValue)
                }
            }
            Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; font.pixelSize: Theme.caption; color: Theme.secondary
                   text: qsTr("Diagrammart (Linie, Balken, Kreis) und Balkenbreite wählen Sie auch direkt unter dem Diagramm. Balken zeigen den durchschnittlichen Saldo je Monat (bei kurzen Zeiträumen je Tag, ab sechs Jahren je Jahr) und machen Trends und Jahre vergleichbar. Gestrichelte Linien markieren den Jahreswechsel.") }
        }
        Item { implicitHeight: 8 }
    }
}
