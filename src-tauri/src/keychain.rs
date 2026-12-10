//! The signed-in user's token, kept in the OS keychain (architecture.md › Layers): Credential
//! Manager on Windows, Keychain on macOS, the Secret Service on Linux.

use engine::github::real::auth::Token;

const SERVICE: &str = "io.github.kuxyy.pard";
const ACCOUNT: &str = "github";

#[derive(Debug, thiserror::Error)]
pub enum KeychainError {
    #[error("the OS keychain refused: {0}")]
    Store(String),
    #[error("the token in the OS keychain is unreadable: {0}")]
    Format(String),
}

fn entry() -> Result<keyring::Entry, KeychainError> {
    keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| KeychainError::Store(e.to_string()))
}

/// The stored text. Kept apart from the keychain so it is tested without one.
pub fn encode(token: &Token) -> Result<String, KeychainError> {
    serde_json::to_string(token).map_err(|e| KeychainError::Format(e.to_string()))
}

/// serde's message can quote a value, which may be a token: only its position is kept.
pub fn decode(text: &str) -> Result<Token, KeychainError> {
    serde_json::from_str(text)
        .map_err(|e| KeychainError::Format(format!("line {}, column {}", e.line(), e.column())))
}

/// `None` when nobody signed in on this machine.
pub fn load() -> Result<Option<Token>, KeychainError> {
    match entry()?.get_password() {
        Ok(text) => decode(&text).map(Some),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(KeychainError::Store(e.to_string())),
    }
}

pub fn save(token: &Token) -> Result<(), KeychainError> {
    entry()?
        .set_password(&encode(token)?)
        .map_err(|e| KeychainError::Store(e.to_string()))
}

pub fn delete() -> Result<(), KeychainError> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(KeychainError::Store(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::clock::Timestamp;

    #[test]
    fn a_token_survives_the_round_trip() {
        let token = Token {
            access_token: "ghu_x".into(),
            expires_at: Some(Timestamp(1_000)),
            refresh_token: Some("ghr_y".into()),
            refresh_expires_at: Some(Timestamp(2_000)),
        };
        assert_eq!(decode(&encode(&token).unwrap()).unwrap(), token);
    }

    #[test]
    fn unreadable_text_is_an_error_that_shows_no_token() {
        // serde's own message would quote the string it did not expect.
        let error = decode(r#"{"access_token":"ghu_x","expires_at":"ghu_secret"}"#)
            .unwrap_err()
            .to_string();
        assert!(!error.contains("ghu_secret"), "{error}");
    }
}
