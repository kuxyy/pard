//! Sign-in with the OAuth device flow, and token refresh.
//!
//! The app is the `pard` OAuth App. Its client ID is public and ships in the binary; the device
//! flow needs no client secret, and neither does refreshing a token it issued. Tokens expire
//! after 8 hours and are refreshed with a refresh token that lasts 6 months
//! (docs.github.com › Authorizing OAuth apps).
//!
//! Parsing GitHub's answers is pure and tested offline; the HTTP calls are a thin layer on top.
//! Storing the token is the app's job (OS keychain, in `src-tauri`).

use serde::Deserialize;

use crate::clock::Timestamp;

mod upgrade;

pub use upgrade::{DeviceFlow, UpgradeOutcome, upgrade};

/// The `pard` OAuth App.
pub const CLIENT_ID: &str = "Ov23li0QCnpgVjhznQ5p";

/// `repo` for issues and pull requests, `read:org` for team reviewers and for the repositories of
/// an organization. A token that still carries `project` from an earlier sign-in keeps working.
pub const SCOPES: &str = "repo read:org";

/// What the planning copy needs on top of [`SCOPES`]: reading the user's GitHub Projects
/// (ADR-0012). Asked only when the user chooses to copy from a Project.
pub const PROJECT_READ_SCOPE: &str = "read:project";

/// [`SCOPES`] and [`PROJECT_READ_SCOPE`], as the device flow takes them.
pub fn scopes_with_project_read() -> String {
    format!("{SCOPES} {PROJECT_READ_SCOPE}")
}

const DEVICE_CODE_URL: &str = "https://github.com/login/device/code";
const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const VIEWER_URL: &str = "https://api.github.com/graphql";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// Refresh this long before the access token expires.
const REFRESH_MARGIN_MS: i64 = 5 * 60_000;

/// What to show the user: open `verification_uri` and type `user_code`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at: Timestamp,
    /// Wait at least this long between polls.
    pub interval_ms: i64,
}

/// A signed-in user's tokens. `Debug` never prints them.
/// Serializable so the app can keep it in the OS keychain.
#[derive(Clone, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct Token {
    pub access_token: String,
    /// `None` when the app does not use expiring tokens.
    pub expires_at: Option<Timestamp>,
    pub refresh_token: Option<String>,
    pub refresh_expires_at: Option<Timestamp>,
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Token")
            .field("access_token", &"<hidden>")
            .field("expires_at", &self.expires_at)
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<hidden>"),
            )
            .field("refresh_expires_at", &self.refresh_expires_at)
            .finish()
    }
}

impl Token {
    /// True when the access token expires within 5 minutes and a refresh token is available.
    pub fn should_refresh(&self, now: Timestamp) -> bool {
        self.refresh_token.is_some()
            && self
                .expires_at
                .is_some_and(|at| now.0 >= at.0 - REFRESH_MARGIN_MS)
    }
}

/// GitHub's answer to one poll of the device flow, or to a refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Grant {
    Granted(Token),
    /// The user has not typed the code yet: poll again after the interval.
    Pending,
    /// Polled too fast: wait this new interval from now on.
    SlowDown {
        interval_ms: i64,
    },
    /// The code expired (15 minutes): start over.
    Expired,
    /// The user refused.
    Denied,
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("could not reach GitHub: {0}")]
    Network(String),
    #[error("GitHub answered something unexpected: {0}")]
    Unexpected(String),
    /// Includes a refresh token that expired or was revoked: sign in again.
    #[error("GitHub refused the sign-in: {0}")]
    Refused(String),
}

#[derive(Deserialize)]
struct DeviceCodeBody {
    device_code: String,
    user_code: String,
    verification_uri: String,
    expires_in: i64,
    interval: i64,
}

/// Parses the answer to `POST /login/device/code`.
pub fn parse_device_code(body: &str, now: Timestamp) -> Result<DeviceCode, AuthError> {
    let b: DeviceCodeBody =
        serde_json::from_str(body).map_err(|_| AuthError::Unexpected(error_text(body)))?;
    Ok(DeviceCode {
        device_code: b.device_code,
        user_code: b.user_code,
        verification_uri: b.verification_uri,
        expires_at: Timestamp(now.0 + b.expires_in * 1000),
        interval_ms: b.interval * 1000,
    })
}

#[derive(Deserialize)]
struct TokenBody {
    access_token: Option<String>,
    expires_in: Option<i64>,
    refresh_token: Option<String>,
    refresh_token_expires_in: Option<i64>,
    error: Option<String>,
    error_description: Option<String>,
    interval: Option<i64>,
}

