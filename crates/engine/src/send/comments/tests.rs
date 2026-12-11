//! Comment writes through the facade, with `FakeGithub` and a fake clock: post, edit and
//! delete, optimistic (ADR-0005), and a post whose answer was lost looked up before it is sent
//! again (owner decision of 2026-12-11, api-proof.md › Issue writes).

use std::sync::Arc;

use super::{FIRST_LOOKUP_MS, SECOND_LOOKUP_MS};
use crate::clock::{Clock, FakeClock, Timestamp};
use crate::github::fake::scenario::{comment, issue, repo};
use crate::github::{FakeGithub, GithubError, MUTATION_POINTS, Usage};
use crate::model::{Comment, CommentWrite};
use crate::send::{Action, ActionError};
use crate::{Attention, Changed, Config, Deps, Engine, Entity, Sources};

/// 2026-12-09 10:00 UTC: the scenario's issues and comments are from earlier that day.
const START: Timestamp = Timestamp(1_796_774_400_000 + 10 * 3_600_000);

struct World {
    dir: tempfile::TempDir,
    github: Arc<FakeGithub>,
    clock: Arc<FakeClock>,
    engine: Engine,
}

/// kuxyy/pard with issues 1 and 2. Issue 1 has `IC_1` by the viewer `octo` and `IC_2` by
/// someone else. Everything was read once, and the engine knows the viewer.
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    github.put_repo(repo());
    github.put_issue(issue(1, 0));
    github.put_issue(issue(2, 0));
    github.put_comment(comment(1, 1, 1));
    let mut other = comment(2, 1, 2);
    other.author_login = "someone".into();
    github.put_comment(other);
    let engine = open(&dir, &github, &clock);
    engine
        .set_sources(Sources {
            repos: vec![repo()],
            projects: vec![],
        })
        .await
        .unwrap();
    let first = engine.advance(Attention::Focused).await;
    assert_eq!(first.failed, []);
    assert_eq!(engine.viewer().await.unwrap(), "octo");
    World {
        dir,
        github,
        clock,
        engine,
    }
}

fn open(dir: &tempfile::TempDir, github: &Arc<FakeGithub>, clock: &Arc<FakeClock>) -> Engine {
    Engine::open(
        Config {
            data_dir: dir.path().to_path_buf(),
        },
        Deps {
            github: github.clone(),
            clock: clock.clone(),
        },
    )
    .unwrap()
}

fn post(engine: &Engine, local: &str, body: &str) -> Changed {
    engine
        .execute(Action::PostComment {
            issue_id: "I_1".into(),
            local_id: format!("pending:{local}"),
            body: body.into(),
        })
        .unwrap()
}

/// Issue 1's comments as the UI sees them, `(id, body)`, with where each write stands.
/// `(id, body)` of each comment shown, and `(id, write)` of each write not settled.
type Shown = (Vec<(String, String)>, Vec<(String, CommentWrite)>);

fn shown(engine: &Engine) -> Shown {
    let snapshot = engine.snapshot().unwrap();
    let comments = snapshot
        .comments
        .iter()
        .filter(|c| c.issue_number == 1)
        .map(|c| (c.node_id.clone(), c.body.clone()))
        .collect();
    (comments, snapshot.comment_writes.into_iter().collect())
}

fn ids(shown: &[(String, String)]) -> Vec<&str> {
    shown.iter().map(|(id, _)| id.as_str()).collect()
}

fn count(github: &FakeGithub, call: &str) -> usize {
    github.calls().iter().filter(|c| **c == call).count()
}

fn queue_len(engine: &Engine) -> i64 {
    engine
        .storage
        .state
        .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
        .unwrap()
}

fn on_github(github: &FakeGithub) -> Vec<String> {
    github
        .comments_on(&repo(), 1)
        .into_iter()
        .map(|c| c.body)
        .collect()
}

