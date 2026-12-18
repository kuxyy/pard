#!/usr/bin/python3 -I
"""Which font does the real WebKitGTK paint? A dev-only proof, never in the suite.

The Tauri window on Linux is WebKit2GTK, not Chromium and not Playwright's WebKit build. This opens
the UI in a real WebKit2.WebView (an offscreen Gtk window), with the e2e Tauri IPC mock injected as
a user script at document start, walks the main screens and, on each, runs the engine-neutral probe
of ui/e2e/font-probe.ts. It prints, for every text element of the PR detail, the selector, the text,
the first font family, the status of the @font-face rows that cover it and a verdict; for every other
screen only the leaks; then every document.fonts entry and its status. It also saves a PNG of the PR
detail (webkit_web_view_get_snapshot) for a person to look at.

    /usr/bin/python3 -I scripts/proof/webkitgtk-fonts.py [--ui DIR] [--png FILE] [--build] [--all-rows]

--build serves a production build under the Content-Security-Policy of src-tauri/tauri.conf.json,
as the packaged app does, instead of the dev server. --ui is the `ui` folder to serve (default: this checkout's); the mock, the fixture and the probe
always come from this checkout, so an older tree can be measured with the same questions. It needs
node_modules in that folder. Use the system python (`/usr/bin/python3 -I`), which has the `gi`
bindings; the mise or uv pythons do not.
"""

import argparse
import functools
import http.server
import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request

# An offscreen window has no GL: keep WebKit on its software paths, and use the session's backend.
os.environ.setdefault("WEBKIT_DISABLE_DMABUF_RENDERER", "1")
os.environ.setdefault("WEBKIT_DISABLE_COMPOSITING_MODE", "1")
os.environ.setdefault("GDK_BACKEND", "wayland" if os.environ.get("WAYLAND_DISPLAY") else "x11")

import gi

gi.require_version("Gtk", "3.0")
gi.require_version("WebKit2", "4.1")
from gi.repository import GLib, Gtk, WebKit2  # noqa: E402

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
WIDTH, HEIGHT = 1200, 800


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


def start_built(ui_dir):
    """Builds the UI and serves `dist` with the Content-Security-Policy of src-tauri/tauri.conf.json.

    The packaged app loads the build from its own protocol under that policy, which the dev server
    does not apply: this is the closest a browser gets to the real window.
    """
    vite = os.path.join(ui_dir, "node_modules", ".bin", "vite")
    out = tempfile.mkdtemp(prefix="pard-dist-")
    subprocess.run([vite, "build", "--outDir", out, "--emptyOutDir"], cwd=ui_dir, check=True, capture_output=True)
    with open(os.path.join(ui_dir, "..", "src-tauri", "tauri.conf.json")) as f:
        csp = json.load(f)["app"]["security"]["csp"]

    class Handler(http.server.SimpleHTTPRequestHandler):
        def end_headers(self):
            self.send_header("Content-Security-Policy", csp)
            super().end_headers()

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(Handler, directory=out))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    print(f"CSP: {csp}")
    return server, f"http://127.0.0.1:{server.server_address[1]}/"


def pump(until, timeout=20.0):
    """Runs the Gtk main loop until `until()` is true."""
    end = time.time() + timeout
    while not until():
        if time.time() > end:
            raise TimeoutError("timed out")
        while Gtk.events_pending():
            Gtk.main_iteration()
        time.sleep(0.01)


class Page:
    def __init__(self, init_script):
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
        self.view.get_settings().set_property("enable-write-console-messages-to-stdout", False)
        self.window = Gtk.OffscreenWindow()
        self.window.set_default_size(WIDTH, HEIGHT)
        self.window.add(self.view)
        self.window.show_all()
        self.loaded = False
        self.view.connect("load-changed", self._on_load)

    def _on_load(self, _view, event):
        if event == WebKit2.LoadEvent.FINISHED:
            self.loaded = True

    def load(self, url):
        self.view.load_uri(url)
        pump(lambda: self.loaded)

    def js(self, code):
        """Evaluates `code` and returns its value as a Python string, or None."""
        box = {}

        def done(view, result):
            try:
                value = view.evaluate_javascript_finish(result)
                box["v"] = None if value.is_undefined() or value.is_null() else value.to_string()
            except Exception as error:  # a script error
                box["v"] = f"ERROR {error}"

        self.view.evaluate_javascript(code, -1, None, None, None, done)
        pump(lambda: "v" in box)
        return box["v"]

    def wait_for(self, expression, timeout=15.0):
        pump(lambda: self.js(f"Boolean({expression})") == "true", timeout)

    def snapshot(self, path):
        box = {}

        def done(view, result):
            box["surface"] = view.get_snapshot_finish(result)

        self.view.get_snapshot(WebKit2.SnapshotRegion.VISIBLE, WebKit2.SnapshotOptions.NONE, None, done)
        pump(lambda: "surface" in box)
        box["surface"].write_to_png(path)


def run_probe(page, assets):
    page.js("window.__fontProbe = undefined; " f"{assets['probe']}({json.dumps(assets['args'])})" ".then((r) => { window.__fontProbe = JSON.stringify(r); });")
    pump(lambda: page.js("window.__fontProbe") is not None)
    return json.loads(page.js("window.__fontProbe"))


