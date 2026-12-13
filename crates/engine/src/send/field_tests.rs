//! Label and assignee writes for one or many issues: optimistic overlay, delta add/remove
//! without losing other values, aliased batching, rollback, retry/rate limits, no confirmed
//! re-fetch, and repository options (ADR-0004, ADR-0005, ADR-0008).

use super::tests::{World, queue_len, world};
use super::{Action, ActionError, FIRST_BACKOFF_MS};
use crate::clock::{Clock, Timestamp};
use crate::github::fake::scenario::repo;
use crate::github::{GithubError, Usage};
use crate::model::{Assignee, Issue, ItemWrite, Label};
use crate::{Attention, Changed, Engine, Entity};

fn issue(engine: &Engine, id: &str) -> Option<Issue> {
    let from_snapshot = engine
        .snapshot()
        .unwrap()
        .issues
        .into_iter()
        .find(|i| i.node_id == id);
    let fetched = engine
        .fetch(Entity::Issues, &[id.to_string()])
        .unwrap()
        .issues;
    assert_eq!(
        fetched,
        from_snapshot.clone().into_iter().collect::<Vec<_>>()
    );
    from_snapshot
}

fn label_names(issue: &Issue) -> Vec<&str> {
    issue.labels.iter().map(|l| l.name.as_str()).collect()
}

fn assignee_logins(issue: &Issue) -> Vec<&str> {
    issue.assignees.iter().map(|a| a.login.as_str()).collect()
}

fn calls_since(w: &World, from: usize) -> Vec<&'static str> {
    w.github.calls()[from..]
        .iter()
        .copied()
        .filter(|c| !c.starts_with("list_") && !c.starts_with("probe_"))
        .collect()
}

fn change_labels(engine: &Engine, ids: &[&str], add: &[&str], remove: &[&str]) -> Changed {
    engine
        .execute(Action::ChangeIssueLabels {
            issue_ids: ids.iter().map(|s| (*s).to_string()).collect(),
            add: add.iter().map(|s| (*s).to_string()).collect(),
            remove: remove.iter().map(|s| (*s).to_string()).collect(),
        })
        .unwrap()
}

fn change_assignees(engine: &Engine, ids: &[&str], add: &[&str], remove: &[&str]) -> Changed {
    engine
        .execute(Action::ChangeIssueAssignees {
            issue_ids: ids.iter().map(|s| (*s).to_string()).collect(),
            add: add.iter().map(|s| (*s).to_string()).collect(),
            remove: remove.iter().map(|s| (*s).to_string()).collect(),
        })
        .unwrap()
}

/// Seed an issue on GitHub with labels/assignees and sync it into the cache.
async fn seed_issue_fields(w: &World, n: u64, labels: Vec<Label>, assignees: Vec<Assignee>) {
    w.clock.advance(60_000);
    let mut remote = w.github.issue(&repo(), n).unwrap();
    remote.labels = labels;
    remote.assignees = assignees;
    remote.updated_at = w.clock.now().to_iso();
    w.github.put_issue(remote);
    w.engine.advance(Attention::Focused).await;
    // Advance clock past the seeded timestamp so subsequent writes get a newer timestamp.
    w.clock.advance(1_000);
}

