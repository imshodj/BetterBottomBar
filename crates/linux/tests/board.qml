// A busy background behind everything, so it shows where KWin blurs and where it does not.
import QtQuick
import QtQuick.Window
import org.kde.layershell as LayerShell
Window {
    visible: true; width: 1920; height: 1080; color: "#e8e8e8"
    LayerShell.Window.layer: LayerShell.Window.LayerBackground
    LayerShell.Window.exclusionZone: -1
    LayerShell.Window.anchors: LayerShell.Window.AnchorTop | LayerShell.Window.AnchorBottom | LayerShell.Window.AnchorLeft | LayerShell.Window.AnchorRight
    Canvas { anchors.fill: parent; onPaint: { var c = getContext("2d"); c.fillStyle = "#d03030"; for (var x = 0; x < width; x += 8) c.fillRect(x, 0, 4, height) } }
}
