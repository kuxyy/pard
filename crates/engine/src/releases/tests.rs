//! End-to-end offline engine tests for Milestone 10 (Releases).

use std::sync::Arc;

use crate::clock::{Clock, FakeClock, Timestamp};
use crate::github::{CompareCommitsResult, FakeGithub, GithubError};
use crate::model::RepoRef;
use crate::releases::{
    CandidateKind, ComparisonCoverage, ComparisonRequest, DemandStatus, IncludedIssue, IncludedPr,
    LocalReleaseDraft, MilestoneCandidate, NotesRequest, ReleaseCommit, ReleaseTransition,
    ReleaseWrite, RemoteRelease, RepoMilestone, Tag, default_base_release,
};
use crate::{Action, Attention, Config, Deps, Engine, Sources};

fn repo() -> RepoRef {
    RepoRef::new("kuxyy", "pard")
}

fn make_release(
    db_id: u64,
    tag: &str,
    draft: bool,
    prerelease: bool,
    published_at: Option<&str>,
    updated_at: &str,
) -> RemoteRelease {
    RemoteRelease {
        node_id: format!("RE_{db_id}"),
        database_id: db_id,
        repo: repo(),
        tag_name: tag.to_string(),
        target_commitish: "main".to_string(),
        name: format!("Release {tag}"),
        body: format!("Notes for {tag}"),
        draft,
        prerelease,
        author_login: "kuxyy".to_string(),
        author_avatar_url: String::new(),
        created_at: updated_at.to_string(),
        published_at: published_at.map(str::to_string),
        updated_at: updated_at.to_string(),
        html_url: format!("https://github.com/kuxyy/pard/releases/tag/{tag}"),
    }
}

async fn open_engine(
    dir: &std::path::Path,
    github: Arc<FakeGithub>,
    clock: Arc<FakeClock>,
) -> Engine {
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
async fn first_release_omits_previous_tag_and_uses_reachable_history() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_tag(Tag {
        repo: repo(),
        name: "v0.1.0".into(),
        commit_oid: "aaa111".into(),
    });
    github.put_comparison(
        repo(),
        None,
        "aaa111".into(),
        CompareCommitsResult {
            commits: vec![ReleaseCommit {
                oid: "aaa111".into(),
                headline: "feat: initial release".into(),
                author_login: "kuxyy".into(),
                committed_at: "2026-12-10T10:00:00Z".into(),
            }],
            merged_prs: vec![IncludedPr {
                node_id: "PR_1".into(),
                number: 1,
                title: "Initial PR".into(),
                author_login: "kuxyy".into(),
                merged_at: "2026-12-10T10:00:00Z".into(),
                html_url: "https://github.com/kuxyy/pard/pull/1".into(),
            }],
            closed_issues: vec![IncludedIssue {
                node_id: "I_1".into(),
                number: 1,
                title: "Ship v0.1.0".into(),
                state: "closed".into(),
                html_url: "https://github.com/kuxyy/pard/issues/1".into(),
            }],
            coverage: ComparisonCoverage::Complete,
            next_cursor: None,
        },
    );
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;

    engine.advance_and_serve(Attention::Focused).await;
    let snap = engine.snapshot().unwrap();
    assert_eq!(snap.releases.len(), 0);
    assert_eq!(snap.tags.len(), 1);
    assert!(default_base_release(&snap.releases, &repo(), None, Some("v0.1.0"), None).is_none());

    // Request comparison with no base (first release) and generate notes omitting previous_tag_name.
    let req = ComparisonRequest {
        repo: repo(),
        base_tag: None,
        base_release_id: None,
        base_oid: None,
        target_ref: "v0.1.0".into(),
        target_oid: "aaa111".into(),
        milestone_id: None,
        milestone_number: None,
        page_cursor: None,
    };
    let initial = engine.request_release_comparison(req.clone());
    assert_eq!(initial.status, DemandStatus::Loading);

    engine.request_release_notes(NotesRequest {
        request_id: "notes-1".into(),
        repo: repo(),
        tag_name: "v0.1.0".into(),
        target_commitish: "aaa111".into(),
        previous_tag_name: None,
    });

    engine.advance_and_serve(Attention::Focused).await;

    let comp = engine.release_comparison(&req.key()).unwrap();
    assert_eq!(comp.status, DemandStatus::Complete);
    assert_eq!(comp.commits.len(), 1);
    assert_eq!(comp.merged_prs.len(), 1);
    assert_eq!(comp.closed_issues.len(), 1);

    let notes_calls = github.notes_calls(&repo());
    assert_eq!(notes_calls.len(), 1);
    assert_eq!(notes_calls[0].previous_tag_name, None);
    let notes = engine.release_notes().unwrap();
    assert_eq!(notes.status, DemandStatus::Complete);
    assert!(notes.notes.unwrap().body.contains("Initial release"));
}

#[tokio::test]
async fn default_base_skips_prereleases_and_drafts_and_preserves_untagged_drafts_and_unreleased_tags()
 {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_release(make_release(
        1,
        "v1.0.0",
        false,
        false,
        Some("2026-12-01T00:00:00Z"),
        "2026-12-01T00:00:00Z",
    ));
    github.put_release(make_release(
        2,
        "v1.1.0-rc.1",
        false,
        true,
        Some("2026-12-05T00:00:00Z"),
        "2026-12-05T00:00:00Z",
    ));
    // Draft without a materialized tag
    github.put_release(make_release(
        3,
        "",
        true,
        false,
        None,
        "2026-12-06T00:00:00Z",
    ));
    // Tag without a release
    github.put_tag(Tag {
        repo: repo(),
        name: "v1.1.0".into(),
        commit_oid: "bbb222".into(),
    });
    github.put_tag(Tag {
        repo: repo(),
        name: "v1.0.0".into(),
        commit_oid: "aaa111".into(),
    });

    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    let snap = engine.snapshot().unwrap();
    assert_eq!(snap.releases.len(), 3);
    assert!(
        snap.releases
            .iter()
            .any(|r| r.draft && r.tag_name.is_empty())
    );
    assert_eq!(snap.tags.len(), 2);

    // Default base for v1.1.0 must skip v1.1.0-rc.1 (prerelease) and the draft, picking v1.0.0.
    let base = default_base_release(&snap.releases, &repo(), None, Some("v1.1.0"), None).unwrap();
    assert_eq!(base.tag_name, "v1.0.0");

    // Second poll after interval gets 304 NotModified at 0 REST cost and preserves rows.
    clock.advance(11 * 60_000);
    let second = engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(second.changed.releases.len(), 0);
    assert_eq!(second.changed.tags.len(), 0);
    assert_eq!(engine.snapshot().unwrap().releases.len(), 3);
    assert_eq!(engine.snapshot().unwrap().tags.len(), 2);
}

#[tokio::test]
async fn comparison_deduplicates_links_surfaces_missing_history_and_invalidates_on_moved_tag() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_tag(Tag {
        repo: repo(),
        name: "v1.0.0".into(),
        commit_oid: "oid_base".into(),
    });
    github.put_tag(Tag {
        repo: repo(),
        name: "v1.1.0".into(),
        commit_oid: "oid_v1".into(),
    });
    github.put_comparison(
        repo(),
        Some("oid_base".into()),
        "oid_v1".into(),
        CompareCommitsResult {
            commits: vec![
                ReleaseCommit {
                    oid: "c1".into(),
                    headline: "commit 1".into(),
                    author_login: "kuxyy".into(),
                    committed_at: "2026-12-10T10:00:00Z".into(),
                },
                ReleaseCommit {
                    oid: "c2".into(),
                    headline: "commit 2".into(),
                    author_login: "kuxyy".into(),
                    committed_at: "2026-12-10T11:00:00Z".into(),
                },
            ],
            // Duplicate PRs and issues across commits
            merged_prs: vec![
                IncludedPr {
                    node_id: "PR_10".into(),
                    number: 10,
                    title: "Feature A".into(),
                    author_login: "kuxyy".into(),
                    merged_at: "2026-12-10T11:00:00Z".into(),
                    html_url: "https://github.com/kuxyy/pard/pull/10".into(),
                },
                IncludedPr {
                    node_id: "PR_10".into(),
                    number: 10,
                    title: "Feature A".into(),
                    author_login: "kuxyy".into(),
                    merged_at: "2026-12-10T11:00:00Z".into(),
                    html_url: "https://github.com/kuxyy/pard/pull/10".into(),
                },
            ],
            closed_issues: vec![
                IncludedIssue {
                    node_id: "I_42".into(),
                    number: 42,
                    title: "Bug 42".into(),
                    state: "closed".into(),
                    html_url: "https://github.com/kuxyy/pard/issues/42".into(),
                },
                IncludedIssue {
                    node_id: "I_42".into(),
                    number: 42,
                    title: "Bug 42".into(),
                    state: "closed".into(),
                    html_url: "https://github.com/kuxyy/pard/issues/42".into(),
                },
            ],
            coverage: ComparisonCoverage::Complete,
            next_cursor: None,
        },
    );

    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    let req = ComparisonRequest {
        repo: repo(),
        base_tag: Some("v1.0.0".into()),
        base_release_id: None,
        base_oid: Some("oid_base".into()),
        target_ref: "v1.1.0".into(),
        target_oid: "oid_v1".into(),
        milestone_id: None,
        milestone_number: None,
        page_cursor: None,
    };
    engine.request_release_comparison(req.clone());
    engine.advance_and_serve(Attention::Focused).await;

    let comp = engine.release_comparison(&req.key()).unwrap();
    assert_eq!(
        comp.merged_prs.len(),
        1,
        "PRs deduplicated by stable node_id"
    );
    assert_eq!(
        comp.closed_issues.len(),
        1,
        "issues deduplicated by stable node_id"
    );

    // Move tag v1.1.0 to a new commit OID whose history is missing on GitHub.
    github.put_tag(Tag {
        repo: repo(),
        name: "v1.1.0".into(),
        commit_oid: "oid_v2_missing".into(),
    });
    clock.advance(11 * 60_000);
    engine.advance_and_serve(Attention::Focused).await;

    // Old cached comparison for oid_v1 was invalidated when tag moved!
    assert!(engine.release_comparison(&req.key()).is_none());

    // Request comparison for the new moved OID (no history seeded -> Incomplete coverage).
    let moved_req = ComparisonRequest {
        target_oid: "oid_v2_missing".into(),
        ..req
    };
    engine.request_release_comparison(moved_req.clone());
    engine.advance_and_serve(Attention::Focused).await;
    let moved_comp = engine.release_comparison(&moved_req.key()).unwrap();
    assert!(matches!(
        moved_comp.coverage,
        ComparisonCoverage::Incomplete { .. }
    ));
}

