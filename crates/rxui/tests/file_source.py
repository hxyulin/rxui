"""GTK 4 source for the Wayland file_drop integration test."""

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, GLib, Gtk

Gtk.init()
window = Gtk.Window(title="Drag files")
window.set_default_size(250, 160)
window.set_decorated(False)
css = Gtk.CssProvider()
css.load_from_data(b"window { background: #33df55; }")
Gtk.StyleContext.add_provider_for_display(
    window.get_display(), css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION
)
data = (
    b"# ignored\r\nfile:///tmp/a%20b\r\nhttps://example.invalid/foo\r\n"
    b"file://localhost/tmp/%E6%96%87%232\r\n"
)
drag = Gtk.DragSource()
drag.set_actions(Gdk.DragAction.COPY)
drag.set_content(Gdk.ContentProvider.new_for_bytes("text/uri-list", GLib.Bytes.new(data)))
window.add_controller(drag)
loop = GLib.MainLoop()
window.connect("destroy", lambda *_: loop.quit())
window.present()
loop.run()
