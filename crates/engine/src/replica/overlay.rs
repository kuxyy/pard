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

/// Applies every entry not rejected to the items it changes, and says where the item's changes
/// stand: retrying, with the error of the oldest unsettled entry whose send failed (the one
/// holding the item, whatever was queued after it, and a rate limit on the first send too),
/// else pending, else the last refusal when nothing is pending.
pub(crate) fn apply(items: &mut [ProjectItem], parsed: &[(Entry, Mutation)]) {
    if parsed.is_empty() {
        return;
    }
    let mut by_item: HashMap<&str, Vec<&(Entry, Mutation)>> = HashMap::new();
    for pair in parsed {
        if let Some(item_id) = pair.1.item_id() {
            by_item.entry(item_id).or_default().push(pair);
        }
    }
    for item in items {
        let Some(entries) = by_item.get(item.node_id.as_str()) else {
            continue;
        };
        let mut pending = false;
        let mut failing: Option<&String> = None;
        let mut rejected = None;
        for (entry, mutation) in entries {
            if entry.state == EntryState::Rejected {
                rejected = Some(entry);
            } else {
                mutation.apply(&mut item.fields);
                pending = true;
                // `retry_later` sets the error; nothing else does for an unsettled entry.
                failing = failing.or(entry.error.as_ref());
            }
        }
        item.write = match (pending, failing, rejected) {
            (true, Some(error), _) => Some(ItemWrite::Retrying {
                error: error.clone(),
            }),
            (true, None, _) => Some(ItemWrite::Pending),
            (false, _, Some(entry)) => Some(ItemWrite::Rejected {
                reason: entry.error.clone().unwrap_or_default(),
            }),
            (false, _, None) => None,
        };
    }
}