#[tokio::test]
async fn milestone_unmerged_work_stays_separate_from_included_commits_and_requires_explicit_target()
{
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_milestone(RepoMilestone {
        node_id: "MI_1".into(),
        repo: repo(),
        number: 1,
        title: "v2.0.0".into(),
        description: "Next release".into(),
        state: "open".into(),
        due_on: None,
        open_issues: 1,
        closed_issues: 1,
        updated_at: "2026-12-10T10:00:00Z".into(),
    });
    github.put_milestone_candidates(
        repo(),
        1,
        vec![
            MilestoneCandidate {
                node_id: "PR_99".into(),
                number: 99,
                title: "Unmerged feature".into(),
                kind: CandidateKind::PullRequest,
                state: "open".into(),
                merged: false,
                html_url: "https://github.com/kuxyy/pard/pull/99".into(),
            },
            MilestoneCandidate {
                node_id: "I_50".into(),
                number: 50,
                title: "Open issue in milestone".into(),
                kind: CandidateKind::Issue,
                state: "open".into(),
                merged: false,
                html_url: "https://github.com/kuxyy/pard/issues/50".into(),
            },
        ],
    );
    github.put_comparison(
        repo(),
        None,
        "sha_main".into(),
        CompareCommitsResult {
            commits: vec![ReleaseCommit {
                oid: "sha_main".into(),
                headline: "merged commit".into(),
                author_login: "kuxyy".into(),
                committed_at: "2026-12-10T10:00:00Z".into(),
            }],
            merged_prs: vec![],
            closed_issues: vec![],
            coverage: ComparisonCoverage::Complete,
            next_cursor: None,
        },
    );

    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    // Creating a draft without explicit target_commitish is rejected (never inferred from milestone title).
    let err = engine.execute(Action::CreateReleaseDraft {
        temporary_id: "draft-release-1".into(),
        repo: repo(),
        tag_name: "v2.0.0".into(),
        target_commitish: "   ".into(),
        name: "v2.0.0".into(),
        body: String::new(),
        prerelease: false,
    });
    assert!(err.is_err());

    let req = ComparisonRequest {
        repo: repo(),
        base_tag: None,
        base_release_id: None,
        base_oid: None,
        target_ref: "main".into(),
        target_oid: "sha_main".into(),
        milestone_id: Some("MI_1".into()),
        milestone_number: Some(1),
        page_cursor: None,
    };
    engine.request_release_comparison(req.clone());
    engine.advance_and_serve(Attention::Focused).await;

    let comp = engine.release_comparison(&req.key()).unwrap();
    assert!(
        comp.merged_prs.is_empty(),
        "unmerged PR must not appear in merged_prs"
    );
    assert!(
        comp.closed_issues.is_empty(),
        "open issue must not appear in closed_issues"
    );
    assert_eq!(comp.milestone_candidates.len(), 2);
    assert!(!comp.milestone_candidates[0].merged);
}

#[tokio::test]
async fn delayed_notes_response_for_changed_selection_is_discarded_and_preserves_manual_edits() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = Arc::new(open_engine(dir.path(), github.clone(), clock.clone()).await);

    // Save manual draft edits in state.db.
    engine
        .save_local_release_draft(LocalReleaseDraft {
            draft_id: "composer".into(),
            repo: repo(),
            tag_name: "v1.0.0".into(),
            target_commitish: "main".into(),
            name: "My manual title".into(),
            body: "My manual notes".into(),
            prerelease: false,
            base_tag: None,
            milestone_id: None,
            saved_at: String::new(),
        })
        .unwrap();

    // Pause the first generate-notes call while it is genuinely in flight.
    let (entered, release) = github.pause_next_notes_generation(repo());
    engine.request_release_notes(NotesRequest {
        request_id: "req-old".into(),
        repo: repo(),
        tag_name: "v1.0.0".into(),
        target_commitish: "main".into(),
        previous_tag_name: None,
    });
    let adv_handle = tokio::spawn({
        let engine = engine.clone();
        async move { engine.advance_and_serve(Attention::Focused).await }
    });

    // Once req-old is in flight, change selection to req-new, then let req-old finish late.
    entered.await.unwrap();
    engine.request_release_notes(NotesRequest {
        request_id: "req-new".into(),
        repo: repo(),
        tag_name: "v1.1.0".into(),
        target_commitish: "main".into(),
        previous_tag_name: Some("v1.0.0".into()),
    });
    let _ = release.send(());
    let adv1 = adv_handle.await.unwrap();

    // Late response for req-old was genuinely received by FakeGithub and discarded by the engine.
    assert_eq!(github.notes_calls(&repo()).len(), 1);
    assert_eq!(github.notes_calls(&repo())[0].tag_name, "v1.0.0");
    assert!(
        !adv1.changed.release_notes.contains(&"req-old".to_string()),
        "discarded late notes response must not emit a change for req-old"
    );
    let mid = engine.release_notes().unwrap();
    assert_eq!(mid.request_id, "req-new");
    assert_eq!(mid.status, DemandStatus::Loading);
    assert!(mid.notes.is_none());

    // Next advance fulfills req-new; manual edits remain untouched.
    let adv2 = engine.advance_and_serve(Attention::Focused).await;
    assert!(adv2.changed.release_notes.contains(&"req-new".to_string()));
    let final_notes = engine.release_notes().unwrap();
    assert_eq!(final_notes.request_id, "req-new");
    assert_eq!(final_notes.status, DemandStatus::Complete);
    assert_eq!(final_notes.notes.unwrap().tag_name, "v1.1.0");

    let saved = engine
        .local_release_draft(&repo(), "composer")
        .unwrap()
        .unwrap();
    assert_eq!(saved.name, "My manual title");
    assert_eq!(saved.body, "My manual notes");
}

#[tokio::test]
async fn single_release_id_through_publication_no_confirmation_get_and_emits_m8_transitions() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    // 1. Create remote draft.
    engine
        .execute(Action::CreateReleaseDraft {
            temporary_id: "draft-release-1".into(),
            repo: repo(),
            tag_name: "v1.0.0".into(),
            target_commitish: "main".into(),
            name: "v1.0.0".into(),
            body: "Initial body".into(),
            prerelease: false,
        })
        .unwrap();
    let before_confirm = engine.snapshot().unwrap();
    assert_eq!(before_confirm.releases.len(), 1);
    assert_eq!(
        before_confirm.releases[0].write,
        Some(ReleaseWrite::Pending)
    );

    let adv_create = engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(adv_create.changed.created_releases.len(), 1);
    let real_id = adv_create.changed.created_releases[0].node_id.clone();
    assert!(
        adv_create
            .changed
            .release_transitions
            .iter()
            .any(|t| matches!(
                t,
                ReleaseTransition::DraftCreated { release_id, .. } if release_id == &real_id
            ))
    );

    // 2. Edit only the body (patch must carry only `body: Some(...)`).
    clock.advance(2_000);
    engine
        .execute(Action::EditReleaseDraft {
            release_id: real_id.clone(),
            tag_name: None,
            target_commitish: None,
            name: None,
            body: Some("Edited body".into()),
            prerelease: None,
        })
        .unwrap();
    let _adv_edit = engine.advance_and_serve(Attention::Focused).await;
    let patches = github.release_patch_calls(&repo());
    assert_eq!(patches.len(), 1);
    assert_eq!(patches[0].body.as_deref(), Some("Edited body"));
    assert!(patches[0].name.is_none());
    assert!(patches[0].tag_name.is_none());
    assert!(patches[0].draft.is_none());

    // 3. Publish the SAME release ID.
    let draft = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == real_id)
        .unwrap();
    assert!(draft.draft);
    clock.advance(2_000);
    engine
        .execute(Action::PublishRelease {
            release_id: real_id.clone(),
            reviewed_revision: draft.updated_at.clone(),
            expected_target_oid: None,
        })
        .unwrap();

    // Before confirmation, `draft` MUST remain true (never shown published before confirmed!).
    let publishing = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == real_id)
        .unwrap();
    assert!(publishing.draft);
    assert_eq!(publishing.write, Some(ReleaseWrite::Publishing));

    let adv_pub = engine.advance_and_serve(Attention::Focused).await;
    let published = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == real_id)
        .unwrap();
    assert!(!published.draft);
    assert!(published.published_at.is_some());
    assert!(published.write.is_none());

    // Single release ID through publication, DraftCreated -> Published transition emitted for M8.
    assert_eq!(github.remote_releases(&repo()).len(), 1);
    assert_eq!(github.remote_releases(&repo())[0].node_id, real_id);
    assert!(adv_pub.changed.release_transitions.iter().any(|t| matches!(
        t,
        ReleaseTransition::Published { release_id, .. } if release_id == &real_id
    )));

    // No confirmation GET after success!
    assert!(
        !github.calls().contains(&"get_release"),
        "confirmed release create/edit/publish must never trigger a confirmation GET"
    );
}

