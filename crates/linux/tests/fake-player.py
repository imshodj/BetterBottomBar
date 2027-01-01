"""A music player that only says what it plays, for the pill. Usage: fake-player.py COVER"""
import sys, dbus, dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib
DBusGMainLoop(set_as_default=True)
bus = dbus.SessionBus()
name = dbus.service.BusName("org.mpris.MediaPlayer2.fake", bus)
P = "org.mpris.MediaPlayer2.Player"
class Player(dbus.service.Object):
    def props(self, i):
        if i == P:
            return {"PlaybackStatus": "Playing", "CanGoNext": True, "Metadata": dbus.Dictionary({"xesam:title": "A Song With Words", "xesam:artist": dbus.Array(["Someone"], signature="s"), "mpris:artUrl": "file://" + sys.argv[1]}, signature="sv")}
        return {"Identity": "Fake", "DesktopEntry": "fake"}
    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="ss", out_signature="v")
    def Get(self, i, n): return self.props(i)[n]
    @dbus.service.method("org.freedesktop.DBus.Properties", in_signature="s", out_signature="a{sv}")
    def GetAll(self, i): return self.props(i)
Player(name, "/org/mpris/MediaPlayer2")
GLib.MainLoop().run()