/// ADR-0005 points 1 & 3: adding and removing labels on one issue updates the overlay at once,
/// preserves untouched labels, confirms into cache.db, and never re-fetches the issue.
#[tokio::test]
async fn label_add_and_remove_preserves_other_labels_and_never_refetches() {
    let w = world(2).await;
    w.github.put_repo_labels(
        repo(),
        vec![
            Label {
                name: "bug".into(),
                color: "d73a4a".into(),
            },
            Label {
                name: "backend".into(),
                color: "0075ca".into(),
            },
            Label {
                name: "urgent".into(),
                color: "e11d48".into(),
            },
        ],
    );
    seed_issue_fields(
        &w,
        1,
        vec![
            Label {
                name: "bug".into(),
                color: "d73a4a".into(),
            },
            Label {
                name: "backend".into(),
                color: "0075ca".into(),
            },
        ],
        vec![],
    )
    .await;
    // Seed "urgent" on issue #2 so cache already knows its color for the optimistic preview.
    seed_issue_fields(
        &w,
        2,
        vec![Label {
            name: "urgent".into(),
            color: "e11d48".into(),
        }],
        vec![],
    )
    .await;

    let calls = w.github.calls().len();
    let reads = w.github.reads_of("I_1");

    let changed = change_labels(&w.engine, &["I_1"], &["urgent"], &["backend"]);
    assert_eq!(changed.issues, ["I_1"]);
    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!(label_names(&shown), ["bug", "urgent"]);
    assert_eq!(shown.labels[1].color, "e11d48");
    assert_eq!(shown.write, Some(ItemWrite::Pending));
    assert_eq!(calls_since(&w, calls), [] as [&str; 0], "no network yet");

    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(
        calls_since(&w, calls),
        ["add_issue_labels", "remove_issue_labels"]
    );
    assert_eq!(sent.changed.issues, ["I_1"]);
    assert_eq!(queue_len(&w.engine), 0);

    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!(label_names(&shown), ["bug", "urgent"]);
    assert_eq!(shown.write, None);
    let remote = w.github.issue_by_id("I_1").unwrap();
    assert_eq!(
        remote
            .labels
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>(),
        ["bug", "urgent"]
    );

    for _ in 0..2 {
        w.clock.advance(10_000);
        assert!(
            w.engine
                .advance(Attention::Focused)
                .await
                .changed
                .is_empty()
        );
    }
    assert_eq!(w.github.reads_of("I_1"), reads, "no confirmed re-fetch");
}

/// Adding and removing assignees on one issue preserves other assignees and never re-fetches.
#[tokio::test]
async fn assignee_add_and_remove_preserves_other_assignees_and_never_refetches() {
    let w = world(1).await;
    w.github.put_repo_assignees(
        repo(),
        vec![
            Assignee {
                login: "alice".into(),
                avatar_url: "https://avatars/alice".into(),
            },
            Assignee {
                login: "bob".into(),
                avatar_url: "https://avatars/bob".into(),
            },
            Assignee {
                login: "carol".into(),
                avatar_url: "https://avatars/carol".into(),
            },
        ],
    );
    seed_issue_fields(
        &w,
        1,
        vec![],
        vec![
            Assignee {
                login: "alice".into(),
                avatar_url: "https://avatars/alice".into(),
            },
            Assignee {
                login: "bob".into(),
                avatar_url: "https://avatars/bob".into(),
            },
        ],
    )
    .await;

    let calls = w.github.calls().len();
    let reads = w.github.reads_of("I_1");

    let changed = change_assignees(&w.engine, &["I_1"], &["carol"], &["bob"]);
    assert_eq!(changed.issues, ["I_1"]);
    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!(assignee_logins(&shown), ["alice", "carol"]);
    assert_eq!(shown.write, Some(ItemWrite::Pending));

    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(
        calls_since(&w, calls),
        ["add_issue_assignees", "remove_issue_assignees"]
    );
    assert_eq!(queue_len(&w.engine), 0);

    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!(assignee_logins(&shown), ["alice", "carol"]);
    assert_eq!(shown.assignees[1].avatar_url, "https://avatars/carol");
    assert_eq!(shown.write, None);

    for _ in 0..2 {
        w.clock.advance(10_000);
        assert!(
            w.engine
                .advance(Attention::Focused)
                .await
                .changed
                .is_empty()
        );
    }
    assert_eq!(w.github.reads_of("I_1"), reads, "no confirmed re-fetch");
}

