//! Offline deterministic tests for Milestone 8 (Inbox).

use std::sync::Arc;

use crate::clock::{Clock, FakeClock, Timestamp};
use crate::github::{FakeGithub, GithubError};
use crate::inbox::{
    CheckSignalState, FailedCheckDetail, InboxInput, InboxReason, InboxSource, InboxTarget,
    InboxVisibility, InboxWrite, PrAlertInput, PrCheckAlertInput, ReleaseDraftAlertInput,
    RemoteNotification, RunAlertInput, RunAlertKind, local_state_key, thread_state_key,
};
use crate::model::RepoRef;
use crate::{Action, ActionError, Attention, Config, Deps, Engine, Entity, Sources};

const START: Timestamp = Timestamp(1_797_120_000_000); // 2026-12-13T00:00:00Z

/// Hands typed producer inputs to the Inbox projection without waiting for `advance`, as the
/// producers do (`inbox::store::ingest_inputs`).
trait IngestInboxInputs {
    fn ingest_inbox_inputs(
        &self,
        inputs: Vec<InboxInput>,
    ) -> Result<crate::replica::Changed, crate::db::DbError>;
}

impl IngestInboxInputs for Engine {
    fn ingest_inbox_inputs(
        &self,
        inputs: Vec<InboxInput>,
    ) -> Result<crate::replica::Changed, crate::db::DbError> {
        crate::inbox::store::ingest_inputs(&self.storage, inputs)
    }
}

fn repo() -> RepoRef {
    RepoRef::new("kuxyy", "pard")
}

fn thread(
    id: &str,
    reason: &str,
    subject_type: &str,
    title: &str,
    unread: bool,
    updated_at: &str,
) -> RemoteNotification {
    let url = match subject_type {
        "Issue" => Some(format!(
            "https://api.github.com/repos/kuxyy/pard/issues/{id}"
        )),
        "PullRequest" => Some(format!(
            "https://api.github.com/repos/kuxyy/pard/pulls/{id}"
        )),
        _ => None,
    };
    RemoteNotification {
        thread_id: id.to_string(),
        repo: repo(),
        repo_id: Some("R_pard".to_string()),
        reason: reason.to_string(),
        subject_type: subject_type.to_string(),
        subject_title: title.to_string(),
        subject_url: url,
        latest_comment_url: None,
        subject_id: None,
        subject_number: None,
        unread,
        updated_at: updated_at.to_string(),
        last_read_at: None,
    }
}

async fn open_engine(
    dir: &std::path::Path,
    github: Arc<FakeGithub>,
    clock: Arc<FakeClock>,
) -> Engine {
    github.put_repo(repo());
    let engine = Engine::open(
        Config {
            data_dir: dir.to_path_buf(),
        },
        Deps { github, clock },
    )
    .unwrap();
    engine
        .set_sources(Sources {
            repos: vec![repo()],
        })
        .await
        .unwrap();
    engine
}

#[tokio::test]
async fn honors_304_with_120s_interval_and_surfaces_m7_check_failure_within_60s() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.set_notifications_poll_interval(Some(120));
    github.put_notification(thread(
        "101",
        "mention",
        "Issue",
        "Ping on issue 101",
        true,
        "2026-12-13T00:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;

    // Initial poll gets 200 with X-Poll-Interval: 120.
    let first = engine.advance(Attention::Focused).await;
    assert!(first.failed.is_empty());
    let notif_calls_1 = github.count_calls_since(0, |c| c == "list_notifications");
    assert_eq!(notif_calls_1, 1);

    // Advance 60 s: notifications must NOT poll yet because X-Poll-Interval is 120 s.
    clock.advance(60_000);
    let at_60 = engine.advance(Attention::Focused).await;
    assert!(at_60.failed.is_empty());
    assert_eq!(
        github.count_calls_since(0, |c| c == "list_notifications"),
        1,
        "must honor 120 s X-Poll-Interval instead of polling at 60 s"
    );

    // Advance to 120 s: second poll gets 304 (0 REST cost) and still advertises 120 s.
    clock.advance(60_000);
    let before_304 = github.calls_len();
    let at_120 = engine.advance(Attention::Focused).await;
    assert!(at_120.failed.is_empty());
    assert_eq!(
        github.count_calls_since(before_304, |c| c == "list_notifications"),
        1
    );
    // 10 s after the 304 poll (well inside the 120 s poll interval and < 60 s target),
    // M7 reports a failing check on the viewer's PR.
    clock.advance(10_000);
    let changed = engine
        .ingest_inbox_inputs(vec![InboxInput::PrCheck(PrCheckAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_42".to_string(),
            number: 42,
            pr_title: "Add inbox screen".to_string(),
            head_oid: "abc1234".to_string(),
            state: CheckSignalState::Failing,
            observed_at: "2026-12-13T00:02:10Z".to_string(),
            failed_check: None,
        })])
        .unwrap();
    assert_eq!(changed.inbox.len(), 1);

    // Visible immediately without waiting for the 120 s notifications poll.
    let snap = engine.snapshot().unwrap();
    let check_alerts: Vec<_> = snap
        .inbox
        .iter()
        .filter(|item| item.reason == InboxReason::CheckFailed)
        .collect();
    assert_eq!(check_alerts.len(), 1);
    assert_eq!(check_alerts[0].visibility, InboxVisibility::Visible);
    assert!(check_alerts[0].unread);
    assert!(matches!(
        check_alerts[0].target,
        Some(InboxTarget::PullRequestChecks {
            number: 42,
            ref head_oid,
            ..
        }) if head_oid == "abc1234"
    ));

    // Confirm notifications still hasn't polled again at 120 + 60 = 180 s (only at 240 s).
    clock.advance(50_000);
    let _ = engine.advance(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(before_304, |c| c == "list_notifications"),
        1,
        "304 must also honor X-Poll-Interval: 120"
    );
}

#[tokio::test]
async fn check_suite_with_null_urls_stays_visible_with_no_guessed_target() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "500",
        "ci_activity",
        "CheckSuite",
        "CI workflow failed for main",
        true,
        "2026-12-13T01:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github, clock).await;

    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.failed.is_empty());

    let snap = engine.snapshot().unwrap();
    assert_eq!(snap.inbox.len(), 1);
    let row = &snap.inbox[0];
    assert_eq!(row.key, "500");
    assert_eq!(row.reason, InboxReason::CiActivity);
    assert_eq!(
        row.target, None,
        "must not guess a target when subject.url is null"
    );
    assert_eq!(row.visibility, InboxVisibility::Visible);
}