#[tokio::test]
async fn refused_edit_retains_unsent_text_across_restart_and_conflict_blocks_publish() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_release(make_release(
        10,
        "v1.0.0",
        true,
        false,
        None,
        "2026-12-10T10:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    {
        let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
        engine.advance_and_serve(Attention::Focused).await;

        // Refused edit keeps unsent text in state.db across restart.
        github.fail_next_writes(vec![GithubError::Unexpected(
            "422 validation failed".into(),
        )]);
        engine
            .execute(Action::EditReleaseDraft {
                release_id: "RE_10".into(),
                tag_name: None,
                target_commitish: None,
                name: None,
                body: Some("Unsent draft text".into()),
                prerelease: None,
            })
            .unwrap();
        engine.advance_and_serve(Attention::Focused).await;

        let rel = engine
            .snapshot()
            .unwrap()
            .releases
            .into_iter()
            .find(|r| r.node_id == "RE_10")
            .unwrap();
        assert!(matches!(rel.write, Some(ReleaseWrite::Rejected { .. })));
    }

    // Reopen after restart: unsent draft text is still preserved in state.db!
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let saved = engine
        .local_release_draft(&repo(), "RE_10")
        .unwrap()
        .unwrap();
    assert_eq!(saved.body, "Unsent draft text");

    // Simulate conflicting remote edit: queue local edit, then remote changes before send.
    engine
        .execute(Action::EditReleaseDraft {
            release_id: "RE_10".into(),
            tag_name: None,
            target_commitish: None,
            name: Some("Local title".into()),
            body: None,
            prerelease: None,
        })
        .unwrap();

    // Remote edits the same draft title while local edit is queued.
    let mut remote_changed = make_release(10, "v1.0.0", true, false, None, "2026-12-10T12:00:00Z");
    remote_changed.name = "Remote title".into();
    github.put_release(remote_changed);
    // Sync cache with remote change first by advancing past release reader interval after conflict check:
    // Directly simulate remote edit arriving in cache before send by advancing releases reader in a separate step:
    // Actually `advance` runs writes first, so let's seed cache via a fresh read before queuing:
    let _ = engine.advance_and_serve(Attention::Focused).await;

    // Now test clean conflict: cache has "Remote title" at 12:00, we queue an edit based on stale "Local title"
    // by updating remote + syncing cache, while another edit was already queued.
    let mut remote_v3 = make_release(10, "v1.0.0", true, false, None, "2026-12-10T14:00:00Z");
    remote_v3.name = "Remote title v3".into();
    github.put_release(remote_v3);
    clock.advance(11 * 60_000);
    engine.advance_and_serve(Attention::Focused).await;
    let current = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == "RE_10")
        .unwrap();
    assert_eq!(current.name, "Remote title v3");

    // Queue an edit on RE_10 while offline. Remote changes while it waits; the retry fails again,
    // so the reader that follows in the same advance makes the remote edit known before the next
    // send. GitHub has no precondition on release PATCH, so only a known edit can conflict.
    github.fail_next_writes(vec![
        GithubError::Network("offline".into()),
        GithubError::Network("offline".into()),
    ]);
    engine
        .execute(Action::EditReleaseDraft {
            release_id: "RE_10".into(),
            tag_name: None,
            target_commitish: None,
            name: Some("My conflicting local title".into()),
            body: None,
            prerelease: None,
        })
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;

    let mut remote_v4 = make_release(10, "v1.0.0", true, false, None, "2026-12-10T15:00:00Z");
    remote_v4.name = "Someone else edited on GitHub".into();
    github.put_release(remote_v4);
    clock.advance(11 * 60_000);
    engine.advance_and_serve(Attention::Focused).await;
    clock.advance(11 * 60_000);
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        github.remote_releases(&repo())[0].name,
        "Someone else edited on GitHub",
        "a known conflicting remote edit is never overwritten"
    );

    let conflicted = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == "RE_10")
        .unwrap();
    match &conflicted.write {
        Some(ReleaseWrite::Conflict(c)) => {
            assert_eq!(c.remote_name, "Someone else edited on GitHub");
            assert_eq!(c.local_name, "My conflicting local title");
        }
        other => panic!("expected Conflict with both versions, got {other:?}"),
    }

    // Publish must be blocked while conflict is unresolved!
    let pub_res = engine.execute(Action::PublishRelease {
        release_id: "RE_10".into(),
        reviewed_revision: conflicted.updated_at.clone(),
        expected_target_oid: None,
    });
    assert!(pub_res.is_err());
}

#[tokio::test]
async fn lost_create_and_lost_publish_reconcile_across_restart_without_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));

    // 1. Lost create (NoAnswer after GitHub actually created the draft).
    {
        let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
        engine.advance_and_serve(Attention::Focused).await;
        github.lose_next_answers(1);
        engine
            .execute(Action::CreateReleaseDraft {
                temporary_id: "draft-release-1".into(),
                repo: repo(),
                tag_name: "v3.0.0".into(),
                target_commitish: "main".into(),
                name: "v3.0.0".into(),
                body: "Lost create body".into(),
                prerelease: false,
            })
            .unwrap();
        engine.advance_and_serve(Attention::Focused).await;
        let rel = engine.snapshot().unwrap().releases.pop().unwrap();
        assert!(matches!(rel.write, Some(ReleaseWrite::Unconfirmed { .. })));
    }

    // Restart engine and advance past reconcile wait -> finds exact draft, confirms without duplicate!
    clock.advance(6_000);
    let real_id = {
        let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
        let adv = engine.advance_and_serve(Attention::Focused).await;
        assert_eq!(github.remote_releases(&repo()).len(), 1);
        assert_eq!(adv.changed.created_releases.len(), 1);
        let id = adv.changed.created_releases[0].node_id.clone();

        // 2. Lost publish (NoAnswer after GitHub actually published the release).
        let draft = engine
            .snapshot()
            .unwrap()
            .releases
            .into_iter()
            .find(|r| r.node_id == id)
            .unwrap();
        github.lose_next_answers(1);
        engine
            .execute(Action::PublishRelease {
                release_id: id.clone(),
                reviewed_revision: draft.updated_at.clone(),
                expected_target_oid: None,
            })
            .unwrap();
        engine.advance_and_serve(Attention::Focused).await;
        id
    };

    // Restart engine and advance past reconcile wait -> reconciles by release ID and confirms Published!
    clock.advance(6_000);
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let adv = engine.advance_and_serve(Attention::Focused).await;
    let published = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == real_id)
        .unwrap();
    assert!(!published.draft);
    assert!(published.write.is_none());
    assert!(adv.changed.release_transitions.iter().any(|t| matches!(
        t,
        ReleaseTransition::Published { release_id, .. } if release_id == &real_id
    )));
    assert_eq!(github.remote_releases(&repo()).len(), 1);
}

#[tokio::test]
async fn target_drift_blocks_publish_and_cache_rebuild_preserves_local_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_tag(Tag {
        repo: repo(),
        name: "v4.0.0".into(),
        commit_oid: "oid_new".into(),
    });
    github.put_release(make_release(
        40,
        "v4.0.0",
        true,
        false,
        None,
        "2026-12-10T10:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    {
        let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
        engine.advance_and_serve(Attention::Focused).await;

        // Save a local draft in state.db.
        engine
            .save_local_release_draft(LocalReleaseDraft {
                draft_id: "RE_40".into(),
                repo: repo(),
                tag_name: "v4.0.0".into(),
                target_commitish: "oid_old".into(),
                name: "v4.0.0".into(),
                body: "Local notes survive cache rebuild".into(),
                prerelease: false,
                base_tag: None,
                milestone_id: None,
                saved_at: String::new(),
            })
            .unwrap();

        // Publish with stale expected_target_oid -> blocked due to target drift!
        let err = engine.execute(Action::PublishRelease {
            release_id: "RE_40".into(),
            reviewed_revision: "2026-12-10T10:00:00Z".into(),
            expected_target_oid: Some("oid_old".into()),
        });
        assert!(err.is_err());
    }

    // Delete cache.db completely and reopen Engine: state.db local draft survives!
    std::fs::remove_file(dir.path().join("cache.db")).unwrap();
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    let saved = engine
        .local_release_draft(&repo(), "RE_40")
        .unwrap()
        .unwrap();
    assert_eq!(saved.body, "Local notes survive cache rebuild");
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(engine.snapshot().unwrap().releases.len(), 1);
}

// --- M10 → M8: release transitions reach the Inbox ---

/// Past the focused release read interval (`LINKS_FOCUSED_MS`, 10 minutes).
const NEXT_RELEASE_READ_MS: i64 = 11 * 60_000;

fn release_alerts(engine: &Engine) -> Vec<crate::inbox::InboxItem> {
    engine
        .snapshot()
        .unwrap()
        .inbox
        .into_iter()
        .filter(|i| i.source == crate::inbox::InboxSource::ReleaseDraft)
        .collect()
}

fn release_target(item: &crate::inbox::InboxItem) -> Option<(&str, &str)> {
    match item.target.as_ref()? {
        crate::inbox::InboxTarget::Release {
            release_id,
            tag_name,
            ..
        } => Some((release_id.as_str(), tag_name.as_str())),
        _ => None,
    }
}

