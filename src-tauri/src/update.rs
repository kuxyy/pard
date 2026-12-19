//! Updates: pard asks GitHub Releases whether a newer version is out, and says so in
//! the sidebar. The answer, `latest.json`, is a release download, not the API: it spends nothing
//! of the rate limits. Every update is checked against the public key in `tauri.conf.json`
//! before it runs.
//!
//! On macOS and Windows pard replaces itself. On Linux only the AppImage does; a `.deb` install
//! is told where to download the new version instead. A debug build never asks: `tauri dev` stays off the network for this.

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::{Update, UpdaterExt};
use tokio::sync::Mutex;

/// Where pard's releases are, for an install that cannot replace itself.
const RELEASES: &str = "https://github.com/kuxyy/pard/releases/tag";

/// The update found by the last check, kept so installing it asks nothing again.
#[derive(Default)]
pub(crate) struct Updates {
    found: Mutex<Option<Update>>,
}

/// How the person gets a newer version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind")]
pub(crate) enum UpdateHow {
    /// pard downloads it, checks its signature, replaces itself and restarts.
    Restart,
    /// pard cannot replace itself (a `.deb` install on Linux): the release page opens.
    Download { url: String },
}

/// A newer version than the one running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub(crate) struct UpdateView {
    pub(crate) version: String,
    pub(crate) how: UpdateHow,
}

/// Whether this install can replace itself: on macOS and Windows always; on Linux only an
/// AppImage, whose runtime sets `APPIMAGE`.
fn replaces_itself() -> bool {
    !cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some()
}

/// How an update to `version` is had: in place when the install `replaces_itself`, else from
/// the release page.
pub(crate) fn update_how(replaces_itself: bool, version: &str) -> UpdateHow {
    if replaces_itself {
        UpdateHow::Restart
    } else {
        UpdateHow::Download {
            url: format!("{RELEASES}/v{version}"),
        }
    }
}

/// Asks GitHub Releases for a newer version. `None`: this is the newest, or a debug build.
#[tauri::command]
pub(crate) async fn check_update(
    app: AppHandle,
    updates: State<'_, Updates>,
) -> Result<Option<UpdateView>, String> {
    if cfg!(debug_assertions) {
        return Ok(None);
    }
    let found = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?;
    let view = found.as_ref().map(|update| UpdateView {
        version: update.version.clone(),
        how: update_how(replaces_itself(), &update.version),
    });
    *updates.found.lock().await = found;
    Ok(view)
}

/// Gets the update the last check found: installs it and restarts, or opens its release page.
#[tauri::command]
pub(crate) async fn apply_update(
    app: AppHandle,
    updates: State<'_, Updates>,
) -> Result<(), String> {
    let Some(update) = updates.found.lock().await.clone() else {
        return Err("No update was found to install.".into());
    };
    match update_how(replaces_itself(), &update.version) {
        UpdateHow::Download { url } => app
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| e.to_string()),
        UpdateHow::Restart => {
            update
                .download_and_install(|_, _| {}, || {})
                .await
                .map_err(|e| e.to_string())?;
            app.restart()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{UpdateHow, update_how};

    #[test]
    fn an_install_that_replaces_itself_restarts_a_deb_install_gets_the_release_page() {
        assert_eq!(update_how(true, "0.2.0"), UpdateHow::Restart);
        assert_eq!(
            update_how(false, "0.2.0"),
            UpdateHow::Download {
                url: "https://github.com/kuxyy/pard/releases/tag/v0.2.0".into()
            }
        );
    }
}
