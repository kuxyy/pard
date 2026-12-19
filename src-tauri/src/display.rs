//! Linux display pacing. The feature-list API is missing from the Rust bindings.
#![allow(unsafe_code)] // The only FFI boundary for display.c.

use webkit2gtk::glib::object::ObjectType;

unsafe extern "C" {
    fn pard_display_rate(view: *mut webkit2gtk::ffi::WebKitWebView);
}

pub fn configure(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        let view = webview.inner();
        // SAFETY: with_webview runs on the GTK thread. The owned view lives
        // through this synchronous call, which retains no pointers.
        unsafe { pard_display_rate(view.as_ptr()) }
    })
}

#[cfg(test)]
mod tests {
    unsafe extern "C" {
        fn pard_period(clock_khz: u32, width: u32, height: u32) -> i64;
        fn pard_output(kind: u32, sequence: u32) -> i32;
        fn pard_deadline(now: i64, previous: i64, period: i64) -> i64;
    }

    #[test]
    fn uses_the_active_mode_without_a_sixty_hz_ceiling() {
        // SAFETY: the helpers take only scalar values, no handles or pointers.
        unsafe {
            for hz in [60, 120, 144, 165, 240, 360, 500] {
                assert_eq!(
                    pard_period(2000 * hz, 2000, 1000),
                    1_000_000_000 / i64::from(hz)
                );
            }
            assert_eq!(
                pard_period(285550, 2080, 1144),
                2080_i64 * 1144 * 1000000 / 285550
            );
            assert_eq!(pard_period(0, 2080, 1144), 0);
        }
    }

    #[test]
    fn only_relative_probes_and_single_frame_waits_select_an_output() {
        // SAFETY: scalar inputs for libdrm's request flags.
        unsafe {
            assert_eq!(pard_output(1, 0), 0);
            assert_eq!(pard_output(0x20000001, 1), 1);
            assert_eq!(pard_output(7, 1), 3);
            assert_eq!(pard_output(0, 1), -1);
            assert_eq!(pard_output(1, 2), -1);
            assert_eq!(pard_output(0x4000001, 1), -1);
        }
    }

    #[test]
    fn a_late_wakeup_neither_drifts_nor_replays_missed_frames() {
        // SAFETY: scalar monotonic times and a positive period.
        unsafe {
            assert_eq!(pard_deadline(100, 0, 8), 108);
            assert_eq!(pard_deadline(109, 108, 8), 116);
            assert_eq!(pard_deadline(135, 108, 8), 140);
        }
    }
}
