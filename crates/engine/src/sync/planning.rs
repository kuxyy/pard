//! The planning definitions Reader (ADR-0012): what each chosen repository offers to plan with,
//! for every chosen repository in one aliased GraphQL query, 1 point in all.
//!
//! GitHub has no probe for it a token with `repo` can use (`GET /user/issue-fields` needs
//! `read:user`), so it is read on a long interval, when the user refreshes, and at once when an
//! issue arrives with something the stored definitions do not hold.

use crate::db::Writer;
use crate::github::Github;
use crate::model::RepoRef;
use crate::replica;

use super::{Read, SyncError};

/// Reads the definitions of `repos`. A repository that is no longer in `repos` loses its own;
/// only the repositories whose definitions changed come back.
pub(crate) async fn read(
    github: &dyn Github,
    cache: &Writer,
    repos: &[RepoRef],
) -> Result<Read, SyncError> {
    let answer = github.list_planning(repos.to_vec()).await?;
    let chosen = repos.iter().map(RepoRef::full_name).collect();
    let changed = replica::planning::apply(cache, chosen, answer.value)?;
    Ok(Read {
        changed,
        usage: answer.usage,
    })
}
