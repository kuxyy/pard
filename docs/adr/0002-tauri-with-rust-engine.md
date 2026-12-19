# ADR-0002: Tauri 2 with a Rust engine and a React UI

- **Date:** 2026-12-08
- **Status:** Accepted (replaces the Electron choice in the initial scope)

## Context

The app must open in under 1 s, react to the keyboard in under 50 ms and run on Windows, macOS and Linux. The heavy part (SQLite, sync, write queue, GitHub client) is isolated from the UI either way. The owner also wants to use the project to learn Rust and to make system design decisions with a wider repertoire.

## Decision

Tauri 2. The engine is a Rust crate (`crates/engine`) with no dependency on Tauri. The UI is React + TypeScript in the system webview. Communication goes through typed IPC generated from Rust (`tauri-specta`). See [architecture.md](../architecture.md).

On Linux, let WebKitGTK schedule updates at the display rate by disabling its preference for rates near 60 FPS when available. Keep the Wayland/NVIDIA blank-window workaround. Prefer the driver's vblank signal. When the driver reports `EOPNOTSUPP` for [WebKitGTK's DRM probe or one-frame wait](https://github.com/WebKit/WebKit/blob/webkitgtk-2.54.3/Source/WebKit/UIProcess/glib/DisplayVBlankMonitorDRM.cpp), use the active output's mode period and absolute monotonic deadlines in that display link's thread. This matches the nominal frequency without hardware phase synchronization. Other errors, unknown modes and callers outside WebKit keep their original behavior.

The Linux desktop executable exports a local `drmWaitVBlank` wrapper for this purpose. This relies on the WebKitGTK 4.1 library name and the two relative requests whose replies WebKit ignores. Recheck those calls when upgrading WebKitGTK and remove the wrapper when its own [fallback](https://github.com/WebKit/WebKit/blob/webkitgtk-2.54.3/Source/WebKit/UIProcess/glib/DisplayVBlankMonitor.cpp) follows the active mode. No system libraries are changed.

Core Rust libraries: `tokio`, `reqwest`, `rusqlite` (bundled SQLite with FTS5), `keyring` for the OS keychain, `thiserror`, `serde`, `graphql_client` (queries in `.graphql` files that people and agents can read), and `tauri-specta` pinned to an exact release candidate (fallback: `specta` or `ts-rs` with generated `invoke` wrappers).

## Alternatives considered

- **Electron + TypeScript:** one ecosystem and faster iteration, but a heavier app (Chromium ships with it) and slower start. Rejected for the performance and learning goals.
- **Rust with a native UI (egui, Iced, GPUI):** no webview, but the intended polish (typography, rich editor, components) would cost far more. Rejected.

## Consequences

- **Three webview engines.** Windows uses WebView2 (Chromium), macOS uses WKWebView (Safari) and Linux uses WebKitGTK. The UI can't rely on recent CSS or JS features without checking all three.
- **Linux is the weak spot.** In WebKitGTK, scrolling long lists and `backdrop-filter` (the palette blur) tend to be slower, and there are known blank-window cases with Wayland and NVIDIA. Mitigation: virtualized lists from the start, an opaque fallback for the blur, CI builds on all three OSes and a scroll measurement on Linux.
- The engine is plain Rust, testable without Tauri, which also makes it reusable later (CLI, server).
- Rust iterates more slowly than TypeScript. The UI stays in TypeScript so that cost isn't paid where the loop is fastest.

## Amendments

- **2026-12-09:** Confirmed `rusqlite` (bundled), `graphql_client` and pinned `tauri-specta` (moved from the former ADR-0008 §7).
- **2026-12-18:** Use the active display rate for Linux rendering, including drivers without DRM vblank waits.
