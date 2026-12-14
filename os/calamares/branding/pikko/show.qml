// Shown while the install runs. Plain words, no jargon; progress itself is the bar below.
import QtQuick
import calamares.slideshow 1.0

Presentation {
    id: presentation
    Slide {
        Rectangle { anchors.fill: parent; color: "#16141A" }
        Text {
            anchors.centerIn: parent
            width: parent.width * 0.8
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.WordWrap
            color: "#F4E6D2"
            font.pixelSize: 24
            text: "Putting Plutos OS on your computer. Keep it plugged in and leave the USB stick in. This can take a while."
            Accessible.name: text
            Accessible.role: Accessible.StaticText
        }
    }
}