#[tokio::test]
async fn rollup_enrichment_replay_recovery_and_restart_preserve_occurrence_identity() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;

    // 1. Initial failure from rollup only (no check details yet).
    let c1 = engine
        .ingest_inbox_inputs(vec![InboxInput::PrCheck(PrCheckAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_7".to_string(),
            number: 7,
            pr_title: "Refactor parser".to_string(),
            head_oid: "deadbeef".to_string(),
            state: CheckSignalState::Failing,
            observed_at: "2026-12-13T01:00:00Z".to_string(),
            failed_check: None,
        })])
        .unwrap();
    assert_eq!(c1.inbox.len(), 1);
    let first_key = c1.inbox[0].clone();

    // 2. Repeated failing sample with details enriches the SAME occurrence (no duplicate row).
    let c2 = engine
        .ingest_inbox_inputs(vec![InboxInput::PrCheck(PrCheckAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_7".to_string(),
            number: 7,
            pr_title: "Refactor parser".to_string(),
            head_oid: "deadbeef".to_string(),
            state: CheckSignalState::Failing,
            observed_at: "2026-12-13T01:00:15Z".to_string(),
            failed_check: Some(FailedCheckDetail {
                check_id: Some("CR_99".to_string()),
                attempt_id: Some("att-1".to_string()),
                name: "cargo test".to_string(),
                failed_step: Some("Run unit tests".to_string()),
                job_id: Some(777),
            }),
        })])
        .unwrap();
    assert_eq!(c2.inbox, vec![first_key.clone()]);
    let snap = engine.snapshot().unwrap();
    assert_eq!(snap.inbox.len(), 1);
    assert_eq!(
        snap.inbox[0].detail.as_deref(),
        Some("cargo test — failed at Run unit tests")
    );
    assert!(matches!(
        snap.inbox[0].target,
        Some(InboxTarget::PullRequestChecks {
            check_id: Some(ref cid),
            job_id: Some(777),
            ..
        }) if cid == "CR_99"
    ));

    // 3. Restart engine and replay another failing sample: must still be the SAME occurrence.
    drop(engine);
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let c3 = engine
        .ingest_inbox_inputs(vec![InboxInput::PrCheck(PrCheckAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_7".to_string(),
            number: 7,
            pr_title: "Refactor parser".to_string(),
            head_oid: "deadbeef".to_string(),
            state: CheckSignalState::Failing,
            observed_at: "2026-12-13T01:00:30Z".to_string(),
            failed_check: Some(FailedCheckDetail {
                check_id: Some("CR_99".to_string()),
                attempt_id: Some("att-1".to_string()),
                name: "cargo test".to_string(),
                failed_step: Some("Run unit tests".to_string()),
                job_id: Some(777),
            }),
        })])
        .unwrap();
    assert_eq!(c3.inbox, vec![first_key.clone()]);
    assert_eq!(engine.snapshot().unwrap().inbox.len(), 1);

    // 4. Recovery (Passing) followed by another failure starts a NEW occurrence.
    engine
        .ingest_inbox_inputs(vec![InboxInput::PrCheck(PrCheckAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_7".to_string(),
            number: 7,
            pr_title: "Refactor parser".to_string(),
            head_oid: "deadbeef".to_string(),
            state: CheckSignalState::Passing,
            observed_at: "2026-12-13T01:05:00Z".to_string(),
            failed_check: None,
        })])
        .unwrap();
    let c4 = engine
        .ingest_inbox_inputs(vec![InboxInput::PrCheck(PrCheckAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_7".to_string(),
            number: 7,
            pr_title: "Refactor parser".to_string(),
            head_oid: "deadbeef".to_string(),
            state: CheckSignalState::Failing,
            observed_at: "2026-12-13T01:10:00Z".to_string(),
            failed_check: None,
        })])
        .unwrap();
    assert_eq!(c4.inbox.len(), 1);
    assert_ne!(
        c4.inbox[0], first_key,
        "recovery followed by failure must start a new occurrence"
    );
    assert_eq!(engine.snapshot().unwrap().inbox.len(), 2);
}

