//! Proof against the real GitHub: signs in with the device flow and prints what came back,
//! never the tokens. Not part of the test suite (AGENTS.md › Tests).
//!
//! Run: cargo run -p engine --example sign_in

use engine::clock::{Clock, SystemClock};
use engine::github::real::auth::{self, Grant};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let clock = SystemClock;
    let http = reqwest::Client::new();
    let code = auth::start(&http, clock.now()).await?;
    let copied = copy_to_clipboard(&code.user_code);
    println!(
        "Code {}{}. Paste it at {} (opening the browser).",
        code.user_code,
        if copied {
            ", copied to the clipboard"
        } else {
            ""
        },
        code.verification_uri
    );
    open_in_browser(&code.verification_uri);
    let mut interval = code.interval_ms;
    loop {
        tokio::time::sleep(std::time::Duration::from_millis(interval.unsigned_abs())).await;
        match auth::poll(&http, &code.device_code, clock.now()).await? {
            Grant::Pending => {}
            Grant::SlowDown { interval_ms } => interval = interval_ms,
            Grant::Expired => return Err("the code expired; run again".into()),
            Grant::Denied => return Err("access denied".into()),
            Grant::Granted(token) => {
                let hours = |at: Option<engine::clock::Timestamp>| {
                    at.map(|t| (t.0 - clock.now().0) / 3_600_000)
                };
                println!(
                    "Signed in. Access token expires in {:?} h; refresh token: {}, expires in {:?} h.",
                    hours(token.expires_at),
                    if token.refresh_token.is_some() {
                        "yes"
                    } else {
                        "no"
                    },
                    hours(token.refresh_expires_at),
                );
                let refreshed = match &token.refresh_token {
                    Some(refresh) => auth::refresh(&http, refresh, clock.now()).await?,
                    None => return Ok(()),
                };
                match refreshed {
                    Grant::Granted(_) => println!("Refresh without a client secret: works."),
                    other => println!("Refresh answered {other:?}"),
                }
                return Ok(());
            }
        }
    }
}

/// Best effort with the OS's own tools; the code is printed anyway.
fn copy_to_clipboard(text: &str) -> bool {
    use std::io::Write;
    let candidates: &[(&str, &[&str])] = if cfg!(windows) {
        &[("clip", &[])]
    } else if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else {
        &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"])]
    };
    candidates.iter().any(|(program, args)| {
        std::process::Command::new(program)
            .args(*args)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                if let Some(stdin) = child.stdin.as_mut() {
                    stdin.write_all(text.as_bytes())?;
                }
                child.wait()
            })
            .is_ok_and(|status| status.success())
    })
}

fn open_in_browser(url: &str) {
    let result = if cfg!(windows) {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .status()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).status()
    } else {
        std::process::Command::new("xdg-open").arg(url).status()
    };
    if result.is_err() {
        println!("Could not open the browser; open the link by hand.");
    }
}
