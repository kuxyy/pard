//! Choosing the repository when the sync is turned on: the only place pard creates one.

use super::{DATA_REPO, ProjectSyncError};
use crate::github::{Github, GithubError, RepoAccess, Usage};
use crate::model::RepoRef;

/// A private repository the user chose. Refused when it is public, when the user cannot write to
/// it, or when it does not exist.
pub(crate) async fn resolve_existing(
    github: &dyn Github,
    repo: RepoRef,
    spent: &mut Usage,
) -> Result<RepoRef, ProjectSyncError> {
    match github.repository_access(repo.clone()).await {
        Ok(access) => {
            *spent = spent.plus(access.usage);
            usable(access.value, &repo)
        }
        Err(GithubError::NotFound(_)) => {
            // GitHub counts the `404` too.
            *spent = spent.plus(Usage::rest(1));
            Err(ProjectSyncError::NotFound(repo.full_name()))
        }
        Err(error) => Err(ProjectSyncError::Github(error)),
    }
}

/// `pard-data` under `login`: the one that is there when it is private, otherwise a new private
/// one with a README.
pub(crate) async fn resolve_create(
    github: &dyn Github,
    login: &str,
    spent: &mut Usage,
) -> Result<RepoRef, ProjectSyncError> {
    let repo = RepoRef::new(login, DATA_REPO);
    match resolve_existing(github, repo.clone(), spent).await {
        Err(ProjectSyncError::NotFound(_)) => {}
        found => return found,
    }
    match github
        .create_private_repository(DATA_REPO.to_string())
        .await
    {
        Ok(created) => {
            *spent = spent.plus(created.usage);
            Ok(created.value)
        }
        // The answer was lost, and the repository may have been made all the same.
        Err(GithubError::NoAnswer(_)) => resolve_existing(github, repo, spent).await,
        Err(error) => Err(ProjectSyncError::Github(error)),
    }
}

fn usable(access: RepoAccess, asked: &RepoRef) -> Result<RepoRef, ProjectSyncError> {
    if !access.private {
        return Err(ProjectSyncError::Public(asked.full_name()));
    }
    if !access.can_write {
        return Err(ProjectSyncError::NotWritable(asked.full_name()));
    }
    Ok(access.repo)
}
