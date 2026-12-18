//! The overlay for comments (ADR-0008 decision 2), like the one for issues: the comments
//! shown are the cached ones with the write queue's comment entries applied in order. A post not
//! confirmed yet shows as a comment under the id the UI gave it, at the end of its issue's list;
//! an edit shows its body; a delete hides the comment. Nothing optimistic is in the cache, so a
//! refusal only takes an entry out of the overlay.

use std::collections::BTreeMap;

use super::write_queue::{Entry, EntryState};
use crate::model::{Comment, CommentWrite};
use crate::send::Mutation;

/// Applies the comment entries to `comments` (sorted by issue, oldest first, as
/// `read_comments` gives them) and returns where each written comment stands, by id. With
/// `only`, a pending post is added only if its id is in it.
///
/// A refused post stays in the list with `Rejected`, so the UI can say why under the comment box
/// and drop it from the list; its text is in the draft already.
pub(crate) fn apply(
    comments: &mut Vec<Comment>,
    parsed: &[(Entry, Mutation)],
    only: Option<&[String]>,
) -> BTreeMap<String, CommentWrite> {
    let mut writes: BTreeMap<String, CommentWrite> = BTreeMap::new();
    let mut deleted: Vec<String> = Vec::new();
    for (entry, mutation) in parsed {
        let Some(id) = mutation.comment_id() else {
            continue;
        };
        let rejected = entry.state == EntryState::Rejected;
        let write = match (&entry.state, &entry.error) {
            (EntryState::Rejected, error) => CommentWrite::Rejected {
                reason: error.clone().unwrap_or_default(),
            },
            (EntryState::Unknown, _) => CommentWrite::Unconfirmed,
            (_, Some(error)) => CommentWrite::Retrying {
                error: error.clone(),
            },
            (_, None) => CommentWrite::Pending,
        };
        match mutation {
            Mutation::PostComment(post) => {
                if only.is_some_and(|only| !only.contains(&post.local_id)) {
                    continue;
                }
                comments.push(Comment {
                    node_id: post.local_id.clone(),
                    database_id: 0,
                    repo: post.repo.clone(),
                    issue_number: post.issue_number,
                    author_login: post.author_login.clone(),
                    author_avatar_url: post.author_avatar_url.clone(),
                    body: post.body.clone(),
                    created_at: post.queued_at.to_iso(),
                    updated_at: post.queued_at.to_iso(),
                });
            }
            Mutation::EditComment(edit) if !rejected => {
                if let Some(comment) = comments.iter_mut().find(|c| c.node_id == edit.comment_id) {
                    comment.body.clone_from(&edit.body);
                }
            }
            Mutation::DeleteComment(_) if !rejected => deleted.push(id.to_string()),
            _ => {}
        }
        // The oldest unsettled entry holds the comment, so its state is the one shown; with
        // none, the last refusal.
        let held = writes
            .get(id)
            .is_some_and(|w| !matches!(w, CommentWrite::Rejected { .. }));
        if !held {
            writes.insert(id.to_string(), write);
        }
    }
    comments.retain(|c| !deleted.contains(&c.node_id));
    for id in &deleted {
        writes.remove(id);
    }
    // Posts were added at the end: a stable sort by issue puts each after its issue's
    // comments, in the order they were written.
    comments.sort_by(|a, b| (&a.repo, a.issue_number).cmp(&(&b.repo, b.issue_number)));
    writes.retain(|id, _| comments.iter().any(|c| &c.node_id == id));
    writes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Timestamp;
    use crate::model::RepoRef;
    use crate::replica::write_queue::MutationId;
    use crate::send::comments::{Delete, Edit, Post};

    fn comment(id: &str, issue: u64, body: &str) -> Comment {
        Comment {
            node_id: id.into(),
            database_id: 1,
            repo: RepoRef::new("kuxyy", "pard"),
            issue_number: issue,
            author_login: "kuxyy".into(),
            author_avatar_url: String::new(),
            body: body.into(),
            created_at: "2026-12-11T09:00:00Z".into(),
            updated_at: "2026-12-11T09:00:00Z".into(),
        }
    }

    fn entry(id: i64, state: EntryState, error: Option<&str>) -> Entry {
        Entry {
            id: MutationId(id),
            state,
            payload: String::new(),
            attempts: 0,
            error: error.map(str::to_string),
        }
    }

    fn post(local_id: &str, issue: u64, body: &str) -> Mutation {
        Mutation::PostComment(Post {
            local_id: local_id.into(),
            issue_id: format!("I_{issue}"),
            repo: RepoRef::new("kuxyy", "pard"),
            issue_number: issue,
            body: body.into(),
            author_login: "kuxyy".into(),
            author_avatar_url: String::new(),
            queued_at: Timestamp(1_765_447_200_000),
            sent_at: None,
            lookups: 0,
        })
    }

    #[test]
    fn a_post_shows_at_the_end_of_its_issue_and_says_where_it_stands() {
        let mut comments = vec![comment("IC_1", 1, "First"), comment("IC_2", 2, "Other")];
        let parsed = vec![
            (
                entry(1, EntryState::Pending, None),
                post("pending:a", 1, "Mine"),
            ),
            (
                entry(2, EntryState::Unknown, Some("timed out")),
                post("pending:b", 1, "Lost"),
            ),
        ];
        let writes = apply(&mut comments, &parsed, None);
        let ids: Vec<&str> = comments.iter().map(|c| c.node_id.as_str()).collect();
        assert_eq!(ids, ["IC_1", "pending:a", "pending:b", "IC_2"]);
        assert_eq!(writes["pending:a"], CommentWrite::Pending);
        assert_eq!(writes["pending:b"], CommentWrite::Unconfirmed);
        assert_eq!(comments[1].author_login, "kuxyy");
    }

    #[test]
    fn an_edit_shows_its_body_a_delete_hides_and_a_refusal_shows_githubs() {
        let mut comments = vec![
            comment("IC_1", 1, "Before"),
            comment("IC_2", 1, "Gone"),
            comment("IC_3", 1, "Kept"),
        ];
        let edit = |id: &str, body: &str| {
            Mutation::EditComment(Edit {
                comment_id: id.into(),
                repo: RepoRef::new("kuxyy", "pard"),
                issue_number: 1,
                body: body.into(),
                base: "Before".into(),
                pr_id: None,
            })
        };
        let delete = |id: &str| {
            Mutation::DeleteComment(Delete {
                comment_id: id.into(),
                repo: RepoRef::new("kuxyy", "pard"),
                issue_number: 1,
                pr_id: None,
            })
        };
        let parsed = vec![
            (
                entry(1, EntryState::Pending, Some("offline")),
                edit("IC_1", "After"),
            ),
            (entry(2, EntryState::Pending, None), delete("IC_2")),
            (
                entry(3, EntryState::Rejected, Some("locked")),
                delete("IC_3"),
            ),
        ];
        let writes = apply(&mut comments, &parsed, None);
        let shown: Vec<(&str, &str)> = comments
            .iter()
            .map(|c| (c.node_id.as_str(), c.body.as_str()))
            .collect();
        assert_eq!(shown, [("IC_1", "After"), ("IC_3", "Kept")]);
        assert_eq!(
            writes["IC_1"],
            CommentWrite::Retrying {
                error: "offline".into()
            }
        );
        assert!(!writes.contains_key("IC_2"));
        assert_eq!(
            writes["IC_3"],
            CommentWrite::Rejected {
                reason: "locked".into()
            }
        );
    }

    #[test]
    fn a_fetch_of_some_comments_adds_only_the_posts_it_names() {
        let mut comments = Vec::new();
        let parsed = vec![
            (
                entry(1, EntryState::Pending, None),
                post("pending:a", 1, "A"),
            ),
            (
                entry(2, EntryState::Pending, None),
                post("pending:b", 1, "B"),
            ),
        ];
        let only = ["pending:b".to_string()];
        let writes = apply(&mut comments, &parsed, Some(&only));
        assert_eq!(comments.len(), 1);
        assert_eq!(writes.keys().collect::<Vec<_>>(), ["pending:b"]);
    }
}