/// Parses the answer to `POST /login/oauth/access_token`, for a device poll or a refresh.
/// GitHub answers `200` with an `error` field when the grant is not ready.
pub fn parse_grant(body: &str, now: Timestamp) -> Result<Grant, AuthError> {
    let b: TokenBody =
        serde_json::from_str(body).map_err(|_| AuthError::Unexpected(error_text(body)))?;
    if let Some(access_token) = b.access_token {
        let after = |secs: Option<i64>| secs.map(|s| Timestamp(now.0 + s * 1000));
        return Ok(Grant::Granted(Token {
            access_token,
            expires_at: after(b.expires_in),
            refresh_token: b.refresh_token,
            refresh_expires_at: after(b.refresh_token_expires_in),
        }));
    }
    match b.error.as_deref() {
        Some("authorization_pending") => Ok(Grant::Pending),
        Some("slow_down") => Ok(Grant::SlowDown {
            interval_ms: b.interval.unwrap_or(10) * 1000,
        }),
        Some("expired_token") => Ok(Grant::Expired),
        Some("access_denied") => Ok(Grant::Denied),
        Some(other) => Err(AuthError::Refused(
            b.error_description.unwrap_or_else(|| other.to_string()),
        )),
        None => Err(AuthError::Unexpected(error_text(body))),
    }
}

#[derive(Deserialize)]
struct ViewerBody {
    data: Option<ViewerData>,
}

#[derive(Deserialize)]
struct ViewerData {
    viewer: ViewerLogin,
}

#[derive(Deserialize)]
struct ViewerLogin {
    login: String,
}

/// Parses the answer to `query { viewer { login } }`.
pub fn parse_viewer_login(body: &str) -> Result<String, AuthError> {
    serde_json::from_str::<ViewerBody>(body)
        .ok()
        .and_then(|b| b.data)
        .map(|d| d.viewer.login)
        .ok_or_else(|| AuthError::Unexpected(error_text(body)))
}

/// A short, token-free excerpt of an unexpected body, for the error message.
fn error_text(body: &str) -> String {
    let excerpt: String = body.chars().take(120).collect();
    if excerpt.contains("access_token") || excerpt.contains("refresh_token") {
        "<a body with tokens in an unexpected shape>".to_string()
    } else {
        excerpt
    }
}

async fn post_form(
    http: &reqwest::Client,
    url: &str,
    form: &[(&str, &str)],
) -> Result<String, AuthError> {
    let response = http
        .post(url)
        .header(reqwest::header::ACCEPT, "application/json")
        .form(form)
        .send()
        .await
        .map_err(|e| AuthError::Network(e.to_string()))?;
    response
        .text()
        .await
        .map_err(|e| AuthError::Network(e.to_string()))
}

/// The device flow and token refresh, with their own HTTP client so callers need none.
#[derive(Default)]
pub struct SignIn {
    http: reqwest::Client,
}

impl SignIn {
    pub fn new() -> SignIn {
        SignIn::default()
    }

    /// Starts the device flow: show the result to the user, then [`SignIn::poll`] every
    /// `interval_ms`.
    pub async fn start(&self, now: Timestamp) -> Result<DeviceCode, AuthError> {
        self.start_with(SCOPES, now).await
    }

    /// Starts the device flow asking for `scopes`, separated by spaces.
    pub async fn start_with(&self, scopes: &str, now: Timestamp) -> Result<DeviceCode, AuthError> {
        let body = post_form(
            &self.http,
            DEVICE_CODE_URL,
            &[("client_id", CLIENT_ID), ("scope", scopes)],
        )
        .await?;
        parse_device_code(&body, now)
    }

    /// The login of the account `access_token` belongs to, asked with that token alone: nothing
    /// stored changes.
    pub async fn login_of(&self, access_token: &str) -> Result<String, AuthError> {
        let response = self
            .http
            .post(VIEWER_URL)
            .bearer_auth(access_token)
            .header(reqwest::header::USER_AGENT, "pard")
            .json(&serde_json::json!({ "query": "query { viewer { login } }" }))
            .send()
            .await
            .map_err(|e| AuthError::Network(e.to_string()))?;
        let body = response
            .text()
            .await
            .map_err(|e| AuthError::Network(e.to_string()))?;
        parse_viewer_login(&body)
    }

