import QtQuick
import QtTest
import "."

// LinesField.qml in both uses: a note over `text`, a one-line value over `value` and `edited`.
// Started by scripts/test-sensitive-cover.sh, which puts stubs for AppModel and Theme next to it.
Item {
    id: w; width: 400; height: 400
    property string lastEdited: ""
    Component { id: note; LinesField { text: "Erste Zeile\nZweite Zeile" } }
    Component { id: empty; LinesField {} }
    Component { id: valued; LinesField { value: "Miete Mai"; maxLines: 2; maxLength: 12; onEdited: line => w.lastEdited = line } }
    TestCase {
        name: "LinesField"; when: windowShown
        function init() { w.lastEdited = "" }
        function test_a_note_given_at_creation_stays() {
            const f = createTemporaryObject(note, w)
            compare(f.text, "Erste Zeile\nZweite Zeile")
            compare(f.settled, f.text)
        }
        function test_a_note_set_later_keeps_its_line_breaks() {
            const f = createTemporaryObject(empty, w)
            compare(f.text, "")
            f.text = "a\nb"
            compare(f.text, "a\nb")
        }
        function test_a_value_is_shown_and_edits_go_out_as_one_line() {
            const f = createTemporaryObject(valued, w)
            compare(f.text, "Miete Mai")
            f.text = "Miete\nJuni"
            compare(f.text, "Miete\nJuni")
            compare(w.lastEdited, "Miete Juni")
        }
        function test_an_over_long_edit_falls_back_to_the_last_text() {
            const f = createTemporaryObject(valued, w)
            f.text = "Miete Mai und Juni"
            compare(f.text, "Miete Mai")
        }
        function test_a_value_set_from_elsewhere_replaces_the_text() {
            const f = createTemporaryObject(valued, w)
            f.value = "Strom"
            compare(f.text, "Strom")
            f.value = ""
            compare(f.text, "")
        }
    }
}