/// Concurrent remote label addition on GitHub is preserved (not clobbered) when our delta add
/// runs, and if GitHub already holds our target label/assignee, nothing is sent.
#[tokio::test]
async fn concurrent_remote_changes_are_preserved_and_already_settled_skips_call() {
    let w = world(2).await;
    seed_issue_fields(
        &w,
        1,
        vec![Label {
            name: "bug".into(),
            color: "d73a4a".into(),
        }],
        vec![],
    )
    .await;

    change_labels(&w.engine, &["I_1"], &["urgent"], &[]);
    // Someone else on GitHub adds "docs" before our write goes out.
    let mut remote = w.github.issue(&repo(), 1).unwrap();
    remote.labels.push(Label {
        name: "docs".into(),
        color: "0075ca".into(),
    });
    remote.updated_at = w.clock.now().to_iso();
    w.github.put_issue(remote);
    w.clock.advance(1_000);

    w.engine.advance(Attention::Focused).await;
    let shown = issue(&w.engine, "I_1").unwrap();
    assert_eq!(label_names(&shown), ["bug", "docs", "urgent"]);

    // Queue add "p1" on I_2, fail first send with Network, then retry after backoff and confirm.
    change_labels(&w.engine, &["I_2"], &["p1"], &[]);
    w.github
        .fail_next_writes(vec![GithubError::Network("offline".into())]);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(queue_len(&w.engine), 1);

    w.clock.advance(FIRST_BACKOFF_MS);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(label_names(&issue(&w.engine, "I_2").unwrap()), ["p1"]);
}

/// If a remote read brings the target label/assignee while a write is waiting (e.g. rate limit),
/// the Sender settles the entry with zero GitHub write calls when it wakes.
#[tokio::test]
async fn settled_without_sending_skips_write_when_remote_already_matches() {
    let w = world(2).await;
    w.github.fail_next_writes(vec![GithubError::RateLimited {
        retry_after_secs: Some(60),
        reset_at: None,
    }]);
    change_labels(&w.engine, &["I_1"], &["urgent"], &[]);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(queue_len(&w.engine), 1);

    // Someone on GitHub adds "urgent" and our periodic read brings it in while the write waits.
    w.clock.advance(30_000);
    let mut remote = w.github.issue(&repo(), 1).unwrap();
    remote.labels.push(Label {
        name: "urgent".into(),
        color: "e11d48".into(),
    });
    remote.updated_at = w.clock.now().to_iso();
    w.github.put_issue(remote);
    w.engine.advance(Attention::Focused).await;
    assert_eq!(queue_len(&w.engine), 1, "still waiting on retry_after");

    let calls_before = w.github.calls().len();
    w.clock.advance(35_000);
    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(
        calls_since(&w, calls_before),
        [] as [&str; 0],
        "zero write calls when remote already holds the label"
    );
}

/// Bulk label & assignee actions across 25 issues batch into 2 aliased GraphQL requests (20 + 5),
/// spending 2 GraphQL points total instead of 25, while preserving each issue's existing values.
#[tokio::test]
async fn bulk_labels_and_assignees_batch_20_per_request_preserving_existing_values() {
    let w = world(25).await;
    // Give odd issues "bug" and even issues "triage".
    w.clock.advance(60_000);
    let seeded_at = w.clock.now().to_iso();
    for n in 1..=25u64 {
        let mut remote = w.github.issue(&repo(), n).unwrap();
        remote.labels = vec![Label {
            name: if n % 2 == 1 { "bug" } else { "triage" }.into(),
            color: "d73a4a".into(),
        }];
        remote.updated_at = seeded_at.clone();
        w.github.put_issue(remote);
    }
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(1_000);

    let ids: Vec<String> = (1..=25).map(|n| format!("I_{n}")).collect();
    let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let calls = w.github.calls().len();

    let changed = change_labels(&w.engine, &id_refs, &["bug", "p1"], &[]);
    assert_eq!(changed.issues.len(), 25);
    // Odd issues already had "bug", so they keep "bug" + gain "p1".
    assert_eq!(
        label_names(&issue(&w.engine, "I_1").unwrap()),
        ["bug", "p1"]
    );
    // Even issues keep "triage" + gain "bug" and "p1".
    assert_eq!(
        label_names(&issue(&w.engine, "I_2").unwrap()),
        ["triage", "bug", "p1"]
    );

    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(
        calls_since(&w, calls),
        ["batch_issue_writes", "batch_issue_writes"]
    );
    assert_eq!(sent.spent.graphql_points, 2);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(
        w.github
            .issue_by_id("I_25")
            .unwrap()
            .labels
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>(),
        ["bug", "p1"]
    );

    // Same for bulk assignees across 25 issues: 2 batched requests, 2 GraphQL points.
    let calls = w.github.calls().len();
    let changed = change_assignees(&w.engine, &id_refs, &["kuxyy"], &[]);
    assert_eq!(changed.issues.len(), 25);
    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(
        calls_since(&w, calls),
        ["batch_issue_writes", "batch_issue_writes"]
    );
    assert_eq!(sent.spent.graphql_points, 2);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(
        assignee_logins(&issue(&w.engine, "I_25").unwrap()),
        ["kuxyy"]
    );
}

