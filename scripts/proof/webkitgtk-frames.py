#!/usr/bin/python3 -I
"""Does the row-pill spread render at the monitor's refresh rate? A dev-only proof, never in the suite.

The Tauri window on Linux is WebKit2GTK. This opens the UI in a real WebKit2.WebView inside a VISIBLE
window, with compositing on (unlike webkitgtk-fonts.py, which is offscreen and software), with the
e2e Tauri IPC mock injected as a user script at document start, as the packaged app does for
`PreferPageRenderingUpdatesNear60FPS` (src-tauri/src/display.c): the flag is switched off here too,
so pages are not held to 60 fps. It then spreads and closes the stacked pills of one issue row
repeatedly (keyboard focus-within on a pill: `:hover` cannot be forced from here) while a
requestAnimationFrame loop records every frame, and prints:

  - the monitors and their refresh rates (GDK), so the numbers can be read against them;
  - for the frames inside the spread and close animations: fps (median and percentiles of the
    interval), frames longer than 1.5x the median interval, and the longest interval;
  - the same for a quiet stretch with no animation, as the baseline of the loop itself.

    /usr/bin/python3 -I scripts/proof/webkitgtk-frames.py [--ui DIR] [--cycles N] [--width PX]

--ui is the `ui` folder to serve (default: this checkout's); the mock and the fixture always come
from this checkout, so an older tree (a `git worktree` of the commit before the change) is measured
with the same questions. It needs node_modules in that folder. Use the system python
(`/usr/bin/python3 -I`), which has the `gi` bindings; the mise or uv pythons do not. It needs a
display (WAYLAND_DISPLAY or DISPLAY): the window is shown for a few seconds. Run it with nothing
else heavy going on, and keep the pointer off the window.
"""

import argparse
import json
import os
import signal
import socket
import statistics
import subprocess
import sys
import time
import urllib.request