#[tokio::test]
async fn mark_read_205_preserves_newer_unread_race_and_rejection_restores_unread() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "201",
        "mention",
        "Issue",
        "Race test thread",
        true,
        "2026-12-13T02:00:00Z",
    ));
    github.put_notification(thread(
        "202",
        "mention",
        "Issue",
        "Reject test thread",
        true,
        "2026-12-13T01:50:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;

    // Optimistically mark 201 read at observed_revision 02:00:00Z.
    let queued = engine
        .execute(Action::MarkInboxRead {
            key: "201".to_string(),
            observed_revision: "2026-12-13T02:00:00Z".to_string(),
        })
        .unwrap();
    assert_eq!(queued.inbox, vec!["201"]);
    let pending_snap = engine.snapshot().unwrap();
    let row_201 = pending_snap.inbox.iter().find(|r| r.key == "201").unwrap();
    assert!(!row_201.unread, "optimistic mark-read hides unread");
    assert_eq!(row_201.write, Some(InboxWrite::Pending));

    // Simulate a newer unread update arriving in cache BEFORE the 205 settles.
    crate::inbox::store::apply_notifications(
        &engine.storage.cache,
        vec![thread(
            "201",
            "mention",
            "Issue",
            "Race test thread",
            true,
            "2026-12-13T02:05:00Z",
        )],
    )
    .unwrap();
    // Even while PATCH is pending, newer unread update must stay unread in overlay!
    let race_snap = engine.snapshot().unwrap();
    let row_201 = race_snap.inbox.iter().find(|r| r.key == "201").unwrap();
    assert!(
        row_201.unread,
        "newer unread update in flight must be preserved in overlay"
    );

    // Advance sends PATCH (205). Settling must NOT clear the newer 02:05:00Z unread update!
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.failed.is_empty());
    let settled_snap = engine.snapshot().unwrap();
    let row_201 = settled_snap.inbox.iter().find(|r| r.key == "201").unwrap();
    assert!(
        row_201.unread,
        "205 for 02:00:00Z must preserve newer 02:05:00Z unread update"
    );
    assert_eq!(row_201.write, None);

    // Now test rejection on 202: push a 404 NotFound failure on mark_notification_read.
    github.fail_mark_notification_read(GithubError::NotFound("thread 202".to_string()));
    engine
        .execute(Action::MarkInboxRead {
            key: "202".to_string(),
            observed_revision: "2026-12-13T01:50:00Z".to_string(),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    let rejected_snap = engine.snapshot().unwrap();
    let row_202 = rejected_snap.inbox.iter().find(|r| r.key == "202").unwrap();
    assert!(row_202.unread, "rejection must restore unread state");
    assert!(matches!(row_202.write, Some(InboxWrite::Rejected { .. })));
}

#[tokio::test]
async fn mark_read_205_settles_without_refetch_and_persists_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "203",
        "mention",
        "Issue",
        "Clean 205 thread",
        true,
        "2026-12-13T02:10:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;

    engine
        .execute(Action::MarkInboxRead {
            key: "203".to_string(),
            observed_revision: "2026-12-13T02:10:00Z".to_string(),
        })
        .unwrap();

    let before_send = github.calls_len();
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.failed.is_empty());
    assert_eq!(
        github.count_calls_since(before_send, |c| c == "mark_notification_read"),
        1,
        "PATCH /notifications/threads/:id must be sent once"
    );
    assert_eq!(
        github.count_calls_since(before_send, |c| c == "list_notifications"),
        0,
        "confirmed 205 mark-read must not trigger a confirmation GET"
    );

    let settled = engine.snapshot().unwrap();
    let row_203 = settled.inbox.iter().find(|r| r.key == "203").unwrap();
    assert!(!row_203.unread, "205 must settle unread=false in cache.db");
    assert_eq!(row_203.write, None);

    // Reopen engine without advancing: confirmed read must persist from disk.
    drop(engine);
    let reopened = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let after_reopen = reopened.snapshot().unwrap();
    let row_203 = after_reopen.inbox.iter().find(|r| r.key == "203").unwrap();
    assert!(
        !row_203.unread,
        "confirmed 205 read must persist across engine reopen"
    );
    assert_eq!(row_203.write, None);
}

#[tokio::test]
async fn snooze_expiry_and_mute_survive_restarts_and_cache_rebuild_without_touching_github() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "301",
        "mention",
        "Issue",
        "Snooze me",
        true,
        "2026-12-13T03:00:00Z",
    ));
    github.put_notification(thread(
        "302",
        "mention",
        "Issue",
        "Mute me",
        true,
        "2026-12-13T02:55:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;

    // Validation: past or current deadline is rejected without writing anything.
    let bad = engine.execute(Action::SnoozeInbox {
        state_key: thread_state_key("301"),
        until_ms: START.0,
    });
    assert!(matches!(bad, Err(ActionError::Invalid(_))));

    // Snooze 301 for 1 hour; snooze AND mute 302 (mute must win over snooze).
    let deadline = START.0 + 3_600_000;
    engine
        .execute(Action::SnoozeInbox {
            state_key: thread_state_key("301"),
            until_ms: deadline,
        })
        .unwrap();
    engine
        .execute(Action::SnoozeInbox {
            state_key: thread_state_key("302"),
            until_ms: deadline,
        })
        .unwrap();
    engine
        .execute(Action::MuteInbox {
            state_key: thread_state_key("302"),
        })
        .unwrap();

    // Neither snooze nor mute touches GitHub or marks anything read.
    assert_eq!(
        github.count_calls_since(0, |c| c == "mark_notification_read"),
        0
    );
    let snap = engine.snapshot().unwrap();
    let r301 = snap.inbox.iter().find(|r| r.key == "301").unwrap();
    let r302 = snap.inbox.iter().find(|r| r.key == "302").unwrap();
    assert!(r301.unread && r302.unread);
    assert_eq!(
        r301.visibility,
        InboxVisibility::Snoozed { until_ms: deadline }
    );
    assert_eq!(
        r302.visibility,
        InboxVisibility::Muted,
        "mute must win over snooze"
    );

    // Restart: snooze and mute still apply before deadline.
    drop(engine);
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let after_restart = engine.snapshot().unwrap();
    assert_eq!(
        after_restart
            .inbox
            .iter()
            .find(|r| r.key == "301")
            .unwrap()
            .visibility,
        InboxVisibility::Snoozed { until_ms: deadline }
    );
    assert_eq!(
        after_restart
            .inbox
            .iter()
            .find(|r| r.key == "302")
            .unwrap()
            .visibility,
        InboxVisibility::Muted
    );

    // Advance clock to deadline: 301 becomes visible again; 302 stays muted.
    clock.advance(3_600_000);
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.changed.inbox.contains(&"301".to_string()));
    let after_expiry = engine.snapshot().unwrap();
    assert_eq!(
        after_expiry
            .inbox
            .iter()
            .find(|r| r.key == "301")
            .unwrap()
            .visibility,
        InboxVisibility::Visible
    );
    assert_eq!(
        after_expiry
            .inbox
            .iter()
            .find(|r| r.key == "302")
            .unwrap()
            .visibility,
        InboxVisibility::Muted
    );

    // Delete cache.db (simulate cache rebuild) and re-sync: mute on 302 must survive!
    drop(engine);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.path().join(format!("cache.db{suffix}")));
    }
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;
    let rebuilt = engine.snapshot().unwrap();
    assert_eq!(
        rebuilt
            .inbox
            .iter()
            .find(|r| r.key == "302")
            .unwrap()
            .visibility,
        InboxVisibility::Muted,
        "mute in state.db must survive cache rebuild"
    );

    // Mute on a local subject/reason hides later occurrences too.
    let check_state_key = local_state_key(&InboxReason::CheckFailed, "PR_99");
    engine
        .execute(Action::MuteInbox {
            state_key: check_state_key.clone(),
        })
        .unwrap();
    engine
        .ingest_inbox_inputs(vec![InboxInput::PrCheck(PrCheckAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_99".to_string(),
            number: 99,
            pr_title: "Muted PR".to_string(),
            head_oid: "cafebabe".to_string(),
            state: CheckSignalState::Failing,
            observed_at: "2026-12-13T04:00:00Z".to_string(),
            failed_check: None,
        })])
        .unwrap();
    let muted_snap = engine.snapshot().unwrap();
    let muted_check = muted_snap
        .inbox
        .iter()
        .find(|r| r.state_key == check_state_key)
        .unwrap();
    assert_eq!(muted_check.visibility, InboxVisibility::Muted);

    // Unmute restores visibility.
    engine
        .execute(Action::UnmuteInbox {
            state_key: check_state_key.clone(),
        })
        .unwrap();
    let unmuted = engine
        .fetch(Entity::Inbox, std::slice::from_ref(&muted_check.key))
        .unwrap();
    assert_eq!(unmuted.inbox.len(), 1);
    assert_eq!(unmuted.inbox[0].visibility, InboxVisibility::Visible);
}

