//! Deleting an issue through the facade, with `FakeGithub` and a fake clock: it leaves the lists
//! at once, GitHub's confirmation takes it out of the cache for good, and a refusal brings it
//! back with GitHub's reason.

use crate::github::GithubError;
use crate::github::fake::scenario::{comment, issue, links, repo};
use crate::model::ItemWrite;
use crate::send::tests::{START, World, open, queue_len};
use crate::send::{Action, ActionError};
use crate::{Attention, Changed, Entity, Sources};

/// kuxyy/pard with issues 1 and 2; issue 1 has the comment `IC_1`. Everything was read once.
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let github = std::sync::Arc::new(crate::github::FakeGithub::signed_in("octo"));
    let clock = std::sync::Arc::new(crate::clock::FakeClock::at(START));
    github.set_clock(clock.clone());
    github.put_repo(repo());
    github.put_issue(issue(1, 0));
    github.put_issue(issue(2, 0));
    github.put_comment(comment(1, 1, 1));
    let engine = open(&dir, &github, &clock);
    engine
        .set_sources(Sources {
            repos: vec![repo()],
        })
        .await
        .unwrap();
    let first = engine.advance(Attention::Focused).await;
    assert_eq!(first.failed, []);
    World {
        dir,
        github,
        clock,
        engine,
    }
}

fn delete(w: &World, id: &str) -> Result<Changed, ActionError> {
    w.engine.execute(Action::DeleteIssue {
        issue_id: id.to_string(),
    })
}

/// The ids of the issues the UI shows. `fetch` of `id` agrees with the snapshot.
fn shown_ids(w: &World, id: &str) -> Vec<String> {
    let listed: Vec<String> = w
        .engine
        .snapshot()
        .unwrap()
        .issues
        .into_iter()
        .map(|i| i.node_id)
        .collect();
    let fetched = w
        .engine
        .fetch(Entity::Issues, &[id.to_string()])
        .unwrap()
        .issues;
    assert_eq!(fetched.is_empty(), !listed.iter().any(|i| i == id));
    listed
}

fn deletes(w: &World) -> usize {
    w.github
        .calls()
        .iter()
        .filter(|c| **c == "delete_issue")
        .count()
}