/// ADR-0005 point 1: the comment shows at once, at the end of the list, with the viewer as
/// author and a pending mark, before GitHub is called; the box's draft is cleared with it.
#[tokio::test]
async fn a_post_shows_at_once_at_the_end_with_the_viewer_and_clears_the_draft() {
    let w = world().await;
    w.engine
        .set_comment_draft("I_1", "Looks good".into())
        .unwrap();
    let calls = w.github.calls().len();

    let changed = post(&w.engine, "a", "Looks good");

    assert_eq!(changed.comments, ["pending:a"]);
    assert_eq!(
        w.github.calls().len(),
        calls,
        "execute never touches the network"
    );
    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2", "pending:a"]);
    assert_eq!(writes, [("pending:a".into(), CommentWrite::Pending)]);
    let mine = w.engine.snapshot().unwrap().comments;
    let mine = mine.iter().find(|c| c.node_id == "pending:a").unwrap();
    assert_eq!(mine.author_login, "octo");
    assert_eq!(
        mine.author_avatar_url, "https://avatars.githubusercontent.com/u/2",
        "the avatar GitHub gave the viewer on another comment"
    );
    assert_eq!(w.engine.comment_draft("I_1").unwrap(), "");
    let fetched = w
        .engine
        .fetch(Entity::Comments, &["pending:a".into()])
        .unwrap();
    assert_eq!(fetched.comments.len(), 1);
    assert_eq!(fetched.comment_writes["pending:a"], CommentWrite::Pending);
}

/// ADR-0005 points 3 and 6, ADR-0015: GitHub's answer replaces the pending comment in place;
/// the next comments read brings it with the same `updated_at` and no event, and nothing reads
/// it on its own.
#[tokio::test]
async fn a_confirmed_post_replaces_the_pending_one_and_is_never_read_again() {
    let w = world().await;
    post(&w.engine, "a", "Looks good");
    let calls = w.github.calls().len();

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(&w.github.calls()[calls..], ["add_comment"]);
    assert_eq!(sent.spent, Usage::graphql(MUTATION_POINTS));
    assert_eq!(sent.changed.comments, ["pending:a", "IC_9001"]);
    assert_eq!(queue_len(&w.engine), 0);
    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2", "IC_9001"]);
    assert_eq!(writes, []);
    let posted: Comment = w
        .engine
        .fetch(Entity::Comments, &["IC_9001".into()])
        .unwrap()
        .comments
        .remove(0);
    assert_eq!(posted.created_at, START.to_iso(), "GitHub's dates");
    assert_eq!(posted.database_id, 9_001);
    let gone = w
        .engine
        .fetch(Entity::Comments, &["pending:a".into()])
        .unwrap();
    assert!(gone.comments.is_empty(), "the UI drops the pending id");

    // The regular reads come: the comment is read with its list, unchanged, and says nothing.
    w.clock.advance(30_000);
    let read = w.engine.advance(Attention::Focused).await;
    assert_eq!(read.failed, []);
    assert!(read.changed.comments.is_empty(), "{:?}", read.changed);
    assert_eq!(count(&w.github, "list_comments_of_issue"), 0);
    assert_eq!(count(&w.github, "add_comment"), 1);
}

/// ADR-0005 point 4: GitHub refuses; the comment leaves the list, its text goes back to the
/// box before what was typed since, and the reason is shown.
#[tokio::test]
async fn a_refused_post_leaves_the_list_and_its_text_goes_back_to_the_box() {
    let w = world().await;
    post(&w.engine, "a", "Looks good");
    w.engine
        .set_comment_draft("I_1", "Typed since".into())
        .unwrap();
    w.github.fail_next_writes(vec![GithubError::Unexpected(
        "Unable to create comment because issue is locked.".into(),
    )]);

    let sent = w.engine.advance(Attention::Focused).await;

    assert!(sent.changed.comments.contains(&"pending:a".to_string()));
    let (_, writes) = shown(&w.engine);
    assert_eq!(
        writes,
        [(
            "pending:a".into(),
            CommentWrite::Rejected {
                reason: "Unable to create comment because issue is locked.".into()
            }
        )]
    );
    assert_eq!(
        w.engine.comment_draft("I_1").unwrap(),
        "Looks good\n\nTyped since"
    );
    assert!(on_github(&w.github).iter().all(|b| b != "Looks good"));

    // The next post on the issue takes the refusal's place.
    post(&w.engine, "b", "Looks good\n\nTyped since");
    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2", "pending:b"]);
    assert_eq!(writes, [("pending:b".into(), CommentWrite::Pending)]);
}