#[tokio::test]
async fn m7_m9_m10_fixtures_replay_local_read_and_deduplication() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;

    let fixtures = vec![
        InboxInput::Pr(PrAlertInput::AgentPrOpened {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_10".to_string(),
            number: 10,
            title: "Agent: implement parser".to_string(),
            author_login: "codex-bot".to_string(),
            observed_at: "2026-12-13T05:00:00Z".to_string(),
        }),
        InboxInput::Run(RunAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            run_id: "RUN_500".to_string(),
            attempt: 1,
            workflow_name: "CI".to_string(),
            title: "CI / test".to_string(),
            branch: Some("main".to_string()),
            kind: RunAlertKind::Failed,
            observed_at: "2026-12-13T05:01:00Z".to_string(),
        }),
        InboxInput::Run(RunAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            run_id: "RUN_500".to_string(),
            attempt: 1,
            workflow_name: "CI".to_string(),
            title: "CI / test".to_string(),
            branch: Some("main".to_string()),
            kind: RunAlertKind::Stuck,
            observed_at: "2026-12-13T05:31:00Z".to_string(),
        }),
        InboxInput::ReleaseDraft(ReleaseDraftAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            release_id: "REL_1".to_string(),
            tag_name: "v0.8.0".to_string(),
            title: "v0.8.0 draft".to_string(),
            observed_at: "2026-12-13T05:02:00Z".to_string(),
        }),
    ];

    engine.ingest_inbox_inputs(fixtures.clone()).unwrap();
    // Replay must not create duplicate rows.
    let replay = engine.ingest_inbox_inputs(fixtures).unwrap();
    assert!(replay.inbox.is_empty(), "identical replay must be a no-op");

    let snap = engine.snapshot().unwrap();
    assert_eq!(snap.inbox.len(), 4);
    // Ordered newest first: RunStuck (05:31) -> ReleaseDraft (05:02) -> RunFailed (05:01) -> AgentPrOpened (05:00).
    assert_eq!(snap.inbox[0].reason, InboxReason::RunStuck);
    assert_eq!(snap.inbox[0].source, InboxSource::ActionsRun);
    assert_eq!(snap.inbox[1].reason, InboxReason::ReleaseDraft);
    assert_eq!(snap.inbox[1].source, InboxSource::ReleaseDraft);
    assert_eq!(snap.inbox[2].reason, InboxReason::RunFailed);
    assert_eq!(snap.inbox[3].reason, InboxReason::AgentPrOpened);

    // Local-only mark read stores revision in state.db and survives restart.
    let draft_key = snap.inbox[1].key.clone();
    let draft_rev = snap.inbox[1].revision.clone();
    engine
        .execute(Action::MarkInboxRead {
            key: draft_key.clone(),
            observed_revision: draft_rev,
        })
        .unwrap();
    let after_read = engine
        .fetch(Entity::Inbox, std::slice::from_ref(&draft_key))
        .unwrap();
    assert!(!after_read.inbox[0].unread);

    // Reopen engine to verify local-only read revision persisted in state.db.
    drop(engine);
    let reopened = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let after_reopen = reopened
        .fetch(Entity::Inbox, std::slice::from_ref(&draft_key))
        .unwrap();
    assert_eq!(after_reopen.inbox.len(), 1);
    assert!(
        !after_reopen.inbox[0].unread,
        "local-only mark read must persist in state.db across engine reopen"
    );
    assert_eq!(
        github.count_calls_since(0, |c| c == "mark_notification_read"),
        0,
        "local-only mark read must not call GitHub"
    );
}

#[tokio::test]
async fn combines_sources_only_for_same_occurrence_and_pages_all_notifications() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.set_notifications_page_size(2);
    // Page 1 & Page 2: 3 threads including a read thread (`all=true`).
    let mut review_thread = thread(
        "901",
        "review_requested",
        "PullRequest",
        "Add inbox screen",
        true,
        "2026-12-13T06:00:00Z",
    );
    review_thread.subject_id = Some("PR_901".to_string());
    github.put_notification(review_thread);
    github.put_notification(thread(
        "902",
        "mention",
        "Issue",
        "Already read mention",
        false,
        "2026-12-13T05:50:00Z",
    ));
    github.put_notification(thread(
        "903",
        "subscribed",
        "Issue",
        "Page 2 thread",
        true,
        "2026-12-13T05:40:00Z",
    ));

    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let adv = engine.advance(Attention::Focused).await;
    assert_eq!(adv.failed, []);
    // 2 pages fetched for 3 notifications (page size 2).
    assert_eq!(
        github.count_calls_since(0, |c| c == "list_notifications"),
        2
    );

    // Same occurrence as thread 901 (same subject_id, reason, timestamp) -> combined into 901.
    // Distinct reason on same PR (CheckFailed) -> stays a separate row.
    engine
        .ingest_inbox_inputs(vec![
            InboxInput::Pr(PrAlertInput::ReviewRequested {
                repo: repo(),
                repo_id: Some("R_pard".to_string()),
                pr_id: "PR_901".to_string(),
                number: 901,
                title: "Add inbox screen".to_string(),
                event_id: "ev-1".to_string(),
                requester_login: Some("alice".to_string()),
                observed_at: "2026-12-13T06:00:00Z".to_string(),
            }),
            InboxInput::PrCheck(PrCheckAlertInput {
                repo: repo(),
                repo_id: Some("R_pard".to_string()),
                pr_id: "PR_901".to_string(),
                number: 901,
                pr_title: "Add inbox screen".to_string(),
                head_oid: "112233".to_string(),
                state: CheckSignalState::Failing,
                observed_at: "2026-12-13T06:01:00Z".to_string(),
                failed_check: None,
            }),
        ])
        .unwrap();

    let snap = engine.snapshot().unwrap();
    // 3 threads (901 combined with review alert, 902 read, 903 page 2) + 1 separate check failure = 4.
    assert_eq!(snap.inbox.len(), 4);
    let combined = snap.inbox.iter().find(|r| r.key == "901").unwrap();
    assert_eq!(combined.thread_id.as_deref(), Some("901"));
    assert_eq!(
        combined.detail.as_deref(),
        Some("Review requested by alice")
    );
    assert!(matches!(
        combined.target,
        Some(InboxTarget::PullRequest { pr_id: Some(ref id), .. }) if id == "PR_901"
    ));
    assert!(!snap.inbox.iter().find(|r| r.key == "902").unwrap().unread);
    assert!(snap.inbox.iter().any(|r| r.key == "903"));
    assert!(
        snap.inbox
            .iter()
            .any(|r| r.reason == InboxReason::CheckFailed)
    );
}

