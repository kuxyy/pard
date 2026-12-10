//! The app: exposes the engine as typed IPC commands and events (architecture rule 4).
//! No business rules and no SQL here; those live in the engine.

use serde::Serialize;
use specta::Type;
use tauri::Manager;

/// What the window shows before any data exists.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AppInfo {
    pub name: String,
    pub header: String,
    pub version: String,
}

/// Example command: proves the typed IPC end to end.
#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        name: "pard".to_string(),
        header: "less noise. more progress.".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// Every command the UI may call. The TypeScript bindings are generated from this list.
pub fn ipc() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new().commands(tauri_specta::collect_commands![app_info])
}

/// Where the generated bindings live, relative to this crate.
pub const BINDINGS_PATH: &str = "../ui/src/ipc/bindings.ts";

/// Writes the TypeScript bindings. CI runs this and fails if the committed file differs.
pub fn export_bindings(path: &std::path::Path) -> Result<(), String> {
    ipc()
        .export(specta_typescript::Typescript::default(), path)
        .map_err(|e| e.to_string())
}

pub fn run() -> Result<(), tauri::Error> {
    let ipc = ipc();
    tauri::Builder::default()
        .invoke_handler(ipc.invoke_handler())
        .setup(move |app| {
            ipc.mount_events(app)?;
            let data_dir = app.path().app_data_dir()?.join("default");
            // Signed out until the keychain holds a token: reads fail with `Unauthorized`.
            let deps = engine::Deps {
                github: std::sync::Arc::new(engine::github::real::RealGithub::new(String::new())),
                clock: std::sync::Arc::new(engine::clock::SystemClock),
            };
            let engine = engine::Engine::open(engine::Config { data_dir }, deps)?;
            app.manage(engine);
            Ok(())
        })
        .run(tauri::generate_context!())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regenerates the bindings. CI then runs `git diff --exit-code ui/src/ipc`.
    #[test]
    fn export_typescript_bindings() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(BINDINGS_PATH);
        export_bindings(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("appInfo"),
            "the example command is in the bindings"
        );
    }
}
