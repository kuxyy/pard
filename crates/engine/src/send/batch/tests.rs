//! Batching tests through the facade, with `FakeGithub` and a fake clock
//! (api-proof.md › Aliased mutations, ADR-0004).

use crate::clock::Timestamp;
use crate::github::{GithubError, MUTATION_POINTS, Usage};
use crate::model::{IssueState, ItemWrite, new_item_id};
use crate::replica::write_queue;
use crate::send::tests::{START, field, forget_planning, item_id, queue_len, set, shown, world};
use crate::send::{Action, FieldRole, Mutation, to_payload};
use crate::{Attention, Engine};

fn batch_calls(w: &crate::send::tests::World, from: usize) -> Vec<&'static str> {
    w.github.calls()[from..]
        .iter()
        .copied()
        .filter(|c| !c.starts_with("list_"))
        .collect()
}

fn enqueue_add(engine: &Engine, project_id: &str, issue_num: u64) {
    let m = Mutation::AddToProject {
        project_id: project_id.into(),
        item_id: new_item_id(&format!("new-add-{issue_num}")),
        issue_id: format!("I_{issue_num}"),
    };
    write_queue::enqueue(&engine.storage.state, to_payload(&m).unwrap()).unwrap();
}

/// Consecutive resolved `AddToProject` and `SetItemOption` entries travel in one aliased
/// GraphQL request, spend 1 primary point, and confirm every entry without re-fetching.
#[tokio::test]
async fn a_batch_of_adds_and_field_changes_confirms_in_one_request() {
    let w = world(2).await;
    // world(2) puts issues 1 and 2 in P, and issue 3 outside P. Add issue 4 outside P too.
    w.github
        .put_issue(crate::github::fake::scenario::issue(4, 0));
    let calls = w.github.calls().len();

    enqueue_add(&w.engine, "P", 3);
    enqueue_add(&w.engine, "P", 4);
    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    set(&w.engine, 2, FieldRole::Priority, Some("Alta"));

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(batch_calls(&w, calls), ["batch_project_item_writes"]);
    assert_eq!(sent.spent, Usage::graphql(MUTATION_POINTS));
    assert_eq!(queue_len(&w.engine), 0);

    // Both adds landed in cache and on GitHub.
    assert!(w.github.project_item("P", &item_id(3)).is_some());
    assert!(w.github.project_item("P", &item_id(4)).is_some());
    assert_eq!(shown(&w.engine, 3).write, None);
    assert_eq!(shown(&w.engine, 4).write, None);

    // Both field changes confirmed.
    assert_eq!(
        field(&shown(&w.engine, 1), "Status").as_deref(),
        Some("In Progress")
    );
    assert_eq!(shown(&w.engine, 1).write, None);
    assert_eq!(
        field(&shown(&w.engine, 2), "Prioridade").as_deref(),
        Some("Alta")
    );
    assert_eq!(shown(&w.engine, 2).write, None);
}

/// Partial failure: one alias refused while the others confirm in the same batch.
#[tokio::test]
async fn one_refused_alias_rolls_back_while_the_other_aliases_confirm() {
    let w = world(3).await;
    let calls = w.github.calls().len();
    w.github.fail_next_batch_aliases([(
        1,
        GithubError::Unexpected("Resource not accessible by integration".into()),
    )]);

    set(&w.engine, 1, FieldRole::Priority, Some("Alta"));
    set(&w.engine, 2, FieldRole::Priority, Some("Alta"));
    set(&w.engine, 3, FieldRole::Priority, Some("Alta"));

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, [], "a refusal is not a failed send");
    assert_eq!(batch_calls(&w, calls), ["batch_project_item_writes"]);
    assert_eq!(sent.spent, Usage::graphql(MUTATION_POINTS));

    // Aliases 0 and 2 confirmed.
    assert_eq!(
        field(&shown(&w.engine, 1), "Prioridade").as_deref(),
        Some("Alta")
    );
    assert_eq!(shown(&w.engine, 1).write, None);
    assert_eq!(
        field(&shown(&w.engine, 3), "Prioridade").as_deref(),
        Some("Alta")
    );
    assert_eq!(shown(&w.engine, 3).write, None);

    // Alias 1 rolled back with GitHub's reason.
    let refused = shown(&w.engine, 2);
    assert_eq!(field(&refused, "Prioridade").as_deref(), Some("Baixa"));
    assert_eq!(
        refused.write,
        Some(ItemWrite::Rejected {
            reason: "Resource not accessible by integration".into()
        })
    );
}