    /// One poll of the device flow.
    pub async fn poll(&self, device_code: &str, now: Timestamp) -> Result<Grant, AuthError> {
        let body = post_form(
            &self.http,
            TOKEN_URL,
            &[
                ("client_id", CLIENT_ID),
                ("device_code", device_code),
                ("grant_type", DEVICE_GRANT),
            ],
        )
        .await?;
        parse_grant(&body, now)
    }

    /// Trades the refresh token for a new pair. The old pair stops working.
    pub async fn refresh(&self, refresh_token: &str, now: Timestamp) -> Result<Grant, AuthError> {
        let body = post_form(
            &self.http,
            TOKEN_URL,
            &[
                ("client_id", CLIENT_ID),
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
            ],
        )
        .await?;
        parse_grant(&body, now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Timestamp = Timestamp(1_000_000);

    #[test]
    fn a_device_code_becomes_what_the_user_sees() {
        let body = r#"{"device_code":"3584d83530557fdd1f46af8289938c8ef79f9dc5","user_code":"WDJB-MJHT","verification_uri":"https://github.com/login/device","expires_in":900,"interval":5}"#;
        let code = parse_device_code(body, NOW).unwrap();
        assert_eq!(code.user_code, "WDJB-MJHT");
        assert_eq!(code.verification_uri, "https://github.com/login/device");
        assert_eq!(code.expires_at, Timestamp(NOW.0 + 900_000));
        assert_eq!(code.interval_ms, 5_000);
    }

    #[test]
    fn a_granted_token_carries_its_expiry_and_refresh_token() {
        let body = r#"{"access_token":"ghu_x","expires_in":28800,"refresh_token":"ghr_y","refresh_token_expires_in":15897600,"token_type":"bearer","scope":""}"#;
        let Grant::Granted(token) = parse_grant(body, NOW).unwrap() else {
            panic!("expected a token");
        };
        assert_eq!(token.access_token, "ghu_x");
        assert_eq!(token.expires_at, Some(Timestamp(NOW.0 + 28_800_000)));
        assert_eq!(token.refresh_token.as_deref(), Some("ghr_y"));
        assert_eq!(
            token.refresh_expires_at,
            Some(Timestamp(NOW.0 + 15_897_600_000))
        );
    }

    #[test]
    fn the_waiting_answers_are_told_apart() {
        let grant = |error: &str| parse_grant(&format!(r#"{{"error":"{error}"}}"#), NOW).unwrap();
        assert_eq!(grant("authorization_pending"), Grant::Pending);
        assert_eq!(grant("expired_token"), Grant::Expired);
        assert_eq!(grant("access_denied"), Grant::Denied);
        assert_eq!(
            parse_grant(r#"{"error":"slow_down","interval":10}"#, NOW).unwrap(),
            Grant::SlowDown {
                interval_ms: 10_000
            }
        );
    }

    #[test]
    fn a_bad_refresh_token_asks_for_a_new_sign_in() {
        let body = r#"{"error":"bad_refresh_token","error_description":"The refresh token passed is incorrect or expired."}"#;
        let error = parse_grant(body, NOW).unwrap_err();
        assert!(matches!(error, AuthError::Refused(m) if m.contains("expired")));
    }

    #[test]
    fn a_token_refreshes_five_minutes_before_it_expires() {
        let token = Token {
            access_token: "ghu_x".into(),
            expires_at: Some(Timestamp(NOW.0 + 28_800_000)),
            refresh_token: Some("ghr_y".into()),
            refresh_expires_at: None,
        };
        assert!(!token.should_refresh(Timestamp(NOW.0 + 28_800_000 - 300_001)));
        assert!(token.should_refresh(Timestamp(NOW.0 + 28_800_000 - 300_000)));
        let no_refresh = Token {
            refresh_token: None,
            ..token
        };
        assert!(!no_refresh.should_refresh(Timestamp(NOW.0 + 28_800_000)));
    }

    #[test]
    fn tokens_never_show_up_in_debug_output_or_errors() {
        let token = Token {
            access_token: "ghu_secret".into(),
            expires_at: None,
            refresh_token: Some("ghr_secret".into()),
            refresh_expires_at: None,
        };
        let shown = format!("{token:?}");
        assert!(!shown.contains("secret"), "{shown}");

        let odd = r#"{"access_token": 42, "refresh_token": "ghr_secret"}"#;
        let error = parse_grant(odd, NOW).unwrap_err().to_string();
        assert!(!error.contains("secret"), "{error}");
    }
}