#[tokio::test]
async fn a_deleted_issue_leaves_at_once_and_the_cache_for_good() {
    let w = world().await;
    assert!(
        w.engine
            .snapshot()
            .unwrap()
            .comments
            .iter()
            .any(|c| c.node_id == "IC_1")
    );

    let changed = delete(&w, "I_1").unwrap();

    assert_eq!(changed.issues, ["I_1"]);
    assert_eq!(shown_ids(&w, "I_1"), ["I_2"], "gone before GitHub answers");
    assert_eq!(deletes(&w), 0, "no network yet");

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(deletes(&w), 1);
    assert!(sent.changed.issues.contains(&"I_1".to_string()));
    assert_eq!(queue_len(&w.engine), 0);
    assert!(w.github.issue_by_id("I_1").is_none());
    assert_eq!(shown_ids(&w, "I_1"), ["I_2"], "out of the cache");
    assert!(
        !w.engine
            .snapshot()
            .unwrap()
            .comments
            .iter()
            .any(|c| c.node_id == "IC_1"),
        "its comments leave with it"
    );

    w.clock.advance(60_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(shown_ids(&w, "I_1"), ["I_2"], "no read brings it back");
    assert_eq!(deletes(&w), 1, "sent once");
}

#[tokio::test]
async fn a_refused_delete_brings_the_issue_back_with_the_reason() {
    let w = world().await;
    let reason = "octo does not have the correct permissions to execute `DeleteIssue`";
    w.github
        .fail_next_writes(vec![GithubError::Unexpected(reason.into())]);

    delete(&w, "I_1").unwrap();
    assert_eq!(shown_ids(&w, "I_1"), ["I_2"]);
    let sent = w.engine.advance(Attention::Focused).await;

    assert!(sent.changed.issues.contains(&"I_1".to_string()));
    assert_eq!(shown_ids(&w, "I_1"), ["I_1", "I_2"], "back in the list");
    let back = w
        .engine
        .fetch(Entity::Issues, &["I_1".to_string()])
        .unwrap()
        .issues
        .remove(0);
    match back.write {
        Some(ItemWrite::Rejected { reason: shown }) => assert!(shown.contains(reason), "{shown}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
    assert!(w.github.issue_by_id("I_1").is_some());
}

/// A delete whose answer was lost is sent again; GitHub's `NotFound` then says it was done.
#[tokio::test]
async fn a_delete_github_already_did_is_confirmed() {
    let w = world().await;
    w.github.lose_next_answers(1);

    delete(&w, "I_1").unwrap();
    w.engine.advance(Attention::Focused).await;
    assert!(w.github.issue_by_id("I_1").is_none(), "GitHub did it");
    assert_eq!(queue_len(&w.engine), 1, "still waiting for an answer");
    assert_eq!(shown_ids(&w, "I_1"), ["I_2"]);

    w.clock.advance(60_000);
    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(deletes(&w), 2);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(shown_ids(&w, "I_1"), ["I_2"]);
}

#[tokio::test]
async fn a_delete_queued_twice_is_sent_once() {
    let w = world().await;

    delete(&w, "I_1").unwrap();
    assert!(delete(&w, "I_1").unwrap().is_empty());
    assert_eq!(queue_len(&w.engine), 1);
}

#[tokio::test]
async fn only_an_issue_github_has_can_be_deleted() {
    let w = world().await;

    assert!(matches!(
        delete(&w, "new-1"),
        Err(ActionError::NotCreatedYet(_))
    ));
    assert!(matches!(
        delete(&w, "I_9"),
        Err(ActionError::UnknownIssue(_))
    ));
    assert_eq!(queue_len(&w.engine), 0);
}

fn links_of(w: &World, id: &str) -> (Vec<String>, Vec<String>) {
    let issue = w
        .engine
        .fetch(Entity::Issues, &[id.to_string()])
        .unwrap()
        .issues
        .remove(0);
    (issue.sub_issues, issue.blocked_by)
}

/// The issues linked to a deleted one stop listing it at once and for good, and list it again
/// when GitHub refuses.
#[tokio::test]
async fn the_issues_linked_to_a_deleted_one_stop_listing_it() {
    let w = world().await;
    w.github.put_issue(issue(3, 0));
    // 2 is the parent of 1; 3 is blocked by 1.
    w.github.put_links(&repo(), links(2, &[1], &[]));
    w.github.put_links(&repo(), links(3, &[], &[1]));
    w.clock.advance(3_600_000);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(links_of(&w, "I_2"), (vec!["I_1".to_string()], vec![]));
    assert_eq!(links_of(&w, "I_3"), (vec![], vec!["I_1".to_string()]));

    // Refused: back in the links.
    w.github
        .fail_next_writes(vec![GithubError::Unexpected("no admin".into())]);
    let changed = delete(&w, "I_1").unwrap();
    assert_eq!(changed.links, ["I_2", "I_3"]);
    assert_eq!(links_of(&w, "I_2"), (vec![], vec![]), "gone at once");
    assert_eq!(links_of(&w, "I_3"), (vec![], vec![]));
    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.changed.links, ["I_2", "I_3"]);
    assert_eq!(links_of(&w, "I_2"), (vec!["I_1".to_string()], vec![]));

    // Confirmed: out of the links for good, and the linked issues are told.
    delete(&w, "I_1").unwrap();
    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(sent.changed.links, ["I_2", "I_3"]);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(links_of(&w, "I_2"), (vec![], vec![]));
    assert_eq!(links_of(&w, "I_3"), (vec![], vec![]));
}