/// Answer lost (`NoAnswer`) for the whole batch: every entry retries with backoff, then confirms
/// on the next attempt.
#[tokio::test]
async fn a_lost_answer_for_a_batch_retries_every_entry_and_confirms_later() {
    let w = world(3).await;
    let calls = w.github.calls().len();
    w.github.lose_next_answers(1);

    set(&w.engine, 1, FieldRole::Status, Some("In Progress"));
    set(&w.engine, 2, FieldRole::Status, Some("In Progress"));
    set(&w.engine, 3, FieldRole::Status, Some("In Progress"));

    let first = w.engine.advance(Attention::Focused).await;

    assert_eq!(first.failed.len(), 1);
    assert_eq!(first.next_wake, Timestamp(START.0 + 2_000));
    assert_eq!(batch_calls(&w, calls), ["batch_project_item_writes"]);
    for n in 1..=3 {
        let item = shown(&w.engine, n);
        assert_eq!(field(&item, "Status").as_deref(), Some("In Progress"));
        assert!(
            matches!(item.write, Some(ItemWrite::Retrying { .. })),
            "item {n} should be Retrying, got {:?}",
            item.write
        );
    }

    w.clock.advance(2_000);
    let second = w.engine.advance(Attention::Focused).await;
    assert_eq!(second.failed, []);
    assert_eq!(
        batch_calls(&w, calls),
        ["batch_project_item_writes", "batch_project_item_writes"]
    );
    assert_eq!(queue_len(&w.engine), 0);
    for n in 1..=3 {
        assert_eq!(shown(&w.engine, n).write, None);
    }
}

/// The Budget counts one batched HTTP request as 1 write (and 1 primary GraphQL point), not one
/// per alias: 45 field changes (> 40/min single-write share) finish in 3 requests (20 + 20 + 5)
/// in the first minute without being held.
#[tokio::test]
async fn the_budget_counts_a_batch_as_one_write_not_one_per_alias() {
    let w = world(45).await;
    let calls = w.github.calls().len();
    for n in 1..=45 {
        set(&w.engine, n, FieldRole::Priority, Some("Alta"));
    }

    let first = w.engine.advance(Attention::Background).await;

    assert_eq!(first.failed, []);
    assert_eq!(
        batch_calls(&w, calls),
        [
            "batch_project_item_writes",
            "batch_project_item_writes",
            "batch_project_item_writes"
        ]
    );
    assert_eq!(first.spent, Usage::graphql(3 * MUTATION_POINTS));
    assert_eq!(queue_len(&w.engine), 0);
    assert_eq!(shown(&w.engine, 45).write, None);
}

/// Non-batchable mutations in the queue split batches in strict queue order.
#[tokio::test]
async fn a_non_batchable_mutation_splits_batches_and_keeps_queue_order() {
    let w = world(4).await;
    forget_planning(&w.engine);
    let calls = w.github.calls().len();

    set(&w.engine, 1, FieldRole::Priority, Some("Alta"));
    set(&w.engine, 2, FieldRole::Priority, Some("Alta"));
    w.engine
        .execute(Action::SetIssueState {
            issue_id: "I_1".into(),
            state: IssueState::Closed,
        })
        .unwrap();
    set(&w.engine, 3, FieldRole::Priority, Some("Alta"));
    set(&w.engine, 4, FieldRole::Priority, Some("Alta"));

    let sent = w.engine.advance(Attention::Focused).await;

    assert_eq!(sent.failed, []);
    assert_eq!(
        batch_calls(&w, calls),
        [
            "batch_project_item_writes",
            "set_issue_state",
            "batch_project_item_writes"
        ]
    );
    assert_eq!(queue_len(&w.engine), 0);
}