#[tokio::test]
async fn a_draft_read_raises_one_inbox_alert_that_an_edit_keeps_read_and_publication_retires() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_release(make_release(
        1,
        "v0.9.0",
        false,
        false,
        Some("2026-12-01T10:00:00Z"),
        "2026-12-01T10:00:00Z",
    ));
    github.put_release(make_release(
        2,
        "v1.0.0",
        true,
        false,
        None,
        "2026-12-10T10:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;

    // First read: only the draft raises an alert, aimed at its release.
    let first = engine.advance_and_serve(Attention::Focused).await;
    let alerts = release_alerts(&engine);
    assert_eq!(alerts.len(), 1, "one alert per draft, none for published");
    let alert = alerts[0].clone();
    assert_eq!(release_target(&alert), Some(("RE_2", "v1.0.0")));
    assert_eq!(alert.title, "Release v1.0.0");
    assert!(alert.unread);
    assert!(first.changed.inbox.contains(&alert.key));

    // Read it, then the draft is edited on GitHub: same row, new title, still read.
    engine
        .execute(Action::MarkInboxRead {
            key: alert.key.clone(),
            observed_revision: alert.revision.clone(),
        })
        .unwrap();
    let mut edited = make_release(2, "v1.0.0", true, false, None, "2026-12-11T10:00:00Z");
    edited.name = "Big one".into();
    github.put_release(edited);
    clock.advance(NEXT_RELEASE_READ_MS);
    engine.advance_and_serve(Attention::Focused).await;
    let alerts = release_alerts(&engine);
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].key, alert.key);
    assert_eq!(alerts[0].title, "Big one");
    assert_eq!(alerts[0].event_time, alert.event_time, "first observation");
    assert!(!alerts[0].unread, "an edit does not bring the draft back");

    // Published on GitHub: the alert is retired and the UI hears about it.
    github.put_release(make_release(
        2,
        "v1.0.0",
        false,
        false,
        Some("2026-12-12T10:00:00Z"),
        "2026-12-12T10:00:00Z",
    ));
    clock.advance(NEXT_RELEASE_READ_MS);
    let published = engine.advance_and_serve(Attention::Focused).await;
    assert!(release_alerts(&engine).is_empty());
    assert!(published.changed.inbox.contains(&alert.key));
}

#[tokio::test]
async fn a_draft_deleted_on_github_retires_its_inbox_alert() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_release(make_release(
        3,
        "v2.0.0",
        true,
        false,
        None,
        "2026-12-10T10:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;
    let key = release_alerts(&engine)[0].key.clone();

    github.delete_release(&repo(), 3);
    clock.advance(NEXT_RELEASE_READ_MS);
    let deleted = engine.advance_and_serve(Attention::Focused).await;
    assert!(release_alerts(&engine).is_empty());
    assert!(deleted.changed.inbox.contains(&key));
}

#[tokio::test]
async fn a_draft_created_and_published_in_pard_raises_then_retires_its_inbox_alert() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    engine
        .execute(Action::CreateReleaseDraft {
            temporary_id: "draft-release-9".into(),
            repo: repo(),
            tag_name: "v3.0.0".into(),
            target_commitish: "main".into(),
            name: String::new(),
            body: "Body".into(),
            prerelease: false,
        })
        .unwrap();
    assert!(
        release_alerts(&engine).is_empty(),
        "an unconfirmed draft has no release ID to point at"
    );
    let created = engine.advance_and_serve(Attention::Focused).await;
    let real_id = created.changed.created_releases[0].node_id.clone();
    let alerts = release_alerts(&engine);
    assert_eq!(alerts.len(), 1);
    assert_eq!(
        release_target(&alerts[0]),
        Some((real_id.as_str(), "v3.0.0"))
    );
    assert_eq!(
        alerts[0].title, "v3.0.0",
        "an unnamed draft is titled by its tag"
    );

    let draft = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == real_id)
        .unwrap();
    clock.advance(2_000);
    engine
        .execute(Action::PublishRelease {
            release_id: real_id.clone(),
            reviewed_revision: draft.updated_at,
            expected_target_oid: None,
        })
        .unwrap();
    let published = engine.advance_and_serve(Attention::Focused).await;
    assert!(release_alerts(&engine).is_empty());
    assert!(published.changed.inbox.contains(&alerts[0].key));
}

#[tokio::test]
async fn colliding_or_ambiguous_lost_create_preserves_local_draft_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    // Case 1: Collision — an existing release already occupies tag v3.1.0 with different content.
    let mut existing = make_release(
        31,
        "v3.1.0",
        false,
        false,
        Some("2026-12-10T09:00:00Z"),
        "2026-12-10T09:00:00Z",
    );
    existing.body = "Existing published notes".into();
    github.put_release(existing);

    github.lose_next_answers(1);
    engine
        .execute(Action::CreateReleaseDraft {
            temporary_id: "draft-release-collision".into(),
            repo: repo(),
            tag_name: "v3.1.0".into(),
            target_commitish: "main".into(),
            name: "My new draft".into(),
            body: "My local collision body".into(),
            prerelease: false,
        })
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;

    clock.advance(6_000);
    engine.advance_and_serve(Attention::Focused).await;

    // Existing remote release is untouched; local draft is preserved in state.db and marked Rejected.
    let remote_existing = github
        .remote_releases(&repo())
        .into_iter()
        .find(|r| r.database_id == 31)
        .unwrap();
    assert_eq!(remote_existing.body, "Existing published notes");
    let snap = engine.snapshot().unwrap();
    let collided = snap
        .releases
        .iter()
        .find(|r| r.node_id == "draft-release-collision")
        .unwrap();
    match &collided.write {
        Some(ReleaseWrite::Rejected { reason }) => {
            assert!(
                reason.contains("Collision"),
                "expected collision reason, got {reason}"
            );
        }
        other => panic!("expected Rejected collision, got {other:?}"),
    }
    let saved_local = engine
        .local_release_draft(&repo(), "draft-release-collision")
        .unwrap()
        .unwrap();
    assert_eq!(saved_local.body, "My local collision body");

    // Case 2: Ambiguous match — two identical remote drafts match tag v3.2.0.
    let mut dup1 = make_release(32, "v3.2.0", true, false, None, "2026-12-10T10:00:00Z");
    dup1.name = "Dup draft".into();
    dup1.body = "Same body".into();
    github.put_release(dup1);

    github.lose_next_answers(1);
    engine
        .execute(Action::CreateReleaseDraft {
            temporary_id: "draft-release-ambiguous".into(),
            repo: repo(),
            tag_name: "v3.2.0".into(),
            target_commitish: "main".into(),
            name: "Dup draft".into(),
            body: "Same body".into(),
            prerelease: false,
        })
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;

    // Now two identical drafts exist remotely (32 and the created one whose answer was lost).
    clock.advance(6_000);
    engine.advance_and_serve(Attention::Focused).await;

    let snap2 = engine.snapshot().unwrap();
    let ambiguous = snap2
        .releases
        .iter()
        .find(|r| r.node_id == "draft-release-ambiguous")
        .unwrap();
    match &ambiguous.write {
        Some(ReleaseWrite::Rejected { reason }) => {
            assert!(
                reason.contains("Ambiguous"),
                "expected ambiguous reconciliation reason, got {reason}"
            );
        }
        other => panic!("expected Rejected ambiguous, got {other:?}"),
    }
    let saved_ambig = engine
        .local_release_draft(&repo(), "draft-release-ambiguous")
        .unwrap()
        .unwrap();
    assert_eq!(saved_ambig.body, "Same body");
}

#[tokio::test]
async fn edits_and_publish_queued_against_temporary_id_rebind_and_preserve_single_identity() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    // Queue create, edit, and publish back-to-back against the temporary ID before any advance.
    let temp_id = "draft-release-temp";
    engine
        .execute(Action::CreateReleaseDraft {
            temporary_id: temp_id.into(),
            repo: repo(),
            tag_name: "v5.0.0".into(),
            target_commitish: "main".into(),
            name: "Initial draft".into(),
            body: "Initial body".into(),
            prerelease: false,
        })
        .unwrap();
    engine
        .execute(Action::EditReleaseDraft {
            release_id: temp_id.into(),
            tag_name: None,
            target_commitish: None,
            name: Some("Edited title".into()),
            body: Some("Edited body".into()),
            prerelease: None,
        })
        .unwrap();
    engine
        .execute(Action::PublishRelease {
            release_id: temp_id.into(),
            reviewed_revision: temp_id.into(),
            expected_target_oid: None,
        })
        .unwrap();

    // Before settlement, the overlay reflects the edit while keeping draft=true.
    let before = engine.snapshot().unwrap();
    assert_eq!(before.releases.len(), 1);
    assert_eq!(before.releases[0].node_id, temp_id);
    assert!(before.releases[0].draft);
    assert_eq!(before.releases[0].name, "Edited title");
    assert_eq!(before.releases[0].body, "Edited body");
    assert_eq!(before.releases[0].write, Some(ReleaseWrite::Publishing));

    // Drain the queued chain (create -> rebound edit -> rebound publish).
    for _ in 0..3 {
        clock.advance(2_000);
        let adv = engine.advance_and_serve(Attention::Focused).await;
        assert!(adv.failed.is_empty());
    }

    // Single remote release ID through create, edit, and publish.
    let remotes = github.remote_releases(&repo());
    assert_eq!(remotes.len(), 1);
    let real_id = remotes[0].node_id.clone();
    assert!(!remotes[0].draft);
    assert_eq!(remotes[0].name, "Edited title");
    assert_eq!(remotes[0].body, "Edited body");

    // Patches were sent in order: edit first (draft: None), publish second (draft: Some(false)).
    let patches = github.release_patch_calls(&repo());
    assert_eq!(patches.len(), 2);
    assert_eq!(patches[0].database_id, remotes[0].database_id);
    assert_eq!(patches[0].body.as_deref(), Some("Edited body"));
    assert_eq!(patches[0].draft, None);
    assert_eq!(patches[1].database_id, remotes[0].database_id);
    assert_eq!(patches[1].draft, Some(false));

    // Local cache matches, no confirmation GET, and draft inbox alert is retired.
    let after = engine.snapshot().unwrap();
    assert_eq!(after.releases.len(), 1);
    assert_eq!(after.releases[0].node_id, real_id);
    assert!(!after.releases[0].draft);
    assert!(after.releases[0].write.is_none());
    assert!(release_alerts(&engine).is_empty());
    assert!(!github.calls().contains(&"get_release"));
}