/// A network failure before the post left: retried with backoff, and posted once.
#[tokio::test]
async fn a_post_that_cannot_reach_github_is_sent_again_later() {
    let w = world().await;
    post(&w.engine, "a", "Looks good");
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);

    let failed = w.engine.advance(Attention::Focused).await;

    assert_eq!(failed.failed.len(), 1);
    let (_, writes) = shown(&w.engine);
    assert!(matches!(writes[0].1, CommentWrite::Retrying { .. }));
    w.clock.advance(2_000);
    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(
        on_github(&w.github),
        ["Comment 1", "Comment 2", "Looks good"]
    );
    assert_eq!(queue_len(&w.engine), 0);
}

/// Owner decision of 2026-12-11: a post whose answer never came is `unknown`, never sent again
/// blindly. About 5 s later it is looked up on GitHub by exact text and found: confirmed with
/// what GitHub has. A post queued after it waits meanwhile, so the order holds.
#[tokio::test]
async fn a_post_whose_answer_was_lost_is_found_on_github_and_not_sent_again() {
    let w = world().await;
    post(&w.engine, "a", "Looks good");
    post(&w.engine, "b", "And one more thing");
    w.github.lose_next_answers(1);

    let lost = w.engine.advance(Attention::Focused).await;

    assert_eq!(
        on_github(&w.github),
        ["Comment 1", "Comment 2", "Looks good"]
    );
    assert_eq!(count(&w.github, "add_comment"), 1, "the second post waits");
    assert_eq!(lost.next_wake, Timestamp(START.0 + FIRST_LOOKUP_MS));
    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2", "pending:a", "pending:b"]);
    assert_eq!(
        writes,
        [
            ("pending:a".into(), CommentWrite::Unconfirmed),
            ("pending:b".into(), CommentWrite::Pending),
        ]
    );
    w.clock.advance(FIRST_LOOKUP_MS - 1);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        count(&w.github, "list_comments_of_issue"),
        0,
        "not before 5 s"
    );

    w.clock.advance(1);
    let found = w.engine.advance(Attention::Focused).await;

    assert_eq!(found.failed, []);
    assert_eq!(count(&w.github, "list_comments_of_issue"), 1);
    assert_eq!(count(&w.github, "add_comment"), 2, "only the second post");
    assert_eq!(
        on_github(&w.github),
        ["Comment 1", "Comment 2", "Looks good", "And one more thing"]
    );
    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2", "IC_9001", "IC_9002"]);
    assert_eq!(writes, []);
    assert_eq!(queue_len(&w.engine), 0);
}

/// The lookup looks in the cache first: a comments read that brought the lost post settles it
/// with no call.
#[tokio::test]
async fn a_lost_post_a_read_already_brought_is_found_in_the_cache() {
    let w = world().await;
    // The comments read is due right after the send, in the same `advance`.
    w.clock.advance(30_000);
    post(&w.engine, "a", "Looks good");
    w.github.lose_next_answers(1);
    w.engine.advance(Attention::Focused).await;

    w.clock.advance(FIRST_LOOKUP_MS);
    let found = w.engine.advance(Attention::Focused).await;

    assert_eq!(found.failed, []);
    assert_eq!(count(&w.github, "list_comments_of_issue"), 0);
    assert_eq!(count(&w.github, "add_comment"), 1);
    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2", "IC_9001"]);
    assert_eq!(writes, []);
}

