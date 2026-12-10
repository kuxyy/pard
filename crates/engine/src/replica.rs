//! The Replica: remote values in `cache.db`, pending mutations in the write queue (ADR-0008).
//!
//! Today it holds only the write queue's states and the confirmation that spans both files.
//! `read`, `apply_remote`, `propose` and the overlay arrive with the features that need them.

pub(crate) mod write_queue;
