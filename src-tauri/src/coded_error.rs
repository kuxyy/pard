//! The one shape of a refusal on the wire: `{ code, message }` (`parseRefusal` in `ui/src/ipc/`
//! reads it).

use serde::{Deserialize, Serialize};
use specta::Type;

/// Why a command was refused: `code` is stable and the UI branches on it (`name-taken`,
/// `no-source`, `public-repository`, `not-writable`, `not-found`, `needs-permission`,
/// `rate-limited`, `github`, `storage`, `queue`...); `message` is written for people.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct CodedErrorView {
    pub code: String,
    pub message: String,
}

impl CodedErrorView {
    pub fn new(code: &str, message: String) -> Self {
        Self {
            code: code.to_string(),
            message,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_travels_as_a_code_and_a_message_and_nothing_else() {
        let json = serde_json::to_value(CodedErrorView::new("name-taken", "Taken.".into()))
            .unwrap_or_default();
        assert_eq!(
            json,
            serde_json::json!({ "code": "name-taken", "message": "Taken." })
        );
    }
}
