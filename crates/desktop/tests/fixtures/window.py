"""A GTK 4 window for the desktop tests. It appends what happens to it to a file.

Usage: window.py APP_ID EVENTS_FILE
"""

import sys

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gtk  # noqa: E402

app_id, events = sys.argv[1:]


def log(event):
    with open(events, "a", encoding="utf-8") as file:
        file.write(event + "\n")


def open_dialog(button):
    dialog = Gtk.Window(application=app, title="Second window", transient_for=button.get_root(), default_width=200, default_height=100)
    dialog.set_child(Gtk.Label(label="Opened by the button"))
    dialog.present()
    log("dialog")


def pad():
    """An area that reports clicks and drags."""
    area = Gtk.DrawingArea(content_width=300, content_height=120)
    click = Gtk.GestureClick(button=0)
    click.connect("released", lambda gesture, count, x, y: log(f"click {gesture.get_current_button()} x{count}"))
    drag = Gtk.GestureDrag()
    drag.connect("drag-end", lambda _, x, y: log(f"drag {round(x)},{round(y)}") if abs(x) + abs(y) > 20 else None)
    area.add_controller(click)
    area.add_controller(drag)
    return area


def activate(app):
    box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    entry = Gtk.Entry()
    entry.connect("changed", lambda entry: log(f"entry {entry.get_text()}"))
    check = Gtk.CheckButton(label="Accept")
    check.connect("toggled", lambda check: log(f"check {check.get_active()}"))
    button = Gtk.Button(label="Open dialog")
    button.connect("clicked", open_dialog)
    rows = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
    for number in range(60):
        rows.append(Gtk.Label(label=f"Row {number}"))
    pane = Gtk.ScrolledWindow(child=rows, vexpand=True)
    pane.get_vadjustment().connect("value-changed", lambda value: log(f"scroll {round(value.get_value())}"))
    for child in (pad(), entry, check, button, pane):
        box.append(child)
    window = Gtk.ApplicationWindow(application=app, title=f"Test window {app_id}", default_width=500, default_height=500)
    window.set_child(box)
    window.present()
    entry.grab_focus()
    log("ready")


app = Gtk.Application(application_id=app_id)
app.connect("activate", activate)
app.run([])