#[tokio::test]
async fn a_notifications_read_failing_on_page_two_keeps_its_cost_and_poll_interval() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.set_notifications_page_size(2);
    github.set_notifications_poll_interval(Some(120));
    for (id, minute) in [("1001", "03"), ("1002", "02"), ("1003", "01")] {
        github.put_notification(thread(
            id,
            "mention",
            "Issue",
            &format!("Thread {id}"),
            true,
            &format!("2026-12-13T00:{minute}:00Z"),
        ));
    }
    github.fail_notifications_page_once(2, GithubError::Network("connection reset".into()));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;

    let github_before = github.spent();
    let first = engine.advance(Attention::Focused).await;
    assert_eq!(first.failed.len(), 1, "the read failed on page 2");
    assert_eq!(first.failed[0].what, "notifications");
    assert_eq!(
        first.spent.rest_requests,
        github.spent().rest_requests - github_before.rest_requests,
        "page 1 was spent and counts in the Budget"
    );
    let snap = engine.snapshot().unwrap();
    assert!(snap.inbox.iter().any(|r| r.key == "1001"), "page 1 is kept");
    assert!(
        !snap.inbox.iter().any(|r| r.key == "1003"),
        "page 2 never came"
    );

    // Page 1 advertised X-Poll-Interval: 120, so the retry waits 120 s, not 60 s.
    clock.advance(60_000);
    let before_retry = github.calls_len();
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(before_retry, |c| c == "list_notifications"),
        0,
        "the advertised interval survives a failed page"
    );

    // The cursor did not move: the retry reads every page again instead of a 304.
    clock.advance(60_000);
    let retry = engine.advance(Attention::Focused).await;
    assert_eq!(retry.failed, []);
    assert_eq!(
        github.count_calls_since(before_retry, |c| c == "list_notifications"),
        2,
        "no ETag was saved from the failed read"
    );
    let snap = engine.snapshot().unwrap();
    assert!(snap.inbox.iter().any(|r| r.key == "1003"));
}

#[tokio::test]
async fn a_mark_read_without_answer_retries_after_a_restart_and_settles_once() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "401",
        "mention",
        "Issue",
        "Timeout thread",
        true,
        "2026-12-13T04:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;

    github.fail_mark_notification_read(GithubError::NoAnswer("client timeout".into()));
    engine
        .execute(Action::MarkInboxRead {
            key: "401".to_string(),
            observed_revision: "2026-12-13T04:00:00Z".to_string(),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    let row = |engine: &Engine| {
        engine
            .snapshot()
            .unwrap()
            .inbox
            .into_iter()
            .find(|r| r.key == "401")
            .unwrap()
    };
    let timed_out = row(&engine);
    assert!(!timed_out.unread, "a write without answer stays read");
    assert!(
        matches!(timed_out.write, Some(InboxWrite::Retrying { .. })),
        "{:?}",
        timed_out.write
    );
    assert!(github.notification("401").unwrap().unread);

    // The app closes before the retry and opens again: the write is still queued.
    drop(engine);
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let reopened = row(&engine);
    assert!(!reopened.unread);
    assert!(
        reopened.write.is_some(),
        "the queued write survives a restart"
    );

    for _ in 0..60 {
        clock.advance(10_000);
        engine.advance(Attention::Focused).await;
        if row(&engine).write.is_none() {
            break;
        }
    }
    let settled = row(&engine);
    assert_eq!(settled.write, None);
    assert!(!settled.unread);
    assert_eq!(
        github.count_calls_since(0, |c| c == "mark_notification_read"),
        1,
        "one PATCH reached GitHub"
    );
    assert!(!github.notification("401").unwrap().unread);
}

#[tokio::test]
async fn a_snooze_ends_exactly_at_its_deadline_and_wakes_the_engine_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "501",
        "mention",
        "Issue",
        "Snooze clock",
        true,
        "2026-12-13T05:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Background).await;

    let deadline = START.0 + 3 * 60_000;
    engine
        .execute(Action::SnoozeInbox {
            state_key: thread_state_key("501"),
            until_ms: deadline,
        })
        .unwrap();
    let visibility = |engine: &Engine| {
        engine
            .snapshot()
            .unwrap()
            .inbox
            .into_iter()
            .find(|r| r.key == "501")
            .unwrap()
            .visibility
    };

    // In the background the reads wait minutes, but the engine wakes for the deadline.
    clock.advance(60_000);
    let adv = engine.advance(Attention::Background).await;
    assert!(
        adv.next_wake.0 <= deadline,
        "next wake {} is after the deadline {deadline}",
        adv.next_wake.0
    );

    clock.advance(deadline - 1 - clock_now(&clock));
    assert_eq!(
        visibility(&engine),
        InboxVisibility::Snoozed { until_ms: deadline },
        "1 ms before the deadline it is still snoozed"
    );

    // Closed across the deadline: the first snapshot after opening already shows it.
    drop(engine);
    clock.advance(1);
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    assert_eq!(visibility(&engine), InboxVisibility::Visible);
    assert_eq!(
        github.count_calls_since(0, |c| c == "mark_notification_read"),
        0
    );
}

