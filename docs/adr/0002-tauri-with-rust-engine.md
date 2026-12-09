# ADR-0002: Tauri 2 with a Rust engine and a React UI

- **Date:** 2026-12-08
- **Status:** Accepted. Replaces the Electron choice in the initial scope.

## Context

The app must open in under 1 s, react to the keyboard in under 50 ms and run on Windows, macOS and Linux. The heavy part (SQLite, sync, write queue, GitHub client) is isolated from the UI either way. The owner also wants to use the project to learn Rust and to make system design decisions with a wider repertoire.

## Decision

Tauri 2. The engine is a Rust crate (`crates/engine`) with no dependency on Tauri. The UI is React + TypeScript in the system webview. Communication through typed IPC generated from Rust (`tauri-specta`). See [architecture.md](../architecture.md).

Initial libraries, to be confirmed in milestone 0b: `tokio`, `reqwest`, `rusqlite` (bundled SQLite with FTS5), `keyring` for the OS keychain, `thiserror`, `serde`, and `cynic` or `graphql_client` for compile-time-checked GraphQL queries.

## Alternatives considered

- **Electron + TypeScript:** one ecosystem and faster iteration, but a heavier app (Chromium ships with it) and slower start. Rejected for the performance and learning goals.
- **Rust with a native UI (egui, Iced, GPUI):** no webview, but the intended polish (typography, rich editor, components) would cost far more. Rejected.

## Consequences

- **Three webview engines.** Windows uses WebView2 (Chromium), macOS uses WKWebView (Safari) and Linux uses WebKitGTK. The UI can't rely on recent CSS or JS features without checking all three.
- **Linux is the weak spot.** In WebKitGTK, scrolling long lists and `backdrop-filter` (the palette blur) tend to be slower, and there are known blank-window cases with Wayland and NVIDIA. Mitigation: virtualized lists from the start, an opaque fallback for the blur, CI builds on all three OSes and a scroll measurement on Linux in milestone 2.
- The engine is plain Rust, testable without Tauri, which also makes it reusable later (CLI, server).
- Rust iterates more slowly than TypeScript. The UI stays in TypeScript so that cost isn't paid where the loop is fastest.
