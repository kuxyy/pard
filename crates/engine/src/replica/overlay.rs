//! The overlay (ADR-0008 decision 2): the visible value is the remote value in `cache.db` with
//! the pending mutations of the write queue applied in order. Nothing optimistic is written to
//! the cache, so a rollback only takes an entry out of the overlay.

use std::collections::HashMap;

use super::write_queue::{Entry, EntryState};
use crate::model::{ItemWrite, ProjectItem};
use crate::send::Mutation;

/// The entries whose payload pard can read, oldest first, with their mutation.
pub(crate) fn parse(entries: &[Entry]) -> Vec<(Entry, Mutation)> {
    entries
        .iter()
        .filter_map(|e| Some((e.clone(), Mutation::parse(&e.payload)?)))
        .collect()
}

/// Applies every entry not rejected to the items it changes, and says where each item's latest
/// change stands: pending, retrying after a failed send, or the last refusal when nothing is
/// pending.
pub(crate) fn apply(items: &mut [ProjectItem], parsed: &[(Entry, Mutation)]) {
    if parsed.is_empty() {
        return;
    }
    let mut by_item: HashMap<&str, Vec<&(Entry, Mutation)>> = HashMap::new();
    for pair in parsed {
        by_item.entry(pair.1.item_id()).or_default().push(pair);
    }
    for item in items {
        let Some(entries) = by_item.get(item.node_id.as_str()) else {
            continue;
        };
        let mut pending = None;
        let mut rejected = None;
        for (entry, mutation) in entries {
            if entry.state == EntryState::Rejected {
                rejected = Some(entry);
            } else {
                mutation.apply(&mut item.fields);
                pending = Some(entry);
            }
        }
        item.write = match (pending, rejected) {
            (Some(entry), _) => Some(match (&entry.error, entry.attempts) {
                (Some(error), 1..) => ItemWrite::Retrying {
                    error: error.clone(),
                },
                _ => ItemWrite::Pending,
            }),
            (None, Some(entry)) => Some(ItemWrite::Rejected {
                reason: entry.error.clone().unwrap_or_default(),
            }),
            (None, None) => None,
        };
    }
}
