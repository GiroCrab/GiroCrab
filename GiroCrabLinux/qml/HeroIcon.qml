pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Effects
import QtQuick.Shapes

// RootView.swift › MacHeroIcon: hero icon of the start and lock screen, the cut-out crab
// (no app-icon squircle), 270 wide, with a soft contact shadow; in Dark Mode on a subtle
// ambient glow. The frame is 1.3 × size; the glow (2 × size) reaches beyond it. The parts sit
// in that frame from the top, so a layout may give the item less height (the Mac's negative
// bottom padding) without moving the crab.
Item {
    id: hero
    /// AnimatedCrabLogoView.Phase: "idle", "unlocking", "unlocked", "failed"
    property string phase: "idle"
    property real size: 270
    /// see AnimatedCrabLogo.busy / .loading (Linux only)
    property bool busy: false
    property bool loading: false
    implicitWidth: size * 1.3
    implicitHeight: size * 1.3
    readonly property real frameSize: size * 1.3

    // ambient glow: #3B4C6B at 45 % fading to 0 between 0.1 × size and 0.95 × size
    Shape {
        visible: Theme.dark
        x: hero.frameSize / 2 - hero.size
        y: hero.frameSize / 2 - hero.size
        width: hero.size * 2
        height: hero.size * 2
        preferredRendererType: Shape.CurveRenderer
        ShapePath {
            strokeWidth: -1
            strokeColor: "transparent"
            fillGradient: RadialGradient {
                centerX: hero.size; centerY: hero.size; centerRadius: hero.size * 0.95
                focalX: hero.size; focalY: hero.size; focalRadius: hero.size * 0.1
                GradientStop { position: 0; color: Qt.rgba(0x3B / 255, 0x4C / 255, 0x6B / 255, 0.45) }
                GradientStop { position: 1; color: Qt.rgba(0x3B / 255, 0x4C / 255, 0x6B / 255, 0) }
            }
            PathAngleArc { centerX: hero.size; centerY: hero.size; radiusX: hero.size; radiusY: hero.size; sweepAngle: 360 }
        }
    }

    // Two shadows like the Mac: a wide soft one (radius 0.074 × size, 0.063 × size down) and a
    // tight contact one (radius 0.016 × size, 0.011 × size down). Both layers fill the 1.3
    // frame, so the shadows have room around the crab without extra padding.
    Item {
        width: hero.frameSize
        height: hero.frameSize
        layer.enabled: true
        layer.effect: MultiEffect {
            autoPaddingEnabled: false
            shadowEnabled: true
            shadowColor: "black"
            shadowOpacity: Theme.dark ? 0.30 : 0.10
            blurMax: 8
            shadowBlur: Math.min(1, hero.size * 0.016 / 8)
            shadowHorizontalOffset: 0
            shadowVerticalOffset: hero.size * 0.011
        }
        Item {
            width: hero.frameSize
            height: hero.frameSize
            layer.enabled: true
            layer.effect: MultiEffect {
                autoPaddingEnabled: false
                shadowEnabled: true
                shadowColor: "black"
                shadowOpacity: Theme.dark ? 0.45 : 0.20
                blurMax: 32
                shadowBlur: Math.min(1, hero.size * 0.074 / 32)
                shadowHorizontalOffset: 0
                shadowVerticalOffset: hero.size * 0.063
            }
            AnimatedCrabLogo {
                anchors.centerIn: parent
                size: hero.size
                phase: hero.phase
                showBackgroundSquircle: false
                busy: hero.busy
                loading: hero.loading
            }
        }
    }
}