fn release_by_id(engine: &Engine, node_id: &str) -> Option<crate::releases::Release> {
    engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == node_id)
}

#[tokio::test]
async fn editing_a_draft_whose_create_was_refused_creates_it_again_with_the_new_text() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    github.fail_next_writes(vec![GithubError::Unexpected(
        "422 tag_name is invalid".into(),
    )]);
    engine
        .execute(Action::CreateReleaseDraft {
            temporary_id: "draft-release-again".into(),
            repo: repo(),
            tag_name: "v4.0.0".into(),
            target_commitish: "main".into(),
            name: "v4.0.0".into(),
            body: "First text".into(),
            prerelease: false,
        })
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;
    let refused = release_by_id(&engine, "draft-release-again").unwrap();
    assert!(matches!(refused.write, Some(ReleaseWrite::Rejected { .. })));

    engine
        .execute(Action::EditReleaseDraft {
            release_id: "draft-release-again".into(),
            tag_name: None,
            target_commitish: None,
            name: None,
            body: Some("Second text".into()),
            prerelease: None,
        })
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;

    let remote = github.remote_releases(&repo());
    assert_eq!(
        remote.len(),
        1,
        "the draft is created once, with the new text"
    );
    assert_eq!(
        (remote[0].body.as_str(), remote[0].draft),
        ("Second text", true)
    );
    assert!(
        github.release_patch_calls(&repo()).is_empty(),
        "nothing is patched on a release GitHub never created"
    );
    assert!(release_by_id(&engine, "draft-release-again").is_none());
    let created = release_by_id(&engine, &remote[0].node_id).unwrap();
    assert_eq!(created.body, "Second text");
}

#[tokio::test]
async fn a_refused_edit_hands_its_base_to_the_edit_queued_on_top_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_release(make_release(
        20,
        "v2.0.0",
        true,
        false,
        None,
        "2026-12-10T10:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    github.fail_next_writes(vec![GithubError::Unexpected(
        "422 validation failed".into(),
    )]);
    for name in ["First try", "Second try"] {
        engine
            .execute(Action::EditReleaseDraft {
                release_id: "RE_20".into(),
                tag_name: None,
                target_commitish: None,
                name: Some(name.into()),
                body: None,
                prerelease: None,
            })
            .unwrap();
    }
    engine.advance_and_serve(Attention::Focused).await;

    assert_eq!(
        github.remote_releases(&repo())[0].name,
        "Second try",
        "the second edit is not a conflict with the refused first one"
    );
    let patched: Vec<Option<String>> = github
        .release_patch_calls(&repo())
        .into_iter()
        .map(|p| p.name)
        .collect();
    assert_eq!(patched, [Some("Second try".to_string())]);

    // Once the later edit confirms, the earlier refusal leaves the queue and does not linger as a
    // false conflict or block publishing.
    let shown = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == "RE_20")
        .unwrap();
    assert_eq!(shown.name, "Second try");
    assert_eq!(shown.write, None);
    engine
        .execute(Action::PublishRelease {
            release_id: "RE_20".into(),
            reviewed_revision: shown.updated_at,
            expected_target_oid: None,
        })
        .unwrap();
}

#[tokio::test]
async fn a_non_conflict_refusal_stays_rejected_when_the_remote_draft_later_changes() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_release(make_release(
        21,
        "v2.1.0",
        true,
        false,
        None,
        "2026-12-10T10:00:00Z",
    ));
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    github.fail_next_writes(vec![GithubError::Unexpected(
        "422 validation failed".into(),
    )]);
    engine
        .execute(Action::EditReleaseDraft {
            release_id: "RE_21".into(),
            tag_name: None,
            target_commitish: None,
            name: Some("Bad local title".into()),
            body: None,
            prerelease: None,
        })
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;

    // Someone else updates the same draft remotely and pard reads the change.
    let mut remote_changed = make_release(21, "v2.1.0", true, false, None, "2026-12-10T12:00:00Z");
    remote_changed.name = "Remote title".into();
    github.put_release(remote_changed);
    clock.advance(11 * 60_000);
    engine.advance_and_serve(Attention::Focused).await;

    let shown = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.node_id == "RE_21")
        .unwrap();
    assert_eq!(shown.name, "Remote title");
    match shown.write {
        Some(ReleaseWrite::Rejected { reason }) => {
            assert!(
                reason.contains("422 validation failed"),
                "expected refusal reason, got: {reason}"
            );
        }
        other => panic!("expected Rejected (not Conflict), got {other:?}"),
    }
}

#[tokio::test]
async fn a_publish_of_a_release_github_never_created_is_refused_without_a_patch() {
    use crate::replica::write_queue::{self, EntryState};
    use crate::send::releases::{PublishDraft, send};
    use crate::send::{Mutation, Sending, Sent, to_payload};

    let storage = crate::db::Storage::open_in_memory().unwrap();
    let github = FakeGithub::signed_in("kuxyy");
    github.put_repo(repo());
    let publish = PublishDraft {
        release_id: "draft-release-never".into(),
        database_id: 0,
        repo: repo(),
        reviewed_revision: String::new(),
        expected_target_oid: None,
    };
    let mutation = Mutation::PublishRelease(publish);
    let id = write_queue::enqueue(&storage.state, to_payload(&mutation).unwrap()).unwrap();
    let mut budget = crate::sync::budget::Budget::default();
    let mut sent = Sent::default();
    let now = Timestamp(1_765_000_000_000);
    send(
        &github,
        &storage,
        &mut budget,
        &mut sent,
        Sending {
            id,
            attempts: 0,
            now,
        },
        mutation,
    )
    .await
    .unwrap();

    assert_eq!(
        write_queue::state_of(&storage.state, id).unwrap(),
        Some(EntryState::Rejected)
    );
    assert!(github.release_patch_calls(&repo()).is_empty());
}

#[tokio::test]
async fn a_lookup_read_is_not_counted_as_a_write_and_a_refused_write_is() {
    use crate::github::{RateReading, RateResource};
    use crate::replica::write_queue;
    use crate::send::releases::{CreateDraft, EditDraft, look_up, send};
    use crate::send::{Mutation, Sending, Sent, to_payload};
    use crate::sync::budget::Budget;

    let storage = crate::db::Storage::open_in_memory().unwrap();
    let github = FakeGithub::signed_in("kuxyy");
    github.put_repo(repo());
    let now = Timestamp(1_765_000_000_000);
    let reading = RateReading {
        resource: RateResource::Rest,
        limit: 5_000,
        remaining: 4_000,
        used: 1_000,
        reset_at: Timestamp(now.0 + 3_600_000),
    };
    github.set_rate_limit(reading);
    // One write short of the minute's share: one more counted write holds the next.
    let budget_near_the_share = || {
        let mut budget = Budget::default();
        for _ in 0..39 {
            budget.record_write(now);
        }
        budget
    };

    let create = Mutation::CreateReleaseDraft(CreateDraft {
        temporary_id: "draft-release-lookup".into(),
        repo: repo(),
        tag_name: "v5.0.0".into(),
        target_commitish: "main".into(),
        name: "v5.0.0".into(),
        body: String::new(),
        prerelease: false,
        author_login: "kuxyy".into(),
        queued_at: now,
        lookups: 0,
    });
    let id = write_queue::enqueue(&storage.state, to_payload(&create).unwrap()).unwrap();
    let mut budget = budget_near_the_share();
    let mut sent = Sent::default();
    let entry = Sending {
        id,
        attempts: 0,
        now,
    };
    look_up(&github, &storage, &mut budget, &mut sent, entry, create)
        .await
        .unwrap();
    assert_eq!(
        budget.write_held_until(now),
        None,
        "listing releases to reconcile is a read"
    );
    assert_eq!(sent.readings, [reading]);

    let edit = Mutation::EditReleaseDraft(EditDraft {
        release_id: "RE_40".into(),
        database_id: 40,
        repo: repo(),
        tag_name: None,
        target_commitish: None,
        name: Some("New".into()),
        body: None,
        prerelease: None,
        base_tag_name: "v4.0.0".into(),
        base_target_commitish: "main".into(),
        base_name: "Old".into(),
        base_body: String::new(),
        base_prerelease: false,
    });
    let id = write_queue::enqueue(&storage.state, to_payload(&edit).unwrap()).unwrap();
    github.fail_next_writes(vec![GithubError::Unexpected("422 refused".into())]);
    let mut budget = budget_near_the_share();
    let mut sent = Sent::default();
    let entry = Sending {
        id,
        attempts: 0,
        now,
    };
    send(&github, &storage, &mut budget, &mut sent, entry, edit)
        .await
        .unwrap();
    assert!(
        budget.write_held_until(now).is_some(),
        "a write GitHub answered with an error still counts"
    );
    assert_eq!(sent.readings, [reading]);
}