/// A bulk swap (one value added, another removed) queues every add before the removes, so it
/// still goes 20 per request: interleaved per issue, the second change of an issue would end each
/// batch, one request per issue.
#[tokio::test]
async fn a_bulk_swap_of_labels_or_assignees_still_batches_20_per_request() {
    let w = world(25).await;
    w.clock.advance(60_000);
    let seeded_at = w.clock.now().to_iso();
    for n in 1..=25u64 {
        let mut remote = w.github.issue(&repo(), n).unwrap();
        remote.labels = vec![Label {
            name: "old".into(),
            color: "d73a4a".into(),
        }];
        remote.assignees = vec![Assignee {
            login: "alice".into(),
            avatar_url: String::new(),
        }];
        remote.updated_at = seeded_at.clone();
        w.github.put_issue(remote);
    }
    w.engine.advance(Attention::Focused).await;
    w.clock.advance(1_000);

    let ids: Vec<String> = (1..=25).map(|n| format!("I_{n}")).collect();
    let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    // 25 adds and 25 removes: 20 + 20 + 10.
    let three = ["batch_issue_writes"; 3];

    let calls = w.github.calls().len();
    change_labels(&w.engine, &id_refs, &["new"], &["old"]);
    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(calls_since(&w, calls), three);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(label_names(&issue(&w.engine, "I_25").unwrap()), ["new"]);

    let calls = w.github.calls().len();
    change_assignees(&w.engine, &id_refs, &["kuxyy"], &["alice"]);
    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);
    assert_eq!(calls_since(&w, calls), three);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(
        assignee_logins(&issue(&w.engine, "I_25").unwrap()),
        ["kuxyy"]
    );
}

/// Partial failure in a bulk batch rolls back only the refused issue and confirms the others.
#[tokio::test]
async fn partial_batch_failure_rolls_back_only_refused_issue() {
    let w = world(3).await;
    seed_issue_fields(
        &w,
        2,
        vec![Label {
            name: "keep".into(),
            color: "0075ca".into(),
        }],
        vec![],
    )
    .await;

    w.github
        .fail_next_batch_aliases([(1, GithubError::Unexpected("Issue is locked".into()))]);
    change_labels(&w.engine, &["I_1", "I_2", "I_3"], &["urgent"], &[]);
    assert_eq!(
        label_names(&issue(&w.engine, "I_2").unwrap()),
        ["keep", "urgent"]
    );

    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.failed, []);

    assert_eq!(label_names(&issue(&w.engine, "I_1").unwrap()), ["urgent"]);
    assert_eq!(issue(&w.engine, "I_1").unwrap().write, None);
    assert_eq!(label_names(&issue(&w.engine, "I_3").unwrap()), ["urgent"]);
    assert_eq!(issue(&w.engine, "I_3").unwrap().write, None);

    // I_2 rolled back to "keep" only and shows GitHub's reason.
    let rolled_back = issue(&w.engine, "I_2").unwrap();
    assert_eq!(label_names(&rolled_back), ["keep"]);
    assert_eq!(
        rolled_back.write,
        Some(ItemWrite::Rejected {
            reason: "Issue is locked".into()
        })
    );
}

