import QtQuick
import QtTest
import "."

// Sensitive.qml in a dimmed row (inactive mandate, archived account): nothing may show through the
// cover. Started by scripts/test-sensitive-cover.sh, which puts stubs for AppModel and Theme next to it.
Item {
    id: w; width: 400; height: 260
    Rectangle { anchors.fill: parent; color: "white" }
    Column {
        spacing: 10; x: 10; y: 10
        Item { width: 300; height: 30; opacity: 0.65; Text { id: a; text: "Eva Probe"; font.pixelSize: 20; Sensitive {} } }
        Row { opacity: 0.5; Item { width: 300; height: 30; Text { id: b; width: 80; elide: Text.ElideRight; text: "Lang elidierter Name"; font.pixelSize: 20; Sensitive {} } } }
        Text { id: c; opacity: 0.6; text: "Selbst gedimmt"; font.pixelSize: 20; Sensitive { amounts: true } }
        Item { width: 300; height: 30; Text { id: d; text: "Nicht gedimmt"; font.pixelSize: 20; Sensitive {} } }
        Item { width: 300; height: 30; opacity: 0.65; Text { id: e; width: 60; text: "Ragt weit heraus"; font.pixelSize: 20; Sensitive {} } }
        Item { id: dyn; width: 300; height: 30; Text { id: f; text: "Wird gedimmt"; font.pixelSize: 20; Sensitive {} } }
    }
    TestCase {
        name: "Cover"; when: windowShown
        // one colour in the middle of the cover = nothing shows through
        function colours(t) {
            const img = grabImage(w), p = t.mapToItem(w, 0, 0), seen = {}
            for (let x = 4; x < Math.min(t.width, t.paintedWidth) - 4; x++)
                for (let y = 4; y < t.height - 4; y++) seen[img.pixel(Math.round(p.x) + x, Math.round(p.y) + y)] = 1
            return Object.keys(seen).length
        }
        function test_covered_data() {
            return [{ tag: "ancestor", t: a }, { tag: "grandparent, elided", t: b }, { tag: "text itself", t: c },
                    { tag: "not dimmed", t: d }, { tag: "overflow", t: e }]
        }
        function test_covered(r) { compare(colours(r.t), 1) }
        function test_dimmed_later() {
            compare(colours(f), 1)
            dyn.opacity = 0.5
            compare(colours(f), 1)
            dyn.opacity = 1
            compare(colours(f), 1)
            compare(f.layer.enabled, false)
        }
        function test_without_redaction() {
            AppModel.effectiveRedaction = 0
            verify(colours(a) > 1) // the check above sees text when there is some
            compare(a.layer.enabled, false)
        }
        function cleanup() { AppModel.effectiveRedaction = 7 }
    }
}