#[tokio::test]
async fn a_page_after_the_first_that_fails_keeps_what_page_one_spent() {
    use crate::github::Usage;
    use crate::sync::SyncError;
    use crate::sync::releases::{read_milestones, read_releases, read_tags};

    let storage = crate::db::Storage::open_in_memory().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    for n in 1..=101u64 {
        github.put_release(make_release(
            n,
            &format!("v0.0.{n}"),
            false,
            false,
            Some("2026-12-10T10:00:00Z"),
            "2026-12-10T10:00:00Z",
        ));
        github.put_tag(Tag {
            repo: repo(),
            name: format!("v0.0.{n}"),
            commit_oid: format!("oid{n}"),
        });
        github.put_milestone(RepoMilestone {
            node_id: format!("MI_{n}"),
            repo: repo(),
            number: n,
            title: format!("M{n}"),
            description: String::new(),
            state: "open".into(),
            due_on: None,
            open_issues: 0,
            closed_issues: 0,
            updated_at: "2026-12-10T10:00:00Z".into(),
        });
    }
    let failing = github.clone();
    let fail_after_page_one = move |_| {
        failing.fail_reads_of(&repo(), Some(GithubError::Network("offline".into())));
    };
    let check = |result: Result<crate::sync::Read, SyncError>, what: &str| match result {
        Err(SyncError::Partial(partial)) => {
            assert_eq!(partial.read.usage, Usage::rest(1), "{what}");
        }
        other => panic!("{what}: expected a partial read, got {other:?}"),
    };

    check(
        read_releases(
            github.as_ref(),
            &storage.cache,
            &repo(),
            &fail_after_page_one,
        )
        .await,
        "releases",
    );
    github.fail_reads_of(&repo(), None);
    check(
        read_tags(
            github.as_ref(),
            &storage.cache,
            &repo(),
            &fail_after_page_one,
        )
        .await,
        "tags",
    );
    github.fail_reads_of(&repo(), None);
    check(
        read_milestones(
            github.as_ref(),
            &storage.cache,
            &repo(),
            &fail_after_page_one,
        )
        .await,
        "milestones",
    );
}

#[test]
fn dismissing_notes_leaves_no_preview_or_error_behind() {
    use crate::sync::releases::ReleaseDemands;

    let demands = ReleaseDemands::default();
    demands.request_notes(NotesRequest {
        request_id: "notes-1".into(),
        repo: repo(),
        tag_name: "v1.0.0".into(),
        target_commitish: "main".into(),
        previous_tag_name: None,
    });
    demands.cancel_notes(Some("notes-2".into()));
    assert!(
        demands.notes_state().is_some(),
        "superseded, the shown state waits for the next request"
    );
    demands.cancel_notes(None);
    assert!(demands.notes_state().is_none());
}

fn paged_comparison() -> CompareCommitsResult {
    CompareCommitsResult {
        commits: vec![ReleaseCommit {
            oid: "ccc333".into(),
            headline: "feat: paged".into(),
            author_login: "kuxyy".into(),
            committed_at: "2026-12-10T10:00:00Z".into(),
        }],
        merged_prs: vec![],
        closed_issues: vec![],
        coverage: ComparisonCoverage::Complete,
        next_cursor: Some("2".into()),
    }
}

fn milestone_request(page_cursor: Option<&str>) -> ComparisonRequest {
    ComparisonRequest {
        repo: repo(),
        base_tag: Some("v1.0.0".into()),
        base_release_id: None,
        base_oid: Some("aaa111".into()),
        target_ref: "main".into(),
        target_oid: "ccc333".into(),
        milestone_id: Some("MI_3".into()),
        milestone_number: Some(3),
        page_cursor: page_cursor.map(str::to_string),
    }
}

#[tokio::test]
async fn a_later_comparison_page_keeps_milestone_candidates_and_lists_each_commit_once() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    // The fake answers every page with the same commit: overlapping pages.
    github.put_comparison(
        repo(),
        Some("aaa111".into()),
        "ccc333".into(),
        paged_comparison(),
    );
    github.put_milestone_candidates(
        repo(),
        3,
        vec![MilestoneCandidate {
            node_id: "I_9".into(),
            number: 9,
            title: "Planned".into(),
            kind: CandidateKind::Issue,
            state: "open".into(),
            merged: false,
            html_url: "u".into(),
        }],
    );
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;

    engine.request_release_comparison(milestone_request(None));
    engine.advance_and_serve(Attention::Focused).await;
    engine.request_release_comparison(milestone_request(Some("2")));
    engine.advance_and_serve(Attention::Focused).await;

    let comp = engine
        .release_comparison(&milestone_request(None).key())
        .unwrap();
    assert_eq!(comp.commits.len(), 1, "each commit once across pages");
    assert_eq!(comp.milestone_candidates.len(), 1);
    assert_eq!(
        github
            .calls()
            .iter()
            .filter(|c| **c == "list_milestone_candidates")
            .count(),
        1,
        "a later page does not read the milestone again"
    );
}

#[tokio::test]
async fn a_comparison_that_could_not_be_saved_says_so() {
    use crate::clock::Clock;
    use crate::sync::releases::ReleaseDemands;

    let storage = crate::db::Storage::open_in_memory().unwrap();
    let github = FakeGithub::signed_in("kuxyy");
    github.put_repo(repo());
    github.put_comparison(
        repo(),
        Some("aaa111".into()),
        "ccc333".into(),
        CompareCommitsResult {
            next_cursor: None,
            ..paged_comparison()
        },
    );
    let clock = FakeClock::at(Timestamp(1_765_000_000_000));
    let demands = ReleaseDemands::default();
    let request = milestone_request(None);
    demands.request_comparison(&storage, request.clone(), clock.now().to_iso());
    storage
        .cache
        .call(|c| c.execute_batch("DROP TABLE release_comparison"))
        .unwrap();
    demands
        .fulfill(&github, &storage, &clock, &Default::default())
        .await;

    let comp = demands.get_comparison(&storage, &request.key()).unwrap();
    assert_eq!(comp.commits.len(), 1, "what was read is still shown");
    match comp.status {
        DemandStatus::Failed { error } => assert!(error.contains("save"), "{error}"),
        other => panic!("expected Failed, got {other:?}"),
    }
}

/// The three list Readers that keep one `ETag` per page (Issue #31, Proof D).
#[derive(Debug, Clone, Copy)]
enum Listed {
    Releases,
    Tags,
    Milestones,
}

const LISTED: [Listed; 3] = [Listed::Releases, Listed::Tags, Listed::Milestones];

impl Listed {
    /// Seeds item `n`. Items `1..=n` keep a fixed order, so item `n` lands on page `ceil(n / 100)`:
    /// releases sort newest first, so each later item is made older.
    fn put(self, github: &FakeGithub, n: u64, label: &str) {
        match self {
            Listed::Releases => {
                let secs = 80_000 - n;
                let at = format!(
                    "2026-12-10T{:02}:{:02}:{:02}Z",
                    secs / 3600,
                    secs / 60 % 60,
                    secs % 60
                );
                let mut release =
                    make_release(n, &format!("v{n:04}"), false, false, Some(&at), &at);
                release.name = label.to_string();
                github.put_release(release);
            }
            Listed::Tags => github.put_tag(Tag {
                repo: repo(),
                name: format!("t{n:04}"),
                commit_oid: label.to_string(),
            }),
            Listed::Milestones => github.put_milestone(RepoMilestone {
                node_id: format!("MI_{n}"),
                repo: repo(),
                number: n,
                title: label.to_string(),
                description: String::new(),
                state: "open".into(),
                due_on: None,
                open_issues: 0,
                closed_issues: 0,
                updated_at: "2026-12-10T10:00:00Z".into(),
            }),
        }
    }

    /// Edits item `n` so it reads `label` (a release edit also moves `updated_at` forward).
    fn edit(self, github: &FakeGithub, n: u64, label: &str) {
        match self {
            Listed::Releases => {
                let mut release = github
                    .remote_releases(&repo())
                    .into_iter()
                    .find(|r| r.database_id == n)
                    .unwrap();
                release.name = label.to_string();
                release.updated_at = "2026-12-11T10:00:00Z".into();
                github.put_release(release);
            }
            Listed::Tags | Listed::Milestones => self.put(github, n, label),
        }
    }

    async fn read(
        self,
        github: &FakeGithub,
        storage: &crate::db::Storage,
    ) -> Result<crate::sync::Read, crate::sync::SyncError> {
        use crate::sync::releases::{read_milestones, read_releases, read_tags};
        let on_page = |_| {};
        match self {
            Listed::Releases => read_releases(github, &storage.cache, &repo(), &on_page).await,
            Listed::Tags => read_tags(github, &storage.cache, &repo(), &on_page).await,
            Listed::Milestones => read_milestones(github, &storage.cache, &repo(), &on_page).await,
        }
    }

    /// The labels of every cached item, in cache order.
    fn cached_labels(self, storage: &crate::db::Storage) -> Vec<String> {
        use crate::replica::releases as cached;
        let repos = vec![repo().full_name()];
        match self {
            Listed::Releases => storage
                .cache_reader
                .call(move |c| cached::read_releases(c, &repos, None))
                .unwrap()
                .into_iter()
                .map(|r| r.name)
                .collect(),
            Listed::Tags => storage
                .cache_reader
                .call(move |c| cached::read_tags(c, &repos, None))
                .unwrap()
                .into_iter()
                .map(|t| t.commit_oid)
                .collect(),
            Listed::Milestones => storage
                .cache_reader
                .call(move |c| cached::read_milestones(c, &repos, None))
                .unwrap()
                .into_iter()
                .map(|m| m.title)
                .collect(),
        }
    }