/// A comments read that brings the lost post settles it at once, by the lookup's rule, so the
/// comment never shows twice (the pending one and GitHub's). The post queued after it still waits
/// for it, then goes at the next `advance`, which is due at once.
#[tokio::test]
async fn a_comments_read_that_brings_a_lost_post_settles_it_at_once() {
    let w = world().await;
    // The comments read is due right after the send, in the same `advance`.
    w.clock.advance(30_000);
    post(&w.engine, "a", "Looks good");
    post(&w.engine, "b", "And one more thing");
    w.github.lose_next_answers(1);

    let read = w.engine.advance(Attention::Focused).await;

    assert_eq!(read.failed.len(), 1, "the lost answer is reported");
    assert_eq!(count(&w.github, "add_comment"), 1, "the second post waited");
    assert_eq!(count(&w.github, "list_comments_of_issue"), 0);
    assert!(read.changed.comments.contains(&"pending:a".to_string()));
    assert!(read.changed.comments.contains(&"IC_9001".to_string()));
    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2", "IC_9001", "pending:b"]);
    assert_eq!(writes, [("pending:b".into(), CommentWrite::Pending)]);
    assert_eq!(
        read.next_wake,
        w.clock.now(),
        "the post behind it goes at once"
    );

    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(count(&w.github, "add_comment"), 2);
    assert_eq!(
        on_github(&w.github),
        ["Comment 1", "Comment 2", "Looks good", "And one more thing"]
    );
    assert_eq!(queue_len(&w.engine), 0);
}

/// Only the viewer's comment with the identical body settles a lost post: someone else's copy
/// of the text does not.
#[tokio::test]
async fn a_read_of_someone_elses_identical_comment_does_not_settle_a_lost_post() {
    let w = world().await;
    w.clock.advance(30_000);
    post(&w.engine, "a", "Looks good");
    w.github
        .fail_next_writes(vec![GithubError::NoAnswer("timed out".into())]);
    let mut copy = comment(50, 1, 0);
    copy.author_login = "someone".into();
    copy.body = "Looks good".into();
    copy.created_at = w.clock.now().to_iso();
    copy.updated_at = w.clock.now().to_iso();
    w.github.put_comment(copy);

    w.engine.advance(Attention::Focused).await;

    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2", "IC_50", "pending:a"]);
    assert_eq!(writes, [("pending:a".into(), CommentWrite::Unconfirmed)]);
}

/// Not found at about 5 s nor at about 30 s: the post never reached GitHub, so it is sent
/// again, once, and lands once.
#[tokio::test]
async fn a_lost_post_not_found_twice_is_sent_again_once() {
    let w = world().await;
    post(&w.engine, "a", "Looks good");
    w.github
        .fail_next_writes(vec![GithubError::NoAnswer("timed out".into())]);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(on_github(&w.github), ["Comment 1", "Comment 2"]);

    w.clock.advance(FIRST_LOOKUP_MS);
    let first = w.engine.advance(Attention::Focused).await;
    assert_eq!(count(&w.github, "list_comments_of_issue"), 1);
    assert!(first.next_wake <= Timestamp(START.0 + SECOND_LOOKUP_MS));
    let (_, writes) = shown(&w.engine);
    assert_eq!(writes, [("pending:a".into(), CommentWrite::Unconfirmed)]);
    w.clock.advance(SECOND_LOOKUP_MS - FIRST_LOOKUP_MS - 1);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(
        count(&w.github, "list_comments_of_issue"),
        1,
        "not before 30 s"
    );
    assert_eq!(count(&w.github, "add_comment"), 1);

    w.clock.advance(1);
    let resent = w.engine.advance(Attention::Focused).await;

    assert_eq!(resent.failed, []);
    assert_eq!(count(&w.github, "list_comments_of_issue"), 2);
    assert_eq!(count(&w.github, "add_comment"), 2, "sent once more");
    assert_eq!(
        on_github(&w.github),
        ["Comment 1", "Comment 2", "Looks good"]
    );
    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2", "IC_9001"]);
    assert_eq!(writes, []);
}

