import QtQuick
import QtTest
import "."

// AppTextField.qml: what was typed is covered, an empty field is not.
// Started by scripts/test-sensitive-cover.sh. Not covered here: `preeditText`, which only an input
// method can set.
Item {
    id: w; width: 400; height: 100
    Component { id: field; AppTextField { placeholderText: "Name" } }
    TestCase {
        name: "AppTextField"; when: windowShown
        function cover(f) {
            for (const c of f.children) if (c.mask !== undefined) return c
            return null
        }
        function test_only_what_was_typed_is_covered() {
            const f = createTemporaryObject(field, w)
            compare(cover(f).visible, false)
            f.text = "Eva Probe"
            compare(cover(f).visible, true)
            compare(cover(f).width, f.width)
            f.personal = false
            compare(cover(f).visible, false)
        }
        function test_an_amount_is_marked_as_one() {
            const f = createTemporaryObject(field, w, { role: "amount", text: "12,00" })
            compare(cover(f).amounts, true)
            compare(cover(f).visible, true)
        }
    }
}