    fn saved_etag(self, storage: &crate::db::Storage) -> Option<String> {
        use crate::sync::releases::{MILESTONES_READER, RELEASES_READER, TAGS_READER};
        let reader = match self {
            Listed::Releases => RELEASES_READER,
            Listed::Tags => TAGS_READER,
            Listed::Milestones => MILESTONES_READER,
        };
        crate::replica::load_cursor(&storage.cache, reader, repo().full_name())
            .unwrap()
            .etag
    }
}

fn seeded(listed: Listed, count: u64) -> (crate::db::Storage, Arc<FakeGithub>) {
    let storage = crate::db::Storage::open_in_memory().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    for n in 1..=count {
        listed.put(&github, n, &format!("item {n}"));
    }
    (storage, github)
}

#[tokio::test]
async fn a_list_of_one_hundred_fifty_keeps_one_etag_per_page_and_reads_free_when_idle() {
    use crate::github::Usage;
    use crate::sync::releases::decode_page_etags;

    for listed in LISTED {
        let (storage, github) = seeded(listed, 150);
        let first = listed.read(&github, &storage).await.unwrap();
        assert_eq!(first.usage, Usage::rest(2), "{listed:?}");
        let saved = listed.saved_etag(&storage);
        assert_eq!(
            decode_page_etags(saved.as_deref()).len(),
            2,
            "{listed:?}: one ETag per page, got {saved:?}"
        );

        let idle = listed.read(&github, &storage).await.unwrap();
        assert_eq!(idle.usage, Usage::NONE, "{listed:?}: idle read is free");
        assert_eq!(listed.cached_labels(&storage).len(), 150, "{listed:?}");
    }
}

#[tokio::test]
async fn a_change_on_page_two_re_reads_page_one_and_keeps_every_item() {
    use crate::github::Usage;

    for listed in LISTED {
        let (storage, github) = seeded(listed, 150);
        listed.read(&github, &storage).await.unwrap();

        // Item 120 sits on page 2; page 1 answers 304, page 2 answers 200.
        listed.edit(&github, 120, "edited 120");
        let edited = listed.read(&github, &storage).await.unwrap();
        assert_eq!(
            edited.usage,
            Usage::rest(2),
            "{listed:?}: page 2, then page 1 again"
        );
        let labels = listed.cached_labels(&storage);
        assert_eq!(labels.len(), 150, "{listed:?}: page 1 items are kept");
        assert!(
            labels.iter().any(|l| l == "edited 120"),
            "{listed:?}: {labels:?}"
        );
        assert!(labels.iter().any(|l| l == "item 1"), "{listed:?}");
        let idle = listed.read(&github, &storage).await.unwrap();
        assert_eq!(idle.usage, Usage::NONE, "{listed:?}: free again");

        listed.put(&github, 151, "item 151");
        let added = listed.read(&github, &storage).await.unwrap();
        assert_eq!(added.usage, Usage::rest(2), "{listed:?}");
        assert_eq!(listed.cached_labels(&storage).len(), 151, "{listed:?}");
        let idle = listed.read(&github, &storage).await.unwrap();
        assert_eq!(idle.usage, Usage::NONE, "{listed:?}: free again");
    }
}

#[tokio::test]
async fn an_exact_multiple_of_a_page_keeps_no_etag_so_the_next_item_shows() {
    for listed in LISTED {
        for count in [100, 200] {
            let (storage, github) = seeded(listed, count);
            listed.read(&github, &storage).await.unwrap();
            assert_eq!(
                listed.saved_etag(&storage),
                None,
                "{listed:?} with {count}: a full last page keeps no ETag"
            );

            listed.put(&github, count + 1, "the next one");
            listed.read(&github, &storage).await.unwrap();
            let labels = listed.cached_labels(&storage);
            assert_eq!(labels.len(), (count + 1) as usize, "{listed:?}");
            assert!(labels.iter().any(|l| l == "the next one"), "{listed:?}");
        }
    }
}

#[tokio::test]
async fn a_single_page_keeps_its_plain_etag_and_answers_304() {
    use crate::github::Usage;

    for listed in LISTED {
        let (storage, github) = seeded(listed, 50);
        listed.read(&github, &storage).await.unwrap();
        let saved = listed.saved_etag(&storage).unwrap();
        assert!(
            saved.starts_with("W/\""),
            "{listed:?}: a single page is stored as is, got {saved}"
        );
        let idle = listed.read(&github, &storage).await.unwrap();
        assert_eq!(idle.usage, Usage::NONE, "{listed:?}");
    }
}

#[test]
fn page_etags_round_trip_and_a_plain_etag_reads_as_one_page() {
    use crate::sync::releases::{decode_page_etags, encode_page_etags};

    let one = vec!["W/\"a\"".to_string()];
    let two = vec!["W/\"a\"".to_string(), "\"b\"".to_string()];
    assert_eq!(encode_page_etags(&[]), None);
    assert_eq!(encode_page_etags(&one).as_deref(), Some("W/\"a\""));
    assert_eq!(decode_page_etags(encode_page_etags(&two).as_deref()), two);
    assert_eq!(decode_page_etags(Some("W/\"legacy\"")), ["W/\"legacy\""]);
    assert!(decode_page_etags(None).is_empty());
    assert!(decode_page_etags(Some("[not json")).is_empty());
}

/// An engine that has read everything once in the background, so the next `advance` has no
/// scheduled read due soon: only a demand can move `next_wake` earlier.
async fn quiet_engine(dir: &std::path::Path) -> (Arc<FakeGithub>, Arc<FakeClock>, Engine) {
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    github.put_comparison(
        repo(),
        Some("aaa111".into()),
        "ccc333".into(),
        CompareCommitsResult {
            next_cursor: None,
            ..paged_comparison()
        },
    );
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir, github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Background).await;
    (github, clock, engine)
}

fn a_comparison() -> ComparisonRequest {
    ComparisonRequest {
        milestone_id: None,
        milestone_number: None,
        ..milestone_request(None)
    }
}

fn some_notes() -> NotesRequest {
    NotesRequest {
        request_id: "notes-1".into(),
        repo: repo(),
        tag_name: "v1.0.0".into(),
        target_commitish: "main".into(),
        previous_tag_name: None,
    }
}

fn calls(github: &FakeGithub, name: &str) -> usize {
    github.calls().iter().filter(|c| **c == name).count()
}

#[tokio::test]
async fn a_comparison_uses_rest_and_graphql_so_either_one_held_makes_it_wait() {
    use crate::github::RateResource::{Graphql, Rest};
    use crate::sync::held_in_tests::Held;
    for held in [
        Held::Hour(Rest),
        Held::Minute(Rest),
        Held::Hour(Graphql),
        Held::Minute(Graphql),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (github, clock, engine) = quiet_engine(dir.path()).await;
        let frees = held.put_on(&github, &engine, clock.now()).await;

        let key = a_comparison().key();
        engine.request_release_comparison(a_comparison());
        let waiting = engine.advance_and_serve(Attention::Background).await;

        assert_eq!(
            calls(&github, "compare_release_commits"),
            0,
            "{held:?}: nothing goes to the network"
        );
        assert_eq!(
            engine.release_comparison(&key).unwrap().status,
            DemandStatus::Loading,
            "{held:?}: the demand waits"
        );
        assert!(
            waiting.next_wake <= frees,
            "{held:?}: advance wakes as soon as it is free, not at the next scheduled read ({:?} after {:?})",
            waiting.next_wake,
            frees
        );

        clock.advance(frees.0 - clock.now().0 + 1);
        let answered = engine.advance_and_serve(Attention::Background).await;
        assert_eq!(calls(&github, "compare_release_commits"), 1, "{held:?}");
        assert_eq!(
            engine.release_comparison(&key).unwrap().status,
            DemandStatus::Complete,
            "{held:?}"
        );
        assert_eq!(answered.changed.release_comparisons.len(), 1, "{held:?}");
    }
}

#[tokio::test]
async fn a_notes_request_uses_rest_only_so_graphql_held_does_not_stop_it() {
    use crate::github::RateResource::{Graphql, Rest};
    use crate::sync::held_in_tests::Held;
    for held in [Held::Hour(Graphql), Held::Minute(Graphql)] {
        let dir = tempfile::tempdir().unwrap();
        let (github, clock, engine) = quiet_engine(dir.path()).await;
        held.put_on(&github, &engine, clock.now()).await;
        engine.request_release_notes(some_notes());
        engine.advance_and_serve(Attention::Background).await;
        assert_eq!(
            engine.release_notes().unwrap().status,
            DemandStatus::Complete,
            "{held:?}"
        );
    }
    for held in [Held::Hour(Rest), Held::Minute(Rest)] {
        let dir = tempfile::tempdir().unwrap();
        let (github, clock, engine) = quiet_engine(dir.path()).await;
        let frees = held.put_on(&github, &engine, clock.now()).await;
        engine.request_release_notes(some_notes());
        let waiting = engine.advance_and_serve(Attention::Background).await;
        assert_eq!(calls(&github, "generate_release_notes"), 0, "{held:?}");
        assert_eq!(
            engine.release_notes().unwrap().status,
            DemandStatus::Loading,
            "{held:?}"
        );
        assert!(waiting.next_wake <= frees, "{held:?}");

        clock.advance(frees.0 - clock.now().0 + 1);
        engine.advance_and_serve(Attention::Background).await;
        assert_eq!(calls(&github, "generate_release_notes"), 1, "{held:?}");
        assert_eq!(
            engine.release_notes().unwrap().status,
            DemandStatus::Complete,
            "{held:?}"
        );
    }
}

