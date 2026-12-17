//! Ids the engine gives to things it creates itself (architecture rule 9). Nothing else in the
//! crate may generate one.

use std::sync::atomic::{AtomicU64, Ordering};

/// Where the engine gets a fresh id. Two calls never return the same text.
pub trait IdGenerator: Send + Sync {
    fn next(&self) -> String;
}

/// Random ids that stay unique across machines, so projects can sync later (ADR-0013).
#[derive(Debug, Default)]
pub struct SystemIds;

impl IdGenerator for SystemIds {
    #[expect(
        clippy::disallowed_methods,
        reason = "SystemIds is the one adapter that generates random ids (architecture rule 9)"
    )]
    fn next(&self) -> String {
        uuid::Uuid::new_v4().to_string()
    }
}

/// `1`, `2`, `3`... For tests, where the ids must be known in advance.
#[derive(Debug)]
pub struct SequentialIds(AtomicU64);

impl SequentialIds {
    pub fn new() -> Self {
        SequentialIds(AtomicU64::new(1))
    }
}

impl Default for SequentialIds {
    fn default() -> Self {
        Self::new()
    }
}

impl IdGenerator for SequentialIds {
    fn next(&self) -> String {
        self.0.fetch_add(1, Ordering::SeqCst).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_ids_are_never_repeated() {
        let ids = SystemIds;
        assert_ne!(ids.next(), ids.next());
    }

    #[test]
    fn sequential_ids_count_from_one() {
        let ids = SequentialIds::default();
        assert_eq!((ids.next(), ids.next()), ("1".to_string(), "2".to_string()));
    }
}
