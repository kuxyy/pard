//! The Project workflows Reader (Issue #35): the built-in workflows of every chosen Project, in
//! one GraphQL `nodes(ids:)` query for 1 point whatever their number (ADR-0004 tier 2).
//!
//! A workflow turned on or off on github.com moves neither the Project's REST `ETag` nor its
//! `/fields` `ETag` (api-proof.md › Idle probe proofs, Issue #31 Proof B), so the free probes of
//! the Project items Reader never see it. This read is how pard does, on its own interval and
//! whenever the app asks (back from the Workflows page, Sources opened, the refresh button).
//!
//! Only the workflows of Projects already in `cache.db` are replaced, and only those that differ
//! come back as changed. The adapter keeps them in the layout it remembers, so a later `304`
//! items read never brings back older ones.

use crate::db::Writer;
use crate::github::Github;
use crate::replica;

use super::{Read, SyncError};

/// Reads the workflows of `project_ids` and keeps those that changed. No Project, no call.
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    project_ids: &[String],
) -> Result<Read, SyncError> {
    if project_ids.is_empty() {
        return Ok(Read::default());
    }
    let answer = github.read_project_workflows(project_ids.to_vec()).await?;
    Ok(Read {
        changed: replica::apply_project_workflows(cache, answer.value)?,
        usage: answer.usage,
    })
}