# Compositing stays ON (no WEBKIT_DISABLE_COMPOSITING_MODE / WEBKIT_DISABLE_DMABUF_RENDERER): this
# measures what the app paints with. Use the session's backend.
os.environ.setdefault("GDK_BACKEND", "wayland" if os.environ.get("WAYLAND_DISPLAY") else "x11")

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("Gdk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gdk, Gtk, WebKit2  # noqa: E402

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

RECORDER = """
window.__frames = [];
window.__marks = [];
window.__mark = (name) => window.__marks.push([performance.now(), name]);
(function loop(t) { window.__frames.push(t); requestAnimationFrame(loop); })(performance.now());
"""


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def start_vite(ui_dir):
    port = free_port()
    vite = os.path.join(ui_dir, "node_modules", ".bin", "vite")
    if not os.path.exists(vite):
        sys.exit(f"no {vite}: run `npm --prefix {ui_dir} ci` first")
    proc = subprocess.Popen(
        [vite, "--port", str(port), "--strictPort", "--bypass-lock", "--host", "127.0.0.1"],
        cwd=ui_dir,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )
    url = f"http://127.0.0.1:{port}/"
    for _ in range(100):
        try:
            urllib.request.urlopen(url, timeout=1)
            return proc, url
        except Exception:
            time.sleep(0.2)
    proc.kill()
    sys.exit("the Vite dev server did not start")


CONTEXT = GLib.MainContext.default()


def run_loop_for(seconds):
    """Runs the Gtk main loop for `seconds`, blocking in it (no sleeps that would starve painting)."""
    done = {"v": False}

    def stop():
        done["v"] = True
        return False

    GLib.timeout_add(int(seconds * 1000), stop)
    while not done["v"]:
        CONTEXT.iteration(True)


def run_loop_until(until, timeout=20.0):
    end = time.time() + timeout
    while not until():
        if time.time() > end:
            raise TimeoutError("timed out")
        GLib.timeout_add(20, lambda: False)
        CONTEXT.iteration(True)


class Page:
    def __init__(self, init_script, width, height):
        manager = WebKit2.UserContentManager()
        manager.add_script(
            WebKit2.UserScript(
                init_script,
                WebKit2.UserContentInjectedFrames.ALL_FRAMES,
                WebKit2.UserScriptInjectionTime.START,
                None,
                None,
            )
        )
        self.view = WebKit2.WebView(user_content_manager=manager)
        settings = self.view.get_settings()
        settings.set_property("enable-write-console-messages-to-stdout", False)
        self.pacing = disable_near_60fps(settings)
        self.window = Gtk.Window()
        self.window.set_title("pard frames proof")
        self.window.set_default_size(width, height)
        self.window.add(self.view)
        self.window.show_all()
        self.loaded = False
        self.view.connect("load-changed", self._on_load)

    def _on_load(self, _view, event):
        if event == WebKit2.LoadEvent.FINISHED:
            self.loaded = True

    def load(self, url):
        self.view.load_uri(url)
        run_loop_until(lambda: self.loaded)

    def js(self, code):
        box = {}

        def done(view, result):
            try:
                value = view.evaluate_javascript_finish(result)
                box["v"] = None if value.is_undefined() or value.is_null() else value.to_string()
            except Exception as error:
                box["v"] = f"ERROR {error}"

        self.view.evaluate_javascript(code, -1, None, None, None, done)
        run_loop_until(lambda: "v" in box)
        return box["v"]

    def wait_for(self, expression, timeout=15.0):
        end = time.time() + timeout
        while self.js(f"Boolean({expression})") != "true":
            if time.time() > end:
                raise TimeoutError(expression)
            run_loop_for(0.1)

    def monitor(self):
        display = Gdk.Display.get_default()
        gdk_window = self.window.get_window()
        monitor = display.get_monitor_at_window(gdk_window) if gdk_window else display.get_primary_monitor()
        return monitor


def disable_near_60fps(settings):
    """Mirrors src-tauri/src/display.c: pages are not held to 60 fps."""
    try:
        features = WebKit2.Settings.get_all_features()
        for i in range(features.get_length()):
            feature = features.get(i)
            if feature.get_identifier() == "PreferPageRenderingUpdatesNear60FPS":
                settings.set_feature_enabled(feature, False)
                return "PreferPageRenderingUpdatesNear60FPS off"
    except Exception as error:  # an older WebKit has no feature list
        return f"feature flag not set ({error})"
    return "feature flag not found"


def percentile(values, q):
    values = sorted(values)
    return values[min(len(values) - 1, int(q * len(values)))]


def summarize(label, intervals, where=()):
    if not intervals:
        print(f"  {label}: no frames")
        return
    median = statistics.median(intervals)
    long_frames = [i for i in intervals if i > 1.5 * median]
    print(
        f"  {label}: {len(intervals)} frames, median {median:.2f} ms ({1000 / median:.1f} fps), "
        f"p95 {percentile(intervals, 0.95):.2f} ms, p99 {percentile(intervals, 0.99):.2f} ms, "
        f"max {max(intervals):.2f} ms, long (>1.5x median) {len(long_frames)} "
        f"({100 * len(long_frames) / len(intervals):.1f}%)"
    )
    if where:
        print(f"    long frames land at (ms after the animation began): {sorted(round(w) for w in where)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--ui", default=os.path.join(REPO, "ui"), help="the ui folder to serve")
    parser.add_argument("--cycles", type=int, default=8, help="how many spread-and-close cycles to record")
    parser.add_argument("--width", type=int, default=1200)
    parser.add_argument("--height", type=int, default=800)
    args = parser.parse_args()
    if not (os.environ.get("WAYLAND_DISPLAY") or os.environ.get("DISPLAY")):
        sys.exit("no display: this proof needs a window (WAYLAND_DISPLAY or DISPLAY)")

    assets = json.loads(
        subprocess.run(
            ["node", os.path.join(REPO, "scripts", "proof", "webkitgtk-frames-assets.ts")],
            cwd=REPO, check=True, capture_output=True, text=True,
        ).stdout
    )
    ui = os.path.abspath(args.ui)
    server, url = start_vite(ui)
    try:
        print(f"WebKit2GTK {WebKit2.get_major_version()}.{WebKit2.get_minor_version()}.{WebKit2.get_micro_version()}, serving {ui}")
        page = Page(assets["init"], args.width, args.height)
        print(f"pacing: {page.pacing}")
        page.load(url)
        page.wait_for("document.querySelector('.issue-row')")
        # The e2e tests open All issues first; the mock's home is the same list, so only wait.
        page.wait_for("document.querySelector('.row-labels.stacked .row-pill')")
        run_loop_for(1.5)
        display = Gdk.Display.get_default()
        monitors = []
        for i in range(display.get_n_monitors()):
            m = display.get_monitor(i)
            geometry = m.get_geometry()
            monitors.append(f"{m.get_model() or i}: {geometry.width}x{geometry.height} @ {m.get_refresh_rate() / 1000:.2f} Hz")
        here = page.monitor()
        print("monitors: " + "; ".join(monitors))
        print(f"the window is on: {here.get_model()} @ {here.get_refresh_rate() / 1000:.2f} Hz")

        page.js(RECORDER)
        # Focus a pill of the first row: `:focus-within` spreads the group as `:hover` does.
        page.js(
            "window.__pill = document.querySelector('.row-labels.stacked .row-pill');"
            "window.__pill.setAttribute('tabindex', '0'); true"
        )
        run_loop_for(1.0)
        page.js("window.__mark('idle'); true")
        run_loop_for(2.0)
        for _ in range(args.cycles):
            page.js("window.__mark('spread'); window.__pill.focus(); true")
            run_loop_for(1.4)
            page.js("window.__mark('close'); window.__pill.blur(); true")
            run_loop_for(1.2)
        page.js("window.__mark('end'); true")
        data = json.loads(page.js("JSON.stringify({frames: window.__frames, marks: window.__marks})"))
    finally:
        os.killpg(os.getpgid(server.pid), signal.SIGTERM)

    frames, marks = data["frames"], data["marks"]
    windows = {"spread": [], "close": [], "idle": []}
    long_at = {"spread": [], "close": [], "idle": []}
    for (start, name), (end, _next) in zip(marks, marks[1:]):
        # The animation (over 700 ms with its cascade) and a moment after it, not the whole wait.
        stop = end if name == "idle" else min(end, start + 900)
        stretch = [t for t in frames if start <= t < stop]
        windows[name] += [b - a for a, b in zip(stretch, stretch[1:])]
        median = statistics.median([b - a for a, b in zip(stretch, stretch[1:])] or [16])
        long_at[name] += [b - start for a, b in zip(stretch, stretch[1:]) if b - a > 1.5 * median]
    print("\nrequestAnimationFrame intervals:")
    summarize("idle (no animation)", windows["idle"], long_at["idle"])
    summarize("spreading", windows["spread"], long_at["spread"])
    summarize("closing", windows["close"], long_at["close"])
    return 0


if __name__ == "__main__":
    sys.exit(main())
