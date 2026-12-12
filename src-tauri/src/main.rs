// Hides the console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Returns true when WebKitGTK's DMA-BUF renderer should be disabled to avoid blank windows on
/// Linux with Wayland and the proprietary NVIDIA driver (ADR-0002). Respects an explicit user
/// override of `WEBKIT_DISABLE_DMABUF_RENDERER`.
fn should_disable_dmabuf(
    wayland_display: Option<&str>,
    user_override: Option<&str>,
    nvidia_present: bool,
) -> bool {
    let on_wayland = wayland_display.is_some_and(|value| !value.is_empty());
    on_wayland && nvidia_present && user_override.is_none()
}

/// Applies the Wayland + NVIDIA WebKitGTK workaround before any threads or GTK state exist.
#[cfg(target_os = "linux")]
fn configure_linux_webview() {
    use std::path::Path;

    let wayland_display = std::env::var("WAYLAND_DISPLAY").ok();
    let user_override = std::env::var("WEBKIT_DISABLE_DMABUF_RENDERER").ok();
    let nvidia_present =
        Path::new("/proc/driver/nvidia/version").exists() || Path::new("/dev/nvidia0").exists();

    if should_disable_dmabuf(
        wayland_display.as_deref(),
        user_override.as_deref(),
        nvidia_present,
    ) {
        // SAFETY: Called at the very start of `main` before Tauri, Tokio, or GTK spawns any
        // threads, so mutating the process environment has no concurrent readers.
        #[allow(unsafe_code)]
        unsafe {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn configure_linux_webview() {
    let _ = should_disable_dmabuf;
}

fn main() -> std::process::ExitCode {
    configure_linux_webview();
    match pard_lib::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("pard failed to start: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::should_disable_dmabuf;

    #[test]
    fn disables_dmabuf_on_wayland_with_nvidia_when_unset() {
        assert!(should_disable_dmabuf(Some("wayland-0"), None, true));
    }

    #[test]
    fn respects_explicit_user_override() {
        assert!(!should_disable_dmabuf(Some("wayland-0"), Some("0"), true));
        assert!(!should_disable_dmabuf(Some("wayland-0"), Some("1"), true));
    }

    #[test]
    fn leaves_dmabuf_enabled_on_x11_or_without_nvidia() {
        assert!(!should_disable_dmabuf(None, None, true));
        assert!(!should_disable_dmabuf(Some(""), None, true));
        assert!(!should_disable_dmabuf(Some("wayland-0"), None, false));
    }
}