fn clock_now(clock: &FakeClock) -> i64 {
    use crate::clock::Clock;
    clock.now().0
}

#[tokio::test]
async fn a_snooze_after_the_year_9999_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "601",
        "mention",
        "Issue",
        "Far",
        true,
        "2026-12-13T06:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;

    for until_ms in [crate::inbox::LATEST_SNOOZE_MS + 1, i64::MAX] {
        let refused = engine.execute(Action::SnoozeInbox {
            state_key: thread_state_key("601"),
            until_ms,
        });
        assert!(
            matches!(refused, Err(ActionError::Invalid(_))),
            "{until_ms}"
        );
    }
    engine
        .execute(Action::SnoozeInbox {
            state_key: thread_state_key("601"),
            until_ms: crate::inbox::LATEST_SNOOZE_MS,
        })
        .unwrap();
    assert_eq!(
        Timestamp(crate::inbox::LATEST_SNOOZE_MS).to_iso(),
        "9999-12-31T23:59:59Z"
    );
}

#[tokio::test]
async fn rest_threads_without_node_ids_resolve_pr_and_release_subjects_and_combine_with_alerts() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    // GitHub's REST threads have no node ID: only the number or the release URL.
    github.put_notification(thread(
        "77",
        "review_requested",
        "PullRequest",
        "Add inbox screen",
        true,
        "2026-12-13T06:00:00Z",
    ));
    let mut release_thread = thread(
        "78",
        "subscribed",
        "Release",
        "v1.2.0",
        true,
        "2026-12-13T06:10:00Z",
    );
    release_thread.subject_url =
        Some("https://api.github.com/repos/kuxyy/pard/releases/555".to_string());
    github.put_notification(release_thread);
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;
    // What the PR and release Readers would have brought.
    engine
        .storage
        .cache
        .call(|c| {
            c.execute(
                "INSERT INTO pull_request (node_id, repo, number, title, author_login, state,
                                           updated_at)
                 VALUES ('PR_77', 'kuxyy/pard', 77, 'Add inbox screen', 'alice', 'open',
                         '2026-12-13T06:00:00Z')",
                [],
            )?;
            c.execute(
                "INSERT INTO release (node_id, database_id, repo, tag_name, target_commitish,
                                      name, body, draft, prerelease, author_login,
                                      author_avatar_url, created_at, updated_at, html_url)
                 VALUES ('RE_555', 555, 'kuxyy/pard', 'v1.2.0', 'main', 'v1.2.0', '', 0, 0,
                         'octo', '', '2026-12-13T06:00:00Z', '2026-12-13T06:00:00Z', '')",
                [],
            )
        })
        .unwrap();
    engine
        .ingest_inbox_inputs(vec![InboxInput::Pr(PrAlertInput::ReviewRequested {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_77".to_string(),
            number: 77,
            title: "Add inbox screen".to_string(),
            event_id: "ev-77".to_string(),
            requester_login: Some("alice".to_string()),
            observed_at: "2026-12-13T06:00:00Z".to_string(),
        })])
        .unwrap();

    let inbox = engine.snapshot().unwrap().inbox;
    assert_eq!(
        inbox
            .iter()
            .filter(|r| r.reason == InboxReason::ReviewRequested)
            .count(),
        1,
        "the thread and the M7 alert are the same occurrence: one row"
    );
    let pr_row = inbox.iter().find(|r| r.key == "77").unwrap();
    assert_eq!(pr_row.detail.as_deref(), Some("Review requested by alice"));
    assert!(matches!(
        pr_row.target,
        Some(InboxTarget::PullRequest { pr_id: Some(ref id), .. }) if id == "PR_77"
    ));
    let release_row = inbox.iter().find(|r| r.key == "78").unwrap();
    assert!(matches!(
        release_row.target,
        Some(InboxTarget::Release { ref release_id, .. }) if release_id == "RE_555"
    ));

    // Asking for one row gives the same answer as the whole projection.
    let only =
        crate::inbox::store::read_inbox(&engine.storage, clock.now(), Some(&["77".to_string()]))
            .unwrap();
    assert_eq!(only.len(), 1);
    assert_eq!(only[0].detail.as_deref(), Some("Review requested by alice"));
}

#[tokio::test]
async fn a_mark_read_confirmed_after_a_refusal_clears_the_refusal() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "301",
        "mention",
        "Issue",
        "Retry after refusal",
        true,
        "2026-12-13T03:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;

    let mark = || Action::MarkInboxRead {
        key: "301".to_string(),
        observed_revision: "2026-12-13T03:00:00Z".to_string(),
    };
    github.fail_mark_notification_read(GithubError::NotFound("thread 301".to_string()));
    engine.execute(mark()).unwrap();
    engine.advance(Attention::Focused).await;
    let row = |engine: &Engine| {
        engine
            .snapshot()
            .unwrap()
            .inbox
            .into_iter()
            .find(|r| r.key == "301")
            .unwrap()
    };
    assert!(matches!(
        row(&engine).write,
        Some(InboxWrite::Rejected { .. })
    ));

    // The user tries again and GitHub takes it.
    engine.execute(mark()).unwrap();
    engine.advance(Attention::Focused).await;
    let after = row(&engine);
    assert_eq!(after.write, None, "the earlier refusal does not come back");
    assert!(!after.unread);
    let left: i64 = engine
        .storage
        .state
        .call(|c| c.query_row("SELECT count(*) FROM write_queue", [], |r| r.get(0)))
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn check_episodes_live_in_state_and_survive_a_cache_rebuild() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    let check = |state: CheckSignalState, at: &str| {
        InboxInput::PrCheck(PrCheckAlertInput {
            repo: repo(),
            repo_id: Some("R_pard".to_string()),
            pr_id: "PR_5".to_string(),
            number: 5,
            pr_title: "Flaky".to_string(),
            head_oid: "h5".to_string(),
            state,
            observed_at: at.to_string(),
            failed_check: None,
        })
    };
    let first_key;
    {
        let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
        let first = engine
            .ingest_inbox_inputs(vec![check(
                CheckSignalState::Failing,
                "2026-12-13T01:00:00Z",
            )])
            .unwrap();
        first_key = first.inbox[0].clone();
        // The user reads the first failure (a local read, kept in state.db).
        engine
            .execute(Action::MarkInboxRead {
                key: first_key.clone(),
                observed_revision: "2026-12-13T01:00:00Z".to_string(),
            })
            .unwrap();
        engine
            .ingest_inbox_inputs(vec![check(
                CheckSignalState::Passing,
                "2026-12-13T01:10:00Z",
            )])
            .unwrap();
        let in_state: i64 = engine
            .storage
            .state
            .call(|c| c.query_row("SELECT episode FROM inbox_check_state", [], |r| r.get(0)))
            .unwrap();
        assert_eq!(in_state, 1, "the episode is kept in state.db");
    }
    std::fs::remove_file(dir.path().join("cache.db")).unwrap();

    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let again = engine
        .ingest_inbox_inputs(vec![check(
            CheckSignalState::Failing,
            "2026-12-13T02:00:00Z",
        )])
        .unwrap();
    assert_eq!(again.inbox.len(), 1);
    assert_ne!(
        again.inbox[0], first_key,
        "a failure after the rebuild is a new occurrence, not the one already read"
    );
    let row = engine
        .snapshot()
        .unwrap()
        .inbox
        .into_iter()
        .find(|r| r.key == again.inbox[0])
        .unwrap();
    assert!(row.unread, "the new failure is unread");
}

