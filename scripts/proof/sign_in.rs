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
    println!("Open {} and type {}", code.verification_uri, code.user_code);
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
