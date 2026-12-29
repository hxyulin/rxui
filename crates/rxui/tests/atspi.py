"""Exercise a fresh RXUI counter over a dedicated AT-SPI session bus."""

import subprocess
import sys
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib


def children(node):
    for index in range(node.get_child_count()):
        yield node.get_child_at_index(index)


def controls(desktop):
    for app in children(desktop):
        if app.get_process_id() == process.pid:
            for frame in children(app):
                if frame.get_name() == "Counter":
                    return {(n.get_role_name(), n.get_name()): n for n in children(frame)}
    return {}


def wait_for(value):
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        if process.poll() is not None:
            raise RuntimeError(f"Counter exited with {process.returncode}")
        while GLib.MainContext.default().iteration(False):
            pass
        nodes = controls(desktop)
        if ("label", str(value)) in nodes:
            print(f"Counter reads {value}", flush=True)
            return nodes
        time.sleep(0.05)
    raise RuntimeError(f"Expected value {value}, found {list(nodes)}")


Atspi.init()
desktop = Atspi.get_desktop(0)
process = subprocess.Popen([sys.argv[1]])
try:
    nodes = wait_for(0)
    for label, value in [("More", 1), ("Less", 0)]:
        button = nodes["button", label]
        if button.get_n_actions() != 1 or not button.do_action(0):
            raise RuntimeError(f"Failed to activate {label}")
        nodes = wait_for(value)
finally:
    process.terminate()
    process.wait(timeout=5)