#[tokio::test]
async fn mark_done_hides_the_thread_at_once_sends_one_delete_and_never_reads_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "401",
        "author",
        "PullRequest",
        "Done thread",
        true,
        "2026-12-13T04:00:00Z",
    ));
    github.put_notification(thread(
        "402",
        "mention",
        "Issue",
        "Stays in the Inbox",
        true,
        "2026-12-13T03:50:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;

    let queued = engine
        .execute(Action::MarkInboxDone {
            key: "401".to_string(),
            observed_revision: "2026-12-13T04:00:00Z".to_string(),
        })
        .unwrap();
    assert_eq!(queued.inbox, vec!["401"]);
    // Optimistic: gone from the snapshot and from a fetch of its key before GitHub answers.
    let pending = engine.snapshot().unwrap();
    assert!(pending.inbox.iter().all(|r| r.key != "401"));
    assert!(pending.inbox.iter().any(|r| r.key == "402"));
    let fetched = engine.fetch(Entity::Inbox, &["401".to_string()]).unwrap();
    assert!(fetched.inbox.is_empty(), "a pending done drops the row");

    let before_send = github.calls_len();
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.failed.is_empty());
    assert_eq!(
        github.count_calls_since(before_send, |c| c == "mark_notification_done"),
        1,
        "DELETE /notifications/threads/:id must be sent once"
    );
    assert_eq!(
        github.count_calls_since(before_send, |c| c == "mark_notification_read"),
        0
    );
    assert_eq!(
        github.count_calls_since(before_send, |c| c == "list_notifications"),
        0,
        "a confirmed done must not trigger a confirmation GET"
    );
    assert!(github.notification("401").is_none(), "GitHub has it done");

    // Confirmed in cache.db, never read again: later polls cost nothing for it and it stays out.
    let after_confirm = github.calls_len();
    clock.advance(10 * 60_000);
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(after_confirm, |c| c == "mark_notification_done"),
        0,
        "a confirmed done is never sent again"
    );
    let settled = engine.snapshot().unwrap();
    assert!(settled.inbox.iter().all(|r| r.key != "401"));
    assert!(settled.inbox.iter().all(|r| r.write.is_none()));

    // Persists across a reopen, from cache.db, with the queue empty.
    drop(engine);
    let reopened = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let after_reopen = reopened.snapshot().unwrap();
    assert!(after_reopen.inbox.iter().all(|r| r.key != "401"));
    assert!(after_reopen.inbox.iter().any(|r| r.key == "402"));
}

#[tokio::test]
async fn a_done_thread_comes_back_only_with_newer_activity() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "411",
        "mention",
        "Issue",
        "Done, then active again",
        true,
        "2026-12-13T04:10:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;
    engine
        .execute(Action::MarkInboxDone {
            key: "411".to_string(),
            observed_revision: "2026-12-13T04:10:00Z".to_string(),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert!(engine.snapshot().unwrap().inbox.is_empty());

    // The same revision listed again stays done; a newer one is back in the Inbox.
    let same = thread(
        "411",
        "mention",
        "Issue",
        "Done, then active again",
        false,
        "2026-12-13T04:10:00Z",
    );
    crate::inbox::store::apply_notifications(&engine.storage.cache, vec![same]).unwrap();
    assert!(engine.snapshot().unwrap().inbox.is_empty());
    let newer = thread(
        "411",
        "mention",
        "Issue",
        "Done, then active again",
        true,
        "2026-12-13T04:20:00Z",
    );
    crate::inbox::store::apply_notifications(&engine.storage.cache, vec![newer]).unwrap();
    let back = engine.snapshot().unwrap();
    assert_eq!(back.inbox.len(), 1);
    assert!(back.inbox[0].unread);
}

#[tokio::test]
async fn a_refused_done_puts_the_thread_back_with_the_reason() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.put_notification(thread(
        "421",
        "mention",
        "Issue",
        "Refused done",
        true,
        "2026-12-13T04:30:00Z",
    ));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;

    github.fail_mark_notification_done(GithubError::NotFound("thread 421".to_string()));
    engine
        .execute(Action::MarkInboxDone {
            key: "421".to_string(),
            observed_revision: "2026-12-13T04:30:00Z".to_string(),
        })
        .unwrap();
    assert!(engine.snapshot().unwrap().inbox.is_empty());
    let adv = engine.advance(Attention::Focused).await;
    assert!(adv.changed.inbox.contains(&"421".to_string()));

    let back = engine.snapshot().unwrap();
    let row = back.inbox.iter().find(|r| r.key == "421").unwrap();
    assert!(row.unread, "a refused done leaves the read state as it was");
    assert!(
        matches!(&row.write, Some(InboxWrite::DoneRejected { reason }) if reason.contains("421")),
        "{:?}",
        row.write
    );

    // Done again, confirmed: the refusal leaves the queue with the row.
    engine
        .execute(Action::MarkInboxDone {
            key: "421".to_string(),
            observed_revision: "2026-12-13T04:30:00Z".to_string(),
        })
        .unwrap();
    engine.advance(Attention::Focused).await;
    assert!(engine.snapshot().unwrap().inbox.is_empty());
    assert_eq!(
        github.count_calls_since(0, |c| c == "mark_notification_done"),
        1
    );
}

