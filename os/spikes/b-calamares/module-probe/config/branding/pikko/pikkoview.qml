// Spike B P3: a custom view step. It is the `notesqml` view module loaded as an instance
// (pikkoview) whose qmlFilename points here (branding directory). It reads the global
// storage the `users` view filled, then tries every way of handing data back or gating "Next",
// logging each outcome as "PROBE qml ..." so RESULT.md can say what works.
import QtQuick
import QtQuick.Controls
import io.calamares.core 1.0
import io.calamares.ui 1.0

Item {
    id: root
    // Candidate gating hooks, bound to the checkbox; the qmlgate session ticks it and watches Next.
    property bool nextEnabled: ack.checked
    property bool isNextEnabled: ack.checked
    property bool nextButtonEnabled: ack.checked
    Rectangle { anchors.fill: parent; color: "#FFF3EE" }
    Column {
        anchors.centerIn: parent
        spacing: 12
        Text { text: "Pikko view probe"; font.pixelSize: 26; Accessible.name: "Pikko view probe"; Accessible.role: Accessible.StaticText }
        Text { id: seen; text: "waiting"; Accessible.name: seen.text; Accessible.role: Accessible.StaticText }
        CheckBox { id: ack; text: "I understand"; Accessible.name: "I understand" }
    }
    function names(o) {
        var out = []
        for (var k in o) { if (k.indexOf("__") !== 0 && k !== "objectName" && k.indexOf("Changed") < 0) out.push(k) }
        return out.sort().join(",")
    }
    function attempt(label, fn) {
        try { var r = fn(); console.log("PROBE qml " + label + " ok " + r) }
        catch (e) { console.log("PROBE qml " + label + " FAILED " + e) }
    }
    function onActivate() {
        var name = Global.value("fullname")
        seen.text = "fullname=" + name
        console.log("PROBE qml saw fullname=" + name + " username=" + Global.value("username"))
        console.log("PROBE qml Global members: " + names(Global))
        var vm = names(ViewManager).split(",")
        console.log("PROBE qml ViewManager props: " + vm.filter(function (m) { return /next|back|cancel|quit|enabled|visible/i.test(m) }).join(","))
        console.log("PROBE qml nextEnabled=" + ViewManager.nextEnabled)
        attempt("Global.insert", function () { Global.insert("pikkoViewSaw", name); return "" })
        attempt("ViewManager.nextEnabled=false", function () { ViewManager.nextEnabled = false; return ViewManager.nextEnabled })
        attempt("ViewManager.nextEnabled=true", function () { ViewManager.nextEnabled = true; return ViewManager.nextEnabled })
        attempt("QtCore Settings file", function () {
            var o = Qt.createQmlObject('import QtQuick; import QtCore; Settings { location: "file:///tmp/pikko-qml-settings.ini"; category: "pikko"; property string choice: "" }', root, "settingsProbe")
            o.choice = "slider=42"
            o.sync()
            return "synced"
        })
        attempt("xhr PUT choice file", function () {
            var x = new XMLHttpRequest()
            x.open("PUT", "file:///tmp/pikko-qml-choice.json", false)
            x.send(JSON.stringify({ saw: name, ack: ack.checked }))
            return "status " + x.status
        })
    }
    function onLeave() { console.log("PROBE qml onLeave ack=" + ack.checked) }
}