/// A crash while a post was being sent leaves it `sending`; on the next start it is looked up,
/// not sent again.
#[tokio::test]
async fn a_post_cut_by_a_crash_is_looked_up_on_the_next_start() {
    let mut w = world().await;
    post(&w.engine, "a", "Looks good");
    // What a crash during the call leaves: the entry `sending`, its send time kept, and the
    // comment on GitHub.
    w.engine
        .storage
        .state
        .call(move |c| {
            let payload: String =
                c.query_row("SELECT payload FROM write_queue", [], |r| r.get(0))?;
            let mut payload: serde_json::Value = serde_json::from_str(&payload).unwrap();
            payload["PostComment"]["sent_at"] = serde_json::json!(START.0);
            c.execute(
                "UPDATE write_queue SET state = 'sending', payload = ?1",
                [payload.to_string()],
            )
        })
        .unwrap();
    let mut posted = comment(77, 1, 0);
    posted.body = "Looks good".into();
    posted.created_at = START.to_iso();
    posted.updated_at = START.to_iso();
    w.github.put_comment(posted);
    w.engine = open(&w.dir, &w.github, &w.clock);

    w.clock.advance(1_000);
    let settled = w.engine.advance(Attention::Focused).await;

    assert_eq!(settled.failed, []);
    assert_eq!(count(&w.github, "add_comment"), 0);
    let (comments, writes) = shown(&w.engine);
    assert!(ids(&comments).contains(&"IC_77"));
    assert!(!ids(&comments).contains(&"pending:a"));
    assert_eq!(writes, []);
}

#[tokio::test]
async fn an_edit_shows_at_once_and_githubs_answer_lands_in_the_cache() {
    let w = world().await;
    let changed = w
        .engine
        .execute(Action::EditComment {
            comment_id: "IC_1".into(),
            body: "Comment 1, edited".into(),
        })
        .unwrap();
    assert_eq!(changed.comments, ["IC_1"]);
    let (comments, writes) = shown(&w.engine);
    assert_eq!(comments[0], ("IC_1".into(), "Comment 1, edited".into()));
    assert_eq!(writes, [("IC_1".into(), CommentWrite::Pending)]);

    w.clock.advance(1_000);
    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(count(&w.github, "update_comment"), 1);
    let (comments, writes) = shown(&w.engine);
    assert_eq!(comments[0], ("IC_1".into(), "Comment 1, edited".into()));
    assert_eq!(writes, []);
    let edited = w
        .engine
        .fetch(Entity::Comments, &["IC_1".into()])
        .unwrap()
        .comments
        .remove(0);
    assert_eq!(edited.updated_at, Timestamp(START.0 + 1_000).to_iso());

    w.clock.advance(30_000);
    let read = w.engine.advance(Attention::Focused).await;
    assert!(read.changed.comments.is_empty(), "the same date: no event");
}

/// architecture.md › Conflicts: a comment edited on GitHub since it was shown wins, and the UI
/// learns why its edit did not go.
#[tokio::test]
async fn an_edit_of_a_comment_changed_on_github_first_is_refused() {
    let w = world().await;
    w.engine
        .execute(Action::EditComment {
            comment_id: "IC_1".into(),
            body: "Mine".into(),
        })
        .unwrap();
    let mut theirs = comment(1, 1, 1);
    theirs.body = "Edited on GitHub".into();
    theirs.updated_at = START.to_iso();
    w.github.put_comment(theirs);
    // A secondary limit holds the edit for a minute; the comments read sees GitHub's edit
    // meanwhile.
    w.github.fail_next_writes(vec![GithubError::RateLimited {
        retry_after_secs: Some(60),
        reset_at: None,
    }]);
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(30_000);
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(30_000);

    w.engine.advance(Attention::Focused).await;

    assert_eq!(count(&w.github, "update_comment"), 1, "only the failed try");
    let (comments, writes) = shown(&w.engine);
    assert_eq!(comments[0], ("IC_1".into(), "Edited on GitHub".into()));
    assert_eq!(
        writes,
        [(
            "IC_1".into(),
            CommentWrite::Rejected {
                reason: "The comment was edited on GitHub first".into()
            }
        )]
    );
}

