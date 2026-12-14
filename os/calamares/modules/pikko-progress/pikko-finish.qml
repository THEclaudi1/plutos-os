// The last page, after the job: what to do next. Closing the window restarts the computer (the
// pikko-installer launcher does that once the install finished, with a fixed command).
import QtQuick
import QtQuick.Layouts
import QtCore
import io.calamares.core 1.0
import "file:///run/pikko-installer/prep.js" as Prep
import "palette.js" as P

Item {
    id: root
    readonly property var w: Prep.data.words.finish
    // The installer leaves a note here when the driver step did not finish (Settings ini, like choice.ini).
    property string driversState: ""
    Settings { id: result; location: "file:///run/pikko-installer/result.ini"; category: "pikko" }
    Rectangle { anchors.fill: parent; color: P.night }
    ColumnLayout {
        anchors { fill: parent; margins: 40 }
        spacing: 16
        Text { text: root.w.title; color: P.mist; font { family: P.font_heading; pixelSize: 30; weight: Font.DemiBold }
            Accessible.role: Accessible.StaticText; Accessible.name: text }
        Text { Layout.fillWidth: true; wrapMode: Text.WordWrap; color: P.muted; font { family: P.font_body; pixelSize: 20 }
            text: root.w.body; Accessible.role: Accessible.StaticText; Accessible.name: text }
        Text { visible: root.driversState === "later" || root.driversState === "failed"
            Layout.fillWidth: true; wrapMode: Text.WordWrap; color: P.warn; font { family: P.font_body; pixelSize: 18 }
            text: root.driversState === "failed" ? root.w.drivers_failed : root.w.drivers_later
            Accessible.role: Accessible.StaticText; Accessible.name: text }
        Item { Layout.fillHeight: true }
    }
    function onActivate() { result.sync(); root.driversState = result.value("drivers", ""); console.log("PIKKO finish shown") }
}
