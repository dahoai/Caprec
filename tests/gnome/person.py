"""Stands in for the person: allows the keyboard and pointer in GNOME's permission window, through accessibility."""
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib  # noqa: E402


def everything(node):
    if node:
        yield node
        for i in range(min(node.get_child_count(), 50)):
            yield from everything(node.get_child_at_index(i))


def act(name, action):
    """Do the action on the first control with this name that has it."""
    desktop = Atspi.get_desktop(0)
    for i in range(desktop.get_child_count()):
        app = desktop.get_child_at_index(i)
        if not app or app.get_name() != "xdg-desktop-portal-gnome":
            continue
        for node in everything(app):
            try:
                if node.get_name() == name and node.get_n_actions() and node.get_action_name(0) == action:
                    return node.do_action(0)
            except GLib.Error:
                continue
    return False


for name, action in (("Allow Remote Interaction", "toggle"), ("Share", "click")):
    until = time.time() + 10
    while not act(name, action) and time.time() < until:
        time.sleep(0.2)
    time.sleep(0.3)