#[tokio::test]
async fn a_delete_hides_the_comment_at_once_and_a_refusal_shows_it_again() {
    let w = world().await;
    let delete = || {
        w.engine
            .execute(Action::DeleteComment {
                comment_id: "IC_1".into(),
            })
            .unwrap()
    };
    assert_eq!(delete().comments, ["IC_1"]);
    assert_eq!(ids(&shown(&w.engine).0), ["IC_2"]);
    w.github.fail_next_writes(vec![GithubError::Unexpected(
        "Resource not accessible by integration".into(),
    )]);

    w.engine.advance(Attention::Focused).await;

    let (comments, writes) = shown(&w.engine);
    assert_eq!(ids(&comments), ["IC_1", "IC_2"]);
    assert_eq!(
        writes,
        [(
            "IC_1".into(),
            CommentWrite::Rejected {
                reason: "Resource not accessible by integration".into()
            }
        )]
    );

    // Deleted again, it goes: the cache drops it and GitHub has it no more.
    delete();
    w.clock.advance(1_000);
    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(sent.changed.comments, ["IC_1"]);
    assert_eq!(ids(&shown(&w.engine).0), ["IC_2"]);
    assert_eq!(shown(&w.engine).1, []);
    assert_eq!(on_github(&w.github), ["Comment 2"]);
    assert_eq!(queue_len(&w.engine), 0);
}

/// A delete is safe to send twice: GitHub's `NotFound` means it was done already.
#[tokio::test]
async fn a_delete_of_a_comment_already_gone_is_confirmed() {
    let w = world().await;
    w.engine
        .execute(Action::DeleteComment {
            comment_id: "IC_1".into(),
        })
        .unwrap();
    w.github.remove_comment(&repo(), "IC_1");

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(ids(&shown(&w.engine).0), ["IC_2"]);
    assert_eq!(queue_len(&w.engine), 0);
}

#[tokio::test]
async fn only_the_viewers_comments_change_and_a_comment_needs_text() {
    let w = world().await;
    let error = |action| w.engine.execute(action).unwrap_err();
    assert!(matches!(
        error(Action::EditComment {
            comment_id: "IC_2".into(),
            body: "Not mine".into()
        }),
        ActionError::NotYourComment
    ));
    assert!(matches!(
        error(Action::DeleteComment {
            comment_id: "IC_2".into()
        }),
        ActionError::NotYourComment
    ));
    assert!(matches!(
        error(Action::PostComment {
            issue_id: "I_1".into(),
            local_id: "pending:a".into(),
            body: " \n ".into()
        }),
        ActionError::EmptyComment
    ));
    assert!(matches!(
        error(Action::PostComment {
            issue_id: "I_1".into(),
            local_id: "IC_5".into(),
            body: "Hi".into()
        }),
        ActionError::BadLocalId(_)
    ));
    assert!(matches!(
        error(Action::EditComment {
            comment_id: "pending:a".into(),
            body: "Too soon".into()
        }),
        ActionError::UnknownComment(_)
    ));
    // The same text again changes nothing.
    let same = w
        .engine
        .execute(Action::EditComment {
            comment_id: "IC_1".into(),
            body: "Comment 1".into(),
        })
        .unwrap();
    assert!(same.is_empty());
    assert_eq!(queue_len(&w.engine), 0);
}

#[tokio::test]
async fn writing_a_comment_needs_to_know_who_the_viewer_is() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    github.set_clock(clock.clone());
    let engine = open(&dir, &github, &clock);
    let refused = engine.execute(Action::PostComment {
        issue_id: "I_1".into(),
        local_id: "pending:a".into(),
        body: "Hi".into(),
    });
    assert!(matches!(refused, Err(ActionError::ViewerUnknown)));

    assert_eq!(engine.viewer().await.unwrap(), "octo");
    assert_eq!(engine.viewer().await.unwrap(), "octo");
    assert_eq!(count(&github, "viewer"), 1, "asked once, then kept");
}
