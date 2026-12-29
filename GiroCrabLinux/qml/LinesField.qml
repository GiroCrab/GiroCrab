// Multiline field over a one-line value (recipient and purpose): the line breaks stay in the
// field, `edited` hands on the text with spaces instead. Return adds a line, Tab moves on.
// A note keeps its line breaks: set and read `text`, leave `value` and `edited` alone.
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts

TextArea {
    id: field
    /// The one-line value; set from elsewhere it replaces what was typed.
    property string value
    /// Visible height in lines.
    property int lines: 4
    /// -1 = no limit.
    property int maxLines: -1
    property int maxLength: -1
    /// Returns true if it used Return itself (a highlighted suggestion).
    property var takeReturn: null
    signal edited(string line)

    FontMetrics {
        id: fieldMetrics
        font: field.font
    }
    readonly property real lineHeight: fieldMetrics.lineSpacing
    // whole pixels: `clip` cuts off the lower edge of the frame otherwise
    Layout.minimumHeight: Math.ceil(lines * lineHeight + topPadding + bottomPadding)
    // Long text wraps past the reserved lines; growing with it keeps the caret visible, the
    // sheet's ScrollView takes the extra height (#2777 review).
    Layout.preferredHeight: Math.max(Layout.minimumHeight, Math.ceil(contentHeight + topPadding + bottomPadding))
    font.pixelSize: Theme.body
    wrapMode: TextEdit.Wrap
    selectByMouse: true
    clip: true
    // Fusion draws no frame around a TextArea; without one the field is not recognizable as such.
    background: Rectangle {
        radius: 6
        color: field.palette.base
        border.color: field.activeFocus ? Theme.accent : Theme.withAlpha(Theme.tertiary, 0.5)
    }
    /// The last accepted multiline text; an over-long edit is measured against it.
    property string settled: ""

    function oneLine(s) { return s.replace(/\r\n|[\r\n\u2028\u2029]/g, " ") }
    function folded(s) {
        if (maxLines <= 0) return s
        let parts = s.split(/\r\n|[\r\n\u2028\u2029]/)
        if (parts.length <= maxLines) return s
        return parts.slice(0, maxLines - 1).concat(parts.slice(maxLines - 1).join(" ")).join("\n")
    }
    function accepted(current, typed) {
        const t = folded(typed)
        if (maxLength >= 0 && t.length > maxLength && t.length >= current.length) return current
        return t
    }
    function handleReturn(e) {
        e.accepted = (takeReturn !== null && takeReturn()) || (maxLines > 0 && text.split(/\r\n|[\r\n\u2028\u2029]/).length >= maxLines)
    }

    // without a `value` the text given at creation stays (a note)
    Component.onCompleted: {
        if (value !== "") text = value
        settled = text
    }
    onValueChanged: {
        if (oneLine(text) === value) return
        settled = value
        text = value
    }
    onTextChanged: {
        const t = accepted(settled, text)
        if (t !== text) {
            const at = cursorPosition
            text = t   // handled again by this handler
            cursorPosition = Math.min(at, t.length)
            return
        }
        settled = t
        if (oneLine(t) !== value) edited(oneLine(t))
    }
    Keys.onReturnPressed: e => handleReturn(e)
    Keys.onEnterPressed: e => handleReturn(e)
    Keys.onTabPressed: nextItemInFocusChain(true).forceActiveFocus(Qt.TabFocusReason)
    Keys.onBacktabPressed: nextItemInFocusChain(false).forceActiveFocus(Qt.BacktabFocusReason)
    Sensitive {}
}
