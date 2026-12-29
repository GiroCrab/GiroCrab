import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

// The app's text field (DESIGN.md › Eingabefelder). The caller says what is entered, not how large the
// field is: `role` sets the width, which follows the text size. Several lines: LinesField. What was typed is
// covered in privacy mode and reports unless `personal` is false (e.g. a search field for banks).
TextField {
    id: field
    /// "code" (TAN, number), "bic", "amount", "text" (default: takes the row's width), "id" (IBAN)
    property string role: "text"
    property bool personal: true
    /// What a role has to show without scrolling. A BIC is capitals, which are wider than digits.
    readonly property var samples: ({ code: "0".repeat(8), bic: "COMMDEFFXXX", amount: "0".repeat(12), id: "0".repeat(28) })
    readonly property string sample: samples[role] || ""
    font.features: role === "amount" || role === "id" ? { "tnum": 1 } : ({})
    horizontalAlignment: role === "amount" ? TextInput.AlignRight : TextInput.AlignLeft
    color: Theme.text
    placeholderTextColor: Theme.tertiary
    selectByMouse: true
    Layout.fillWidth: sample === ""
    implicitWidth: sample === "" ? 160 * Theme.textScale
        : Math.ceil(metrics.advanceWidth) + leftPadding + rightPadding
    TextMetrics { id: metrics; font: field.font; text: field.sample }
    // preeditText: an input method shows what is being composed before it is in `text`
    Sensitive { amounts: field.role === "amount"; when: field.personal && (field.text !== "" || field.preeditText !== "") }
}
