"""A window with a text field, a password field and a text area; what is written in them goes to argv[1]."""
import sys

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import GLib, Gtk  # noqa: E402


def show(app):
    window = Gtk.ApplicationWindow(application=app, title="Entry test", default_width=600, default_height=300)
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    window.set_child(box)
    entry, password, area = Gtk.Entry(), Gtk.PasswordEntry(), Gtk.TextView(vexpand=True)
    for child in (entry, password, area):
        box.append(child)
    window.present()

    def write():
        with open(sys.argv[1], "w") as out:
            out.write(repr((entry.get_text(), password.get_text(), area.get_buffer().props.text)))
        return True

    GLib.timeout_add(200, write)


app = Gtk.Application(application_id="org.example.Entry")
app.connect("activate", show)
app.run([])