/// NoAnswer or Network failure retries after backoff and confirms without duplicating labels.
#[tokio::test]
async fn label_write_with_no_answer_retries_after_backoff_and_confirms() {
    let w = world(1).await;
    w.github.lose_next_answers(1);
    change_labels(&w.engine, &["I_1"], &["bug"], &[]);

    let first = w.engine.advance(Attention::Focused).await;
    assert!(!first.failed.is_empty());
    let retrying = issue(&w.engine, "I_1").unwrap();
    assert_eq!(label_names(&retrying), ["bug"]);
    assert!(matches!(retrying.write, Some(ItemWrite::Retrying { .. })));

    w.clock.advance(FIRST_BACKOFF_MS);
    let second = w.engine.advance(Attention::Focused).await;
    assert_eq!(second.failed, []);
    let confirmed = issue(&w.engine, "I_1").unwrap();
    assert_eq!(label_names(&confirmed), ["bug"]);
    assert_eq!(confirmed.write, None);
    let expected_ts = Timestamp(w.clock.now().0).to_iso();
    assert_eq!(confirmed.updated_at, expected_ts);
}

/// Validation rejects conflicting add/remove or invalid issues atomically with nothing queued.
#[tokio::test]
async fn invalid_label_or_assignee_actions_queue_nothing() {
    let w = world(1).await;

    let conflict = w.engine.execute(Action::ChangeIssueLabels {
        issue_ids: vec!["I_1".into()],
        add: vec!["Bug".into()],
        remove: vec!["bug".into()],
    });
    assert!(
        matches!(conflict, Err(ActionError::ConflictingChange(_))),
        "{conflict:?}"
    );
    assert_eq!(queue_len(&w.engine), 0);

    let temp = w.engine.execute(Action::ChangeIssueAssignees {
        issue_ids: vec!["I_1".into(), "new-1".into()],
        add: vec!["kuxyy".into()],
        remove: vec![],
    });
    assert!(
        matches!(temp, Err(ActionError::NotCreatedYet(ref id)) if id == "new-1"),
        "{temp:?}"
    );
    assert_eq!(queue_len(&w.engine), 0, "atomic: I_1 was not queued either");

    let missing = w.engine.execute(Action::ChangeIssueLabels {
        issue_ids: vec!["I_1".into(), "I_999".into()],
        add: vec!["bug".into()],
        remove: vec![],
    });
    assert!(
        matches!(missing, Err(ActionError::UnknownIssue(ref id)) if id == "I_999"),
        "{missing:?}"
    );
    assert_eq!(queue_len(&w.engine), 0);

    // No-op: removing a label the issue doesn't have queues nothing.
    assert!(change_labels(&w.engine, &["I_1"], &[], &["nonexistent"]).is_empty());
    assert_eq!(queue_len(&w.engine), 0);
}

/// `Engine::repo_options` returns repository labels and assignable users, deduplicates repos,
/// and counts the GraphQL cost in the Budget.
#[tokio::test]
async fn repo_options_exposes_catalog_and_deduplicates_repos() {
    let w = world(1).await;
    w.github.put_repo_labels(
        repo(),
        vec![
            Label {
                name: "urgent".into(),
                color: "e11d48".into(),
            },
            Label {
                name: "bug".into(),
                color: "d73a4a".into(),
            },
        ],
    );
    w.github.put_repo_assignees(
        repo(),
        vec![Assignee {
            login: "alice".into(),
            avatar_url: "https://avatars/alice".into(),
        }],
    );

    let calls = w.github.calls().len();
    let options = w.engine.repo_options(&[repo(), repo()]).await.unwrap();
    assert_eq!(options.len(), 1);
    assert_eq!(
        options[0]
            .labels
            .iter()
            .map(|l| l.name.as_str())
            .collect::<Vec<_>>(),
        ["bug", "urgent"]
    );
    assert_eq!(
        options[0]
            .assignees
            .iter()
            .map(|a| a.login.as_str())
            .collect::<Vec<_>>(),
        ["alice", "octo"]
    );
    assert_eq!(
        w.github.calls()[calls..],
        ["list_repo_options"],
        "deduplicated to 1 call"
    );
}