#[tokio::test]
async fn a_held_comparison_does_not_stop_the_notes_request_beside_it() {
    use crate::github::RateResource::Graphql;
    use crate::sync::held_in_tests::Held;
    let dir = tempfile::tempdir().unwrap();
    let (github, clock, engine) = quiet_engine(dir.path()).await;
    Held::Hour(Graphql)
        .put_on(&github, &engine, clock.now())
        .await;
    engine.request_release_comparison(a_comparison());
    engine.request_release_notes(some_notes());

    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(calls(&github, "compare_release_commits"), 0);
    assert_eq!(
        engine.release_notes().unwrap().status,
        DemandStatus::Complete
    );
}

#[tokio::test]
async fn a_rate_limited_comparison_waits_as_loading_instead_of_failing() {
    use crate::sync::held_in_tests::rate_limited;
    let dir = tempfile::tempdir().unwrap();
    let (github, clock, engine) = quiet_engine(dir.path()).await;
    let start = clock.now();
    let key = a_comparison().key();
    github.fail_compare(repo(), Some(rate_limited(30)));
    engine.request_release_comparison(a_comparison());

    let limited = engine.advance_and_serve(Attention::Background).await;
    assert_eq!(calls(&github, "compare_release_commits"), 1);
    assert_eq!(
        engine.release_comparison(&key).unwrap().status,
        DemandStatus::Loading,
        "a rate limit is not a failure: the demand waits"
    );
    assert!(limited.changed.release_comparisons.is_empty());
    assert!(limited.next_wake.0 <= start.0 + 30_000);

    clock.advance(10_000);
    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(
        calls(&github, "compare_release_commits"),
        1,
        "nothing is read while the retry-after runs"
    );

    github.fail_compare(repo(), None);
    clock.advance(21_000);
    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(calls(&github, "compare_release_commits"), 2);
    assert_eq!(
        engine.release_comparison(&key).unwrap().status,
        DemandStatus::Complete
    );
}

#[tokio::test]
async fn a_rate_limited_notes_request_waits_as_loading_instead_of_failing() {
    use crate::sync::held_in_tests::rate_limited;
    let dir = tempfile::tempdir().unwrap();
    let (github, clock, engine) = quiet_engine(dir.path()).await;
    github.set_notes_response(repo(), Some(Err(rate_limited(30))));
    engine.request_release_notes(some_notes());

    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(calls(&github, "generate_release_notes"), 1);
    assert_eq!(
        engine.release_notes().unwrap().status,
        DemandStatus::Loading
    );

    github.set_notes_response(repo(), None);
    clock.advance(31_000);
    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(calls(&github, "generate_release_notes"), 2);
    assert_eq!(
        engine.release_notes().unwrap().status,
        DemandStatus::Complete
    );
}

#[tokio::test]
async fn a_notes_request_dismissed_while_it_was_rate_limited_is_not_put_back() {
    use crate::sync::held_in_tests::rate_limited;
    let dir = tempfile::tempdir().unwrap();
    let (github, clock, engine) = quiet_engine(dir.path()).await;
    let engine = Arc::new(engine);
    github.set_notes_response(repo(), Some(Err(rate_limited(30))));
    let (entered, release) = github.pause_next_notes_generation(repo());
    engine.request_release_notes(some_notes());
    let advancing = tokio::spawn({
        let engine = engine.clone();
        async move { engine.advance_and_serve(Attention::Background).await }
    });

    // The preview is dismissed while the request is in flight; then GitHub answers a rate limit.
    entered.await.unwrap();
    engine.cancel_release_notes(None);
    let _ = release.send(());
    advancing.await.unwrap();

    github.set_notes_response(repo(), None);
    clock.advance(31_000);
    engine.advance_and_serve(Attention::Background).await;
    assert_eq!(
        calls(&github, "generate_release_notes"),
        1,
        "a dismissed request is not asked again"
    );
    assert!(engine.release_notes().is_none());
}

// --- Drafts kept in pard: every one listed, none lost while a send is on its way ---

fn typed(draft_id: &str, repo: RepoRef, body: &str) -> LocalReleaseDraft {
    LocalReleaseDraft {
        draft_id: draft_id.into(),
        repo,
        tag_name: "v5.0.0".into(),
        target_commitish: "main".into(),
        name: "Five".into(),
        body: body.into(),
        prerelease: false,
        base_tag: Some("v4.0.0".into()),
        milestone_id: Some("MI_5".into()),
        saved_at: String::new(),
    }
}

/// `(draft_id, body)` of every local draft of the test repository, in the engine's order.
fn kept(engine: &Engine) -> Vec<(String, String)> {
    engine
        .local_release_drafts(&repo())
        .unwrap()
        .into_iter()
        .map(|d| (d.draft_id, d.body))
        .collect()
}

fn pair(id: &str, body: &str) -> (String, String) {
    (id.into(), body.into())
}

#[tokio::test]
async fn every_unsent_draft_is_listed_apart_after_a_restart_and_discard_drops_only_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    {
        let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
        for (id, body) in [("draft-release-a", "First"), ("draft-release-b", "Second")] {
            engine
                .save_local_release_draft(typed(id, repo(), body))
                .unwrap();
            clock.advance(1_000);
        }
        // Another repository, and one whose name only starts the same.
        for name in ["other", &format!("{}-site", repo().name)] {
            let elsewhere = RepoRef::new(&repo().owner, name);
            engine
                .save_local_release_draft(typed("draft-release-c", elsewhere, "Elsewhere"))
                .unwrap();
        }
    }

    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    assert_eq!(
        kept(&engine),
        [
            pair("draft-release-b", "Second"),
            pair("draft-release-a", "First")
        ]
    );
    // Typing in the older one brings it to the top, without touching the other.
    engine
        .save_local_release_draft(typed("draft-release-a", repo(), "First, longer"))
        .unwrap();
    assert_eq!(
        kept(&engine),
        [
            pair("draft-release-a", "First, longer"),
            pair("draft-release-b", "Second")
        ]
    );

    engine
        .execute(Action::DiscardReleaseDraft {
            repo: repo(),
            release_id: "draft-release-a".into(),
        })
        .unwrap();
    assert_eq!(kept(&engine), [pair("draft-release-b", "Second")]);
    // Nothing here was ever a write to GitHub.
    engine.advance_and_serve(Attention::Focused).await;
    assert!(github.remote_releases(&repo()).is_empty());
}

#[tokio::test]
async fn text_typed_while_a_new_draft_is_being_sent_follows_it_to_its_real_id() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;
    let send = |id: &str, tag: &str| {
        engine
            .execute(Action::CreateReleaseDraft {
                temporary_id: id.into(),
                repo: repo(),
                tag_name: tag.into(),
                target_commitish: "main".into(),
                name: "Five".into(),
                body: "Sent".into(),
                prerelease: false,
            })
            .unwrap();
    };

    // Nothing typed since: once GitHub has it, nothing is left in pard.
    send("draft-release-quiet", "v4.9.0");
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(kept(&engine), []);

    send("draft-release-typing", "v5.0.0");
    engine
        .save_local_release_draft(typed("draft-release-typing", repo(), "Sent, and more"))
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;
    let release_id = engine
        .snapshot()
        .unwrap()
        .releases
        .into_iter()
        .find(|r| r.tag_name == "v5.0.0")
        .unwrap()
        .node_id;
    assert!(!super::is_temporary_release_id(&release_id));
    assert_eq!(kept(&engine), [pair(&release_id, "Sent, and more")]);

    // The same while an edit is on its way; then the last text typed is sent and settles.
    let edit = |body: &str| {
        engine
            .execute(Action::EditReleaseDraft {
                release_id: release_id.clone(),
                tag_name: None,
                target_commitish: None,
                name: None,
                body: Some(body.into()),
                prerelease: None,
            })
            .unwrap();
    };
    edit("Sent, and more");
    engine
        .save_local_release_draft(typed(&release_id, repo(), "Sent, and more, and more"))
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(
        kept(&engine),
        [pair(&release_id, "Sent, and more, and more")]
    );
    edit("Sent, and more, and more");
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(kept(&engine), []);
}

#[tokio::test]
async fn a_draft_github_refused_keeps_its_text_previous_tag_and_milestone() {
    let dir = tempfile::tempdir().unwrap();
    let github = Arc::new(FakeGithub::signed_in("kuxyy"));
    github.put_repo(repo());
    let clock = Arc::new(FakeClock::at(Timestamp(1_765_000_000_000)));
    let engine = open_engine(dir.path(), github.clone(), clock.clone()).await;
    engine.advance_and_serve(Attention::Focused).await;
    let written = typed("draft-release-refused", repo(), "Sent");
    engine.save_local_release_draft(written.clone()).unwrap();
    github.fail_next_writes(vec![GithubError::Unexpected("422 invalid target".into())]);
    engine
        .execute(Action::CreateReleaseDraft {
            temporary_id: written.draft_id.clone(),
            repo: repo(),
            tag_name: written.tag_name.clone(),
            target_commitish: written.target_commitish.clone(),
            name: written.name.clone(),
            body: written.body.clone(),
            prerelease: false,
        })
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;

    let mut drafts = engine.local_release_drafts(&repo()).unwrap();
    assert_eq!(drafts.len(), 1);
    let mut left = drafts.remove(0);
    left.saved_at = String::new();
    assert_eq!(left, written);

    // Sent again as it is: the branch it names may exist by now.
    engine
        .execute(Action::EditReleaseDraft {
            release_id: written.draft_id.clone(),
            tag_name: None,
            target_commitish: None,
            name: None,
            body: None,
            prerelease: None,
        })
        .unwrap();
    engine.advance_and_serve(Attention::Focused).await;
    assert_eq!(github.remote_releases(&repo()).len(), 1);
    assert_eq!(kept(&engine), []);
}