CLICK = """(() => { const b = [...document.querySelectorAll('.sidebar-item')]
  .find((e) => e.textContent.trim().startsWith(%s)); if (b) b.click(); return Boolean(b); })()"""


def go(page, label, ready):
    page.js(CLICK % json.dumps(label))
    page.wait_for(ready)
    time.sleep(0.3)


def table(rows):
    for r in rows:
        faces = ",".join(r["faces"]) or "-"
        print(f"  {r['selector']}\n    text={r['text']!r} first-family={r['family']!r} faces=[{faces}] verdict={r['verdict']}")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--ui", default=os.path.join(REPO, "ui"), help="the ui folder to serve")
    parser.add_argument("--build", action="store_true", help="serve a production build under the Tauri CSP instead of the dev server")
    parser.add_argument("--png", default=None, help="where to save a PNG of the PR detail")
    parser.add_argument("--all-rows", action="store_true", help="print every element of every screen")
    args = parser.parse_args()

    out = subprocess.run(
        ["node", os.path.join(REPO, "scripts", "proof", "webkitgtk-fonts-assets.ts")],
        cwd=REPO, check=True, capture_output=True, text=True,
    ).stdout
    assets = json.loads(out)

    server, url = start_built(os.path.abspath(args.ui)) if args.build else start_vite(os.path.abspath(args.ui))
    try:
        print(f"WebKit2GTK {WebKit2.get_major_version()}.{WebKit2.get_minor_version()}.{WebKit2.get_micro_version()}, serving {os.path.abspath(args.ui)}")
        page = Page(assets["init"])
        page.load(url)
        page.wait_for("document.querySelector('.issue-row.active')")
        time.sleep(0.5)

        screens = [
            ("Issues (list)", None, "document.querySelector('.issue-row.active')"),
            ("Inbox", "Inbox", "document.querySelector('.inbox-row')"),
            ("Pull requests (list)", "Pull requests", "document.querySelector('[aria-label=\"Pull requests\"][role=listbox] [role=option]')"),
        ]
        leaks = 0
        for name, label, ready in screens:
            if label:
                go(page, label, ready)
            result = run_probe(page, assets)
            leaks += len(result["found"])
            print(f"\n== {name}: {len(result['rows'])} text elements, {len(result['found'])} leaks")
            table(result["rows"] if args.all_rows else [r for r in result["rows"] if r["verdict"] != "ok"])

        # Open the first pull request with Enter on its list, as a person does.
        page.js("""(() => { const l = document.querySelector('[aria-label="Pull requests"][role=listbox]'); l.focus();
          l.dispatchEvent(new KeyboardEvent('keydown', {key: 'Enter', bubbles: true})); })()""")
        page.wait_for("document.querySelector('.hint-bar .hint') && document.querySelector('.pr-overview')")
        time.sleep(0.5)
        page.js("document.fonts.ready.then(() => { window.__ready = true; })")
        pump(lambda: page.js("window.__ready") == "true")
        result = run_probe(page, assets)
        leaks += len(result["found"])
        hint_rows = [r for r in result["rows"] if ".hint" in r["selector"] or "hint-bar" in r["selector"]]
        print(f"\n== PR detail: {len(result['rows'])} text elements, {len(result['found'])} leaks")
        print("-- every element:")
        table(result["rows"])
        print("-- the hint bar:")
        table(hint_rows)
        painted = page.js("getComputedStyle(document.querySelector('.hint-bar .hint')).fontFamily")
        print(f"-- computed font-family of the hint bar: {painted}")

        if args.png:
            os.makedirs(os.path.dirname(os.path.abspath(args.png)), exist_ok=True)
            page.snapshot(args.png)
            print(f"-- snapshot: {args.png}")

        for name, label, ready in [
            ("Releases", "Releases", "document.querySelector('[aria-label=\"Releases\"]')"),
            ("Actions", "Actions", "document.querySelector('[aria-label=\"Runs\"]')"),
            ("Sources", "Sources", "document.querySelector('[aria-label=\"Sources\"]')"),
        ]:
            go(page, label, ready)
            result = run_probe(page, assets)
            leaks += len(result["found"])
            print(f"\n== {name}: {len(result['rows'])} text elements, {len(result['found'])} leaks")
            table(result["rows"] if args.all_rows else [r for r in result["rows"] if r["verdict"] != "ok"])

        print("\n== document.fonts")
        entries = json.loads(
            page.js("JSON.stringify([...document.fonts].map((f) => ({family: f.family, style: f.style, status: f.status, range: f.unicodeRange.slice(0, 32)})))")
        )
        for e in entries:
            print(f"  {e['family']:<22} {e['style']:<7} {e['status']:<9} {e['range']}")
        print(f"\nTOTAL LEAKS: {leaks}")
        return 1 if leaks else 0
    finally:
        if args.build:
            server.shutdown()
        else:
            os.killpg(os.getpgid(server.pid), signal.SIGTERM)


if __name__ == "__main__":
    sys.exit(main())