#[tokio::test]
async fn mark_done_on_a_local_alert_hides_it_with_no_github_request() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine
        .ingest_inbox_inputs(vec![
            InboxInput::Run(RunAlertInput {
                repo: repo(),
                repo_id: Some("R_pard".to_string()),
                run_id: "RUN_600".to_string(),
                attempt: 1,
                workflow_name: "CI".to_string(),
                title: "CI / test".to_string(),
                branch: Some("main".to_string()),
                kind: RunAlertKind::Failed,
                observed_at: "2026-12-13T06:00:00Z".to_string(),
            }),
            InboxInput::ReleaseDraft(ReleaseDraftAlertInput {
                repo: repo(),
                repo_id: Some("R_pard".to_string()),
                release_id: "REL_6".to_string(),
                tag_name: "v0.9.0".to_string(),
                title: "v0.9.0 draft".to_string(),
                observed_at: "2026-12-13T06:01:00Z".to_string(),
            }),
        ])
        .unwrap();
    let snap = engine.snapshot().unwrap();
    let run = snap
        .inbox
        .iter()
        .find(|r| r.source == InboxSource::ActionsRun)
        .unwrap()
        .clone();
    let before = github.calls_len();

    let changed = engine
        .execute(Action::MarkInboxDone {
            key: run.key.clone(),
            observed_revision: run.revision.clone(),
        })
        .unwrap();
    assert_eq!(changed.inbox, vec![run.key.clone()]);
    let fetched = engine
        .fetch(Entity::Inbox, std::slice::from_ref(&run.key))
        .unwrap();
    assert!(fetched.inbox.is_empty(), "a done alert leaves the Inbox");
    engine.advance(Attention::Focused).await;
    assert_eq!(
        github.count_calls_since(before, |c| c.starts_with("mark_notification")),
        0,
        "a local alert is done with no GitHub request"
    );

    // Kept in state.db: survives a reopen; the other alert stays.
    drop(engine);
    let reopened = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let after = reopened.snapshot().unwrap();
    assert!(after.inbox.iter().all(|r| r.key != run.key));
    assert!(
        after
            .inbox
            .iter()
            .any(|r| r.source == InboxSource::ReleaseDraft)
    );

    let missing = reopened.execute(Action::MarkInboxDone {
        key: "alert:nope".to_string(),
        observed_revision: "2026-12-13T06:00:00Z".to_string(),
    });
    assert!(matches!(missing, Err(ActionError::Invalid(_))));
}

/// Puts `count` notification threads a minute apart, newest first; `unread(i)` says which.
fn notification_history(github: &FakeGithub, count: usize, unread: impl Fn(usize) -> bool) {
    for i in 0..count {
        let minutes_ago = u32::try_from(i).unwrap();
        github.put_notification(thread(
            &format!("{}", 5000 + i),
            "subscribed",
            "Issue",
            &format!("Thread {i}"),
            unread(i),
            &format!(
                "2026-12-12T{:02}:{:02}:00Z",
                23 - minutes_ago / 60,
                59 - minutes_ago % 60
            ),
        ));
    }
}

/// `list_notifications` calls of one first read, and what they spent.
async fn first_notifications_read(
    count: usize,
    unread: impl Fn(usize) -> bool,
) -> (usize, crate::github::Usage) {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.set_notifications_page_size(2);
    notification_history(&github, count, unread);
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock).await;
    let adv = engine.advance(Attention::Focused).await;
    assert_eq!(adv.failed, []);
    let is_list = |c: &str| c == "list_notifications";
    (
        github.count_calls_since(0, is_list),
        github.spent_since(0, is_list),
    )
}

#[tokio::test]
async fn notifications_paging_stops_after_the_recent_pages_once_a_page_has_nothing_unread() {
    // `all=true` brings the whole read history (15–30 pages on a real account), and reading it
    // all held the first Inbox for seconds. 10 pages of 2: only the newest thread is unread.
    let (calls, spent) = first_notifications_read(20, |i| i == 0).await;
    assert_eq!(
        calls, 3,
        "pages 1–3 are always read, then a read-only page ends it"
    );
    assert_eq!(spent.rest_requests, 3);

    // Unread threads on pages 1–3: page 4 is read too, and ends it with nothing unread.
    let (calls, _) = first_notifications_read(20, |i| i < 6).await;
    assert_eq!(calls, 4, "a page with unread threads asks for the next one");

    // Every thread unread: never past the hard cap.
    let (calls, _) = first_notifications_read(20, |_| true).await;
    assert_eq!(
        calls,
        usize::try_from(crate::sync::notifications::MAX_NOTIFICATION_PAGES).unwrap()
    );

    // A short history still ends at its last page.
    let (calls, _) = first_notifications_read(3, |_| false).await;
    assert_eq!(calls, 2);
}

#[tokio::test]
async fn a_bounded_notifications_read_keeps_its_etag_so_the_idle_poll_is_a_free_304() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("octo"));
    github.set_notifications_page_size(2);
    notification_history(&github, 20, |i| i == 0);
    let clock = Arc::new(FakeClock::at(START));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance(Attention::Focused).await;
    let inbox = engine.snapshot().unwrap().inbox;
    assert_eq!(inbox.len(), 6, "the 3 pages read are in the Inbox");

    clock.advance(60_000);
    let before = github.calls_len();
    let idle = engine.advance(Attention::Focused).await;
    assert_eq!(idle.failed, []);
    let is_list = |c: &str| c == "list_notifications";
    assert_eq!(
        github.count_calls_since(before, is_list),
        1,
        "only page 1 is probed"
    );
    assert_eq!(
        github.spent_since(before, is_list).rest_requests,
        0,
        "the probe is a free 304"
    );
    assert_eq!(
        engine.snapshot().unwrap().inbox,
        inbox,
        "a 304 keeps every row"
    );
}