/// `Engine::repo_options` paginates labels and assignable users independently and records the
/// full multi-page GraphQL cost in the Budget.
#[tokio::test]
async fn repo_options_paginates_independently_and_accounts_budget() {
    let w = world(1).await;
    w.github.set_repo_options_page(2);
    w.github.put_repo_labels(
        repo(),
        (1..=5)
            .map(|n| Label {
                name: format!("label-{n}"),
                color: "0075ca".into(),
            })
            .collect(),
    );
    w.github.put_repo_assignees(
        repo(),
        vec![Assignee {
            login: "alice".into(),
            avatar_url: "https://avatars/alice".into(),
        }],
    );

    let spent_before = w.github.spent().graphql_points;
    let options = w.engine.repo_options(&[repo()]).await.unwrap();
    assert_eq!(options[0].labels.len(), 5);
    assert_eq!(options[0].assignees.len(), 2); // alice + viewer octo
    // 5 labels at page size 2 = 3 pages; 2 assignees at page size 2 = 1 page -> 3 GraphQL points.
    assert_eq!(w.github.spent().graphql_points - spent_before, 3);
}

/// GitHub leaves someone it cannot assign out of an add and answers no error. The answer shows
/// it: what was assigned is kept, the rest rolls back with the reason, and nothing is read
/// again. Alone and in a batch.
#[tokio::test]
async fn an_assignee_github_leaves_out_of_its_answer_rolls_back_with_the_reason() {
    for ids in [&["I_1"][..], &["I_1", "I_2"][..]] {
        let w = world(2).await;
        w.github.ignore_assignee("ghost");
        let reads = w.github.reads_of("I_1");

        change_assignees(&w.engine, ids, &["carol", "ghost"], &[]);
        let sent = w.engine.advance(Attention::Focused).await;
        assert_eq!(sent.failed, []);

        for id in ids {
            let shown = issue(&w.engine, id).unwrap();
            assert_eq!(assignee_logins(&shown), ["carol"]);
            let Some(ItemWrite::Rejected { reason }) = shown.write else {
                panic!("expected a refusal, got {:?}", shown.write);
            };
            assert!(
                reason.contains("ghost") && !reason.contains("carol"),
                "{reason}"
            );
            assert!(sent.changed.issues.iter().any(|changed| changed == id));
        }
        w.clock.advance(10_000);
        w.engine.advance(Attention::Focused).await;
        assert_eq!(w.github.reads_of("I_1"), reads, "no re-fetch");
    }
}

/// What the id lookups of a failed write or options read spent reaches the Budget.
#[tokio::test]
async fn what_failed_calls_spent_on_lookups_counts_in_the_budget() {
    let w = world(1).await;
    w.github.leave_unreported(Usage::graphql(3));
    w.github
        .fail_next_writes(vec![GithubError::NotFound("label gone".into())]);
    change_labels(&w.engine, &["I_1"], &["gone"], &[]);
    let sent = w.engine.advance(Attention::Focused).await;
    assert_eq!(sent.spent, Usage::graphql(3));

    let before = w.engine.scheduler.lock().await.spent_last_hour();
    w.github.leave_unreported(Usage::graphql(2));
    w.engine
        .repo_options(&[crate::model::RepoRef::new("nobody", "nothing")])
        .await
        .unwrap_err();
    let after = w.engine.scheduler.lock().await.spent_last_hour();
    assert_eq!(after.graphql_points - before.graphql_points, 2);
}

/// A batch GitHub gave no answer to is sent again whole: none of its entries is refused.
#[tokio::test]
async fn a_batch_with_no_answer_retries_every_entry() {
    let w = world(3).await;
    let ids = ["I_1", "I_2", "I_3"];
    w.github.lose_next_answers(1);
    change_labels(&w.engine, &ids, &["urgent"], &[]);

    let first = w.engine.advance(Attention::Focused).await;
    assert!(!first.failed.is_empty());
    for id in ids {
        let shown = issue(&w.engine, id).unwrap();
        assert!(matches!(shown.write, Some(ItemWrite::Retrying { .. })));
    }

    w.clock.advance(FIRST_BACKOFF_MS);
    let second = w.engine.advance(Attention::Focused).await;
    assert_eq!(second.failed, []);
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(label_names(&issue(&w.engine, "I_3").unwrap()), ["urgent"]);
}
