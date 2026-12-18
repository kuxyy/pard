//! PR write queue actions and Sender handlers (milestone 7).

use serde::{Deserialize, Serialize};

use crate::clock::Timestamp;
use crate::db::{DbError, Storage};
use crate::github::{
    DeleteRefRequest, Github, GithubError, IssueCommentsQuery, MergePrRequest, NewPrReview, PrEdit,
    RerunWorkflowCall,
};
use crate::model::RepoRef;
use crate::prs::{MergeMethod, PrComment, PrState, RetryCheckTarget, ReviewEvent};
use crate::replica::write_queue::{self, EntryState, Response};
use crate::replica::{self, Changed};
use crate::send::TextField;
use crate::send::{ActionError, Flow, Mutation, Outcome, Sending, Sent};
use crate::sync::budget::Budget;

const LOOKUP_FIRST_WAIT_MS: i64 = 5_000;
const LOOKUP_SECOND_WAIT_MS: i64 = 30_000;
const LOOKUP_SLACK_MS: i64 = 60_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PostPrComment {
    pub(crate) pr_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) pr_number: u64,
    pub(crate) local_id: String,
    pub(crate) author_login: String,
    pub(crate) body: String,
    pub(crate) created_at: String,
    #[serde(default)]
    pub(crate) sent_at: Option<i64>,
    #[serde(default)]
    pub(crate) lookups: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SubmitPrReview {
    pub(crate) pr_id: String,
    pub(crate) local_id: String,
    pub(crate) author_login: String,
    pub(crate) head_oid: String,
    pub(crate) event: ReviewEvent,
    pub(crate) body: String,
    pub(crate) submitted_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SetPrDraft {
    pub(crate) pr_id: String,
    pub(crate) is_draft: bool,
}

/// A new title or body for a pull request. `base` is the text shown when it was made: GitHub's
/// copy must still be it when this is sent (architecture.md › Conflicts).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SetPrText {
    pub(crate) pr_id: String,
    pub(crate) field: TextField,
    pub(crate) target: String,
    pub(crate) base: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RetryFailedCheck {
    pub(crate) pr_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) head_oid: String,
    pub(crate) target: RetryCheckTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct MergePr {
    pub(crate) pr_id: String,
    pub(crate) expected_head_oid: String,
    pub(crate) method: MergeMethod,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DeletePrBranch {
    pub(crate) pr_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) head_ref_id: String,
    pub(crate) head_ref_name: String,
    pub(crate) expected_head_oid: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RequestPrReviewer {
    pub(crate) pr_id: String,
    pub(crate) repo: RepoRef,
    pub(crate) pr_number: u64,
    pub(crate) reviewer_login: String,
}

fn load_pr(storage: &Storage, pr_id: &str) -> Result<crate::prs::PullRequestSummary, ActionError> {
    let mut prs =
        replica::prs::read_pull_requests_by_ids(&storage.cache_reader, &[pr_id.to_string()])?;
    replica::prs::apply_summary_overlays(&storage.state, &mut prs)?;
    prs.pop()
        .ok_or_else(|| ActionError::Invalid(format!("pull request {pr_id} not found")))
}

fn enqueue_pr_mutation(
    storage: &Storage,
    mutation: &Mutation,
    pr_id: &str,
) -> Result<Changed, ActionError> {
    let payload = serde_json::to_string(mutation)
        .map_err(|e| ActionError::Invalid(format!("could not encode PR mutation: {e}")))?;
    write_queue::enqueue(&storage.state, payload)?;
    Ok(Changed {
        pull_requests: vec![pr_id.to_string()],
        ..Changed::default()
    })
}

pub(crate) fn propose_comment(
    storage: &Storage,
    pr_id: String,
    local_id: String,
    body: String,
    viewer_login: String,
    now: Timestamp,
) -> Result<Changed, ActionError> {
    if body.trim().is_empty() {
        return Err(ActionError::Invalid("Comment body cannot be empty.".into()));
    }
    let pr = load_pr(storage, &pr_id)?;
    let mutation = Mutation::PostPrComment(PostPrComment {
        pr_id: pr.node_id.clone(),
        repo: pr.repo,
        pr_number: pr.number,
        local_id,
        author_login: viewer_login,
        body,
        created_at: now.to_iso(),
        sent_at: None,
        lookups: 0,
    });
    enqueue_pr_mutation(storage, &mutation, &pr.node_id)
}

/// A review the user asked for: the PR, the UI's id for it, the head it reviewed, and its text.
pub(crate) struct ReviewInput {
    pub(crate) pr_id: String,
    pub(crate) local_id: String,
    pub(crate) head_oid: String,
    pub(crate) event: ReviewEvent,
    pub(crate) body: String,
}

pub(crate) fn propose_review(
    storage: &Storage,
    input: ReviewInput,
    viewer_login: String,
    now: Timestamp,
) -> Result<Changed, ActionError> {
    let ReviewInput {
        pr_id,
        local_id,
        head_oid,
        event,
        body,
    } = input;
    let pr = load_pr(storage, &pr_id)?;
    if pr.state != PrState::Open {
        return Err(ActionError::Invalid(
            "Only open pull requests can be reviewed.".into(),
        ));
    }
    if pr.author.login.eq_ignore_ascii_case(&viewer_login) {
        return Err(ActionError::Invalid(
            "You cannot approve or request changes on your own pull request.".into(),
        ));
    }
    if event == ReviewEvent::RequestChanges && body.trim().is_empty() {
        return Err(ActionError::Invalid(
            "Review text is required when requesting changes.".into(),
        ));
    }
    let reviewed_oid = if head_oid.is_empty() {
        pr.head_oid.clone()
    } else {
        head_oid
    };
    let mutation = Mutation::SubmitPrReview(SubmitPrReview {
        pr_id: pr.node_id.clone(),
        local_id,
        author_login: viewer_login,
        head_oid: reviewed_oid,
        event,
        body,
        submitted_at: now.to_iso(),
    });
    enqueue_pr_mutation(storage, &mutation, &pr.node_id)
}

pub(crate) fn propose_draft(
    storage: &Storage,
    pr_id: String,
    is_draft: bool,
) -> Result<Changed, ActionError> {
    let pr = load_pr(storage, &pr_id)?;
    if pr.state != PrState::Open {
        return Err(ActionError::Invalid(
            "Only open pull requests can change draft state.".into(),
        ));
    }
    if pr.is_draft == is_draft {
        return Ok(Changed::default());
    }
    let mutation = Mutation::SetPrDraft(SetPrDraft {
        pr_id: pr.node_id.clone(),
        is_draft,
    });
    enqueue_pr_mutation(storage, &mutation, &pr.node_id)
}

/// Queues a change of a pull request's title, body or both, one entry per text that differs from
/// what is shown (the cache's copy with the queue applied). Nothing differs: nothing is queued.
/// Any state of the pull request may be edited, as on GitHub.
pub(crate) fn propose_edit(
    storage: &Storage,
    pr_id: String,
    title: Option<String>,
    body: Option<String>,
) -> Result<Changed, ActionError> {
    if title.as_deref().is_some_and(|t| t.trim().is_empty()) {
        return Err(ActionError::Invalid("A pull request needs a title.".into()));
    }
    let pr = load_pr(storage, &pr_id)?;
    let (_, shown_body) = replica::prs::read_pr_text(&storage.cache_reader, &pr.node_id)?
        .ok_or_else(|| ActionError::Invalid(format!("pull request {pr_id} not found")))?;
    let entries = write_queue::entries(&storage.state)?;
    let parsed = crate::replica::overlay::parse(&entries);
    // The body as shown now: the cache's, with the edits still in the queue.
    let mut shown_body = shown_body;
    for (entry, mutation) in &parsed {
        if let Mutation::SetPrText(text) = mutation
            && text.pr_id == pr.node_id
            && text.field == TextField::Body
            && entry.state != EntryState::Rejected
        {
            shown_body.clone_from(&text.target);
        }
    }
    let changes: Vec<Mutation> = [
        (TextField::Title, title, pr.title.clone()),
        (TextField::Body, body, shown_body),
    ]
    .into_iter()
    .filter_map(|(field, target, shown)| {
        let target = target?;
        (target != shown).then(|| {
            Mutation::SetPrText(SetPrText {
                pr_id: pr.node_id.clone(),
                field,
                target,
                base: shown,
            })
        })
    })
    .collect();
    if changes.is_empty() {
        return Ok(Changed::default());
    }
    // A new change replaces the refusal shown for the pull request's text.
    for (entry, mutation) in &parsed {
        if entry.state == EntryState::Rejected
            && matches!(mutation, Mutation::SetPrText(t) if t.pr_id == pr.node_id)
        {
            write_queue::remove(&storage.state, entry.id)?;
        }
    }
    let payloads = changes
        .iter()
        .map(crate::send::to_payload)
        .collect::<Result<_, _>>()?;
    write_queue::enqueue_all(&storage.state, payloads)?;
    Ok(Changed {
        pull_requests: vec![pr.node_id],
        ..Changed::default()
    })
}

pub(crate) fn propose_retry_check(
    storage: &Storage,
    pr_id: String,
    head_oid: String,
    target: RetryCheckTarget,
) -> Result<Changed, ActionError> {
    let pr = load_pr(storage, &pr_id)?;
    if pr.head_oid != head_oid {
        return Err(ActionError::Invalid(
            "Pull request head changed; refresh checks before retrying.".into(),
        ));
    }
    // M9 knows the run's current attempt: retry only the attempt this head's check failed on,
    // and only once per run whichever screen asked first.
    if let RetryCheckTarget::ActionsRun { run_id } = target
        && crate::actions::send::validate_check_retry(storage, &pr.repo, &head_oid, run_id)?
    {
        return Ok(Changed::default());
    }
    // Deduplicate retries for the same Actions run or check suite already queued/in-flight.
    let existing = write_queue::entries(&storage.state)?;
    for entry in existing {
        if !matches!(
            entry.state,
            EntryState::Pending | EntryState::Sending | EntryState::Unknown
        ) {
            continue;
        }
        if let Ok(Mutation::RetryFailedCheck(queued)) =
            serde_json::from_str::<Mutation>(&entry.payload)
            && queued.repo == pr.repo
            && queued.head_oid == head_oid
            && queued.target == target
        {
            return Ok(Changed::default());
        }
    }
    let mutation = Mutation::RetryFailedCheck(RetryFailedCheck {
        pr_id: pr.node_id.clone(),
        repo: pr.repo,
        head_oid,
        target,
    });
    enqueue_pr_mutation(storage, &mutation, &pr.node_id)
}

pub(crate) fn propose_merge(
    storage: &Storage,
    pr_id: String,
    expected_head_oid: String,
    method: Option<MergeMethod>,
) -> Result<Changed, ActionError> {
    let pr = load_pr(storage, &pr_id)?;
    if pr.state != PrState::Open {
        return Err(ActionError::Invalid(
            "Pull request is no longer open.".into(),
        ));
    }
    if pr.is_draft {
        return Err(ActionError::Invalid(
            "Convert draft pull request to ready before merging.".into(),
        ));
    }
    if expected_head_oid.is_empty() {
        return Err(ActionError::Invalid(
            "Merge requires an expected head commit OID.".into(),
        ));
    }
    let mutation = Mutation::MergePr(MergePr {
        pr_id: pr.node_id.clone(),
        expected_head_oid,
        method: method.unwrap_or(pr.default_merge_method),
    });
    enqueue_pr_mutation(storage, &mutation, &pr.node_id)
}

pub(crate) fn propose_delete_branch(
    storage: &Storage,
    pr_id: String,
    head_repo: RepoRef,
    head_ref_id: String,
    head_ref_name: String,
    expected_head_oid: String,
) -> Result<Changed, ActionError> {
    let pr = load_pr(storage, &pr_id)?;
    if pr.state != PrState::Merged {
        return Err(ActionError::Invalid(
            "Branch can only be deleted after the pull request is merged.".into(),
        ));
    }
    if pr.is_head_default_branch {
        return Err(ActionError::Invalid(
            "Refusing to delete the repository default branch.".into(),
        ));
    }
    if head_ref_id.trim().is_empty() {
        return Err(ActionError::Invalid(
            "Head branch ref ID is missing.".into(),
        ));
    }
    if !expected_head_oid.is_empty() && pr.head_oid != expected_head_oid {
        return Err(ActionError::Invalid(
            "Head branch ref changed since merge; refusing to delete.".into(),
        ));
    }
    let mutation = Mutation::DeletePrBranch(DeletePrBranch {
        pr_id: pr.node_id.clone(),
        repo: head_repo,
        head_ref_id,
        head_ref_name,
        expected_head_oid,
    });
    enqueue_pr_mutation(storage, &mutation, &pr.node_id)
}

/// Queues a review request for `reviewer_login` (a GitHub user login; a leading `@` and spaces
/// are dropped). Refused here, without a call, for a closed PR, its author, an invalid login or
/// one already requested.
pub(crate) fn propose_request_reviewer(
    storage: &Storage,
    pr_id: String,
    reviewer_login: String,
) -> Result<Changed, ActionError> {
    let login = reviewer_login.trim().trim_start_matches('@').trim();
    if !is_github_login(login) {
        return Err(ActionError::Invalid(format!(
            "\"{login}\" is not a GitHub username."
        )));
    }
    let pr = load_pr(storage, &pr_id)?;
    if pr.state != PrState::Open {
        return Err(ActionError::Invalid(
            "Reviewers can only be requested on open pull requests.".into(),
        ));
    }
    if pr.author.login.eq_ignore_ascii_case(login) {
        return Err(ActionError::Invalid(
            "Review cannot be requested from the pull request author.".into(),
        ));
    }
    if pr
        .requested_reviewers
        .iter()
        .any(|r| !r.is_team && r.login.eq_ignore_ascii_case(login))
    {
        return Ok(Changed::default());
    }
    let mutation = Mutation::RequestPrReviewer(RequestPrReviewer {
        pr_id: pr.node_id.clone(),
        repo: pr.repo,
        pr_number: pr.number,
        reviewer_login: login.to_string(),
    });
    enqueue_pr_mutation(storage, &mutation, &pr.node_id)
}

/// GitHub's username rule: 1 to 39 ASCII letters, digits or single hyphens, not starting or
/// ending with a hyphen.
pub(crate) fn is_github_login(login: &str) -> bool {
    !login.is_empty()
        && login.len() <= 39
        && login
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !login.starts_with('-')
        && !login.ends_with('-')
        && !login.contains("--")
}

pub(crate) async fn send(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mutation: Mutation,
) -> Result<Flow, DbError> {
    match mutation {
        Mutation::PostPrComment(mut post) => {
            post.sent_at = Some(entry.now.0);
            post.lookups = 0;
            if let Ok(payload) = serde_json::to_string(&Mutation::PostPrComment(post.clone())) {
                write_queue::set_payload(&storage.state, entry.id, payload)?;
            }
            match github
                .add_pr_comment(post.pr_id.clone(), post.body.clone())
                .await
            {
                Ok(metered) => {
                    crate::send::after_write(github, budget, entry.now, sent);
                    crate::send::spend(budget, entry.now, sent, metered.usage);
                    let response = Response::PrCommentPosted {
                        pr_local_comment_id: post.local_id,
                        pr_comment: metered.value,
                    };
                    sent.changed.extend(response.changed());
                    comment_confirmed(storage, entry.id, &post.pr_id)?;
                    write_queue::confirm(storage, entry.id, response)?;
                    Ok(Flow::Next)
                }
                Err(GithubError::NoAnswer(reason)) => {
                    crate::send::after_write(github, budget, entry.now, sent);
                    let retry_at = Timestamp(entry.now.0 + LOOKUP_FIRST_WAIT_MS);
                    write_queue::mark_unknown(&storage.state, entry.id, 0, reason, retry_at)?;
                    sent.changed.pull_requests.push(post.pr_id);
                    sent.next_wake = Some(sent.next_wake.map_or(retry_at, |w| w.min(retry_at)));
                    Ok(Flow::Stop)
                }
                Err(err) => handle_pr_error(
                    github,
                    storage,
                    budget,
                    sent,
                    entry,
                    FailedWrite {
                        pr_id: &post.pr_id,
                        resend_safe: false,
                    },
                    err,
                ),
            }
        }
        Mutation::SubmitPrReview(rev) => {
            let req = NewPrReview {
                pr_id: rev.pr_id.clone(),
                head_oid: rev.head_oid.clone(),
                event: rev.event,
                body: rev.body.clone(),
            };
            match github.submit_pr_review(req).await {
                Ok(metered) => {
                    crate::send::after_write(github, budget, entry.now, sent);
                    crate::send::spend(budget, entry.now, sent, metered.usage);
                    let response = Response::PrReviewSubmitted {
                        pr_review: metered.value.review,
                        updated_decision: metered.value.review_decision,
                    };
                    sent.changed.extend(response.changed());
                    forget_older_refusals(storage, entry.id, &rev.pr_id, |m| {
                        matches!(m, Mutation::SubmitPrReview(_))
                    })?;
                    write_queue::confirm(storage, entry.id, response)?;
                    Ok(Flow::Next)
                }
                Err(err) => {
                    let pr_id = rev.pr_id.clone();
                    handle_pr_error(
                        github,
                        storage,
                        budget,
                        sent,
                        entry,
                        FailedWrite {
                            pr_id: &pr_id,
                            resend_safe: false,
                        },
                        err,
                    )
                }
            }
        }
        Mutation::SetPrDraft(draft) => {
            match github
                .set_pr_draft(draft.pr_id.clone(), draft.is_draft)
                .await
            {
                Ok(metered) => {
                    crate::send::after_write(github, budget, entry.now, sent);
                    crate::send::spend(budget, entry.now, sent, metered.usage);
                    let response = Response::PullRequestUpdated {
                        pull_request: Box::new(metered.value),
                    };
                    sent.changed.extend(response.changed());
                    forget_older_summary_refusals(storage, entry.id, &draft.pr_id)?;
                    write_queue::confirm(storage, entry.id, response)?;
                    Ok(Flow::Next)
                }
                Err(err) => {
                    let pr_id = draft.pr_id.clone();
                    handle_pr_error(
                        github,
                        storage,
                        budget,
                        sent,
                        entry,
                        FailedWrite {
                            pr_id: &pr_id,
                            resend_safe: true,
                        },
                        err,
                    )
                }
            }
        }
        Mutation::SetPrText(text) => {
            sent.changed.pull_requests.push(text.pr_id.clone());
            let mutation = Mutation::SetPrText(text.clone());
            // Settled from the cache when it can be: GitHub already holds the text, or changed it
            // since this edit was made.
            if crate::send::settled_without_sending(storage, entry.id, &mutation)? {
                return Ok(Flow::Next);
            }
            let edit = PrEdit {
                pr_id: text.pr_id.clone(),
                title: (text.field == TextField::Title).then(|| text.target.clone()),
                body: (text.field == TextField::Body).then(|| text.target.clone()),
            };
            let answer = github.edit_pr(edit).await;
            crate::send::after_write(github, budget, entry.now, sent);
            match answer {
                Ok(metered) => {
                    crate::send::spend(budget, entry.now, sent, metered.usage);
                    let response = Response::PrTextEdited {
                        edited_pr: metered.value,
                    };
                    sent.changed.extend(response.changed());
                    crate::send::forget_older_refusals(storage, entry.id, &mutation)?;
                    write_queue::confirm(storage, entry.id, response)?;
                    Ok(Flow::Next)
                }
                Err(err) => {
                    let err = match err {
                        GithubError::GatewayTimeout(m) => GithubError::Network(m),
                        other => other,
                    };
                    match crate::send::classify_idempotent(&err, entry.now, entry.attempts) {
                        Outcome::Retry {
                            not_before,
                            attempts,
                        } => crate::send::retry(storage, sent, entry, err, not_before, attempts),
                        // A refusal also hands its base to the later edits made on top of it.
                        Outcome::Rejected(reason) => {
                            crate::send::reject(storage, entry.id, &mutation, reason)?;
                            Ok(Flow::Next)
                        }
                    }
                }
            }
        }
        Mutation::RetryFailedCheck(retry) => {
            let res = match retry.target {
                RetryCheckTarget::ActionsRun { run_id } => {
                    github
                        .rerun_workflow_run(RerunWorkflowCall {
                            repo: retry.repo.clone(),
                            run_id,
                            failed_only: true,
                        })
                        .await
                }
                RetryCheckTarget::CheckSuite { check_suite_id } => {
                    github
                        .rerequest_check_suite(retry.repo.clone(), check_suite_id)
                        .await
                }
            };
            match res {
                Ok(metered) => {
                    crate::send::after_write(github, budget, entry.now, sent);
                    crate::send::spend(budget, entry.now, sent, metered.usage);
                    forget_older_summary_refusals(storage, entry.id, &retry.pr_id)?;
                    let response = Response::PrCheckRetried {
                        retried_check_pr_id: retry.pr_id,
                    };
                    sent.changed.extend(response.changed());
                    write_queue::confirm(storage, entry.id, response)?;
                    Ok(Flow::Next)
                }
                Err(err) => {
                    let pr_id = retry.pr_id.clone();
                    handle_pr_error(
                        github,
                        storage,
                        budget,
                        sent,
                        entry,
                        FailedWrite {
                            pr_id: &pr_id,
                            resend_safe: false,
                        },
                        err,
                    )
                }
            }
        }
        Mutation::MergePr(merge) => {
            let req = MergePrRequest {
                pr_id: merge.pr_id.clone(),
                expected_head_oid: merge.expected_head_oid.clone(),
                method: merge.method,
            };
            match github.merge_pr(req).await {
                Ok(metered) => {
                    crate::send::after_write(github, budget, entry.now, sent);
                    crate::send::spend(budget, entry.now, sent, metered.usage);
                    let response = Response::PullRequestUpdated {
                        pull_request: Box::new(metered.value),
                    };
                    sent.changed.extend(response.changed());
                    forget_older_summary_refusals(storage, entry.id, &merge.pr_id)?;
                    write_queue::confirm(storage, entry.id, response)?;
                    Ok(Flow::Next)
                }
                Err(err) => {
                    let pr_id = merge.pr_id.clone();
                    handle_pr_error(
                        github,
                        storage,
                        budget,
                        sent,
                        entry,
                        FailedWrite {
                            pr_id: &pr_id,
                            resend_safe: false,
                        },
                        err,
                    )
                }
            }
        }
        Mutation::DeletePrBranch(del) => {
            let req = DeleteRefRequest {
                repo: del.repo.clone(),
                ref_id: del.head_ref_id.clone(),
                ref_name: del.head_ref_name.clone(),
            };
            match github.delete_pr_branch(req).await {
                Ok(metered) => {
                    crate::send::after_write(github, budget, entry.now, sent);
                    crate::send::spend(budget, entry.now, sent, metered.usage);
                    let pr_id = del.pr_id.clone();
                    let response = Response::PrBranchDeleted {
                        deleted_branch_pr_id: del.pr_id,
                    };
                    sent.changed.extend(response.changed());
                    forget_older_summary_refusals(storage, entry.id, &pr_id)?;
                    write_queue::confirm(storage, entry.id, response)?;
                    Ok(Flow::Next)
                }
                Err(err) => {
                    let pr_id = del.pr_id.clone();
                    handle_pr_error(
                        github,
                        storage,
                        budget,
                        sent,
                        entry,
                        FailedWrite {
                            pr_id: &pr_id,
                            resend_safe: true,
                        },
                        err,
                    )
                }
            }
        }
        Mutation::RequestPrReviewer(req) => {
            match github
                .request_pr_reviewer(req.repo.clone(), req.pr_number, req.reviewer_login.clone())
                .await
            {
                Ok(metered) => {
                    crate::send::after_write(github, budget, entry.now, sent);
                    crate::send::spend(budget, entry.now, sent, metered.usage);
                    let response = Response::PrReviewerRequested {
                        reviewer_requested_pr_id: req.pr_id.clone(),
                        requested_reviewer: metered.value,
                    };
                    sent.changed.extend(response.changed());
                    forget_older_summary_refusals(storage, entry.id, &req.pr_id)?;
                    write_queue::confirm(storage, entry.id, response)?;
                    Ok(Flow::Next)
                }
                Err(err) => {
                    let pr_id = req.pr_id.clone();
                    handle_pr_error(
                        github,
                        storage,
                        budget,
                        sent,
                        entry,
                        FailedWrite {
                            pr_id: &pr_id,
                            resend_safe: true,
                        },
                        err,
                    )
                }
            }
        }
        _ => Ok(Flow::Next),
    }
}

/// Reconciles an `unknown` PR comment post by looking up the PR's recent comments by exact text
/// and author before retrying, so a lost response never creates a duplicate comment.
pub(crate) async fn look_up(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    mut post: PostPrComment,
) -> Result<Flow, DbError> {
    let sent_at = post.sent_at.unwrap_or(entry.now.0);
    let due = Timestamp(
        sent_at
            + if post.lookups == 0 {
                LOOKUP_FIRST_WAIT_MS
            } else {
                LOOKUP_SECOND_WAIT_MS
            },
    );
    if entry.now < due {
        let payload =
            serde_json::to_string(&Mutation::PostPrComment(post)).unwrap_or_else(|_| String::new());
        write_queue::look_up_later(
            &storage.state,
            entry.id,
            payload,
            entry.attempts,
            "checking whether GitHub received the comment".into(),
            due,
        )?;
        sent.next_wake = Some(sent.next_wake.map_or(due, |w| w.min(due)));
        return Ok(Flow::Stop);
    }

    let since_ms = sent_at.saturating_sub(LOOKUP_SLACK_MS);
    let query = IssueCommentsQuery {
        repo: post.repo.clone(),
        issue_number: post.pr_number,
        since: Some(Timestamp(since_ms).to_iso()),
    };
    // Comments pard already knew before this post can never be it, even with the same text.
    let known = known_comment_ids(storage, &post.pr_id)?;
    let since_iso = Timestamp(since_ms).to_iso();
    match github.list_comments_of_issue(query).await {
        Ok(metered) => {
            crate::send::spend(budget, entry.now, sent, metered.usage);
            let found = metered.value.into_iter().find(|c| {
                c.body == post.body
                    && c.author_login.eq_ignore_ascii_case(&post.author_login)
                    && c.created_at.as_str() >= since_iso.as_str()
                    && !known.contains(&c.node_id)
            });
            if let Some(comment) = found {
                let pr_comment = PrComment {
                    node_id: comment.node_id,
                    database_id: comment.database_id,
                    pr_id: post.pr_id.clone(),
                    repo: comment.repo,
                    pr_number: comment.issue_number,
                    author_login: comment.author_login,
                    author_avatar_url: comment.author_avatar_url,
                    body: comment.body,
                    created_at: comment.created_at,
                    updated_at: comment.updated_at,
                    write: None,
                };
                let response = Response::PrCommentPosted {
                    pr_local_comment_id: post.local_id,
                    pr_comment,
                };
                sent.changed.extend(response.changed());
                comment_confirmed(storage, entry.id, &post.pr_id)?;
                write_queue::confirm(storage, entry.id, response)?;
                Ok(Flow::Next)
            } else {
                post.lookups += 1;
                let payload = serde_json::to_string(&Mutation::PostPrComment(post.clone()))
                    .unwrap_or_else(|_| String::new());
                if post.lookups < 2 {
                    let retry_at = Timestamp(sent_at + LOOKUP_SECOND_WAIT_MS);
                    write_queue::look_up_later(
                        &storage.state,
                        entry.id,
                        payload,
                        entry.attempts,
                        "checking whether GitHub received the comment".into(),
                        retry_at,
                    )?;
                    sent.next_wake = Some(sent.next_wake.map_or(retry_at, |w| w.min(retry_at)));
                    Ok(Flow::Stop)
                } else {
                    write_queue::send_again(
                        &storage.state,
                        entry.id,
                        payload,
                        "comment not found on GitHub; retrying".into(),
                    )?;
                    Ok(Flow::Next)
                }
            }
        }
        Err(err) => {
            let retry_at = Timestamp(entry.now.0 + LOOKUP_FIRST_WAIT_MS);
            write_queue::mark_unknown(
                &storage.state,
                entry.id,
                entry.attempts + 1,
                err.to_string(),
                retry_at,
            )?;
            sent.next_wake = Some(sent.next_wake.map_or(retry_at, |w| w.min(retry_at)));
            Ok(Flow::Stop)
        }
    }
}

/// The PR a failed write was for, and whether sending it twice does no harm (a draft toggle or a
/// branch delete; not a review, a check re-run or a merge).
#[derive(Clone, Copy)]
struct FailedWrite<'a> {
    pr_id: &'a str,
    resend_safe: bool,
}

/// A failed PR write; `resend_safe` says whether sending it twice does no harm. A lost answer to a write that is not safe to send twice (a review, a
/// check re-run, a merge) becomes `unknown` and is never sent again blindly (shared contract);
/// other transient failures wait a growing backoff, or the rate limit; the rest are refused.
fn handle_pr_error(
    github: &dyn Github,
    storage: &Storage,
    budget: &mut Budget,
    sent: &mut Sent,
    entry: Sending,
    failed: FailedWrite<'_>,
    err: GithubError,
) -> Result<Flow, DbError> {
    let FailedWrite { pr_id, resend_safe } = failed;
    // The call went out: count it and read the rate-limit headers it brought.
    crate::send::after_write(github, budget, entry.now, sent);
    sent.changed.pull_requests.push(pr_id.to_string());
    if let GithubError::NoAnswer(reason) = &err
        && !resend_safe
    {
        write_queue::mark_unknown(
            &storage.state,
            entry.id,
            entry.attempts,
            format!("GitHub did not answer; check GitHub before trying again ({reason})"),
            entry.now,
        )?;
        return Ok(Flow::Stop);
    }
    // A gateway timeout is GitHub's own trouble, like a lost network.
    let err = match err {
        GithubError::GatewayTimeout(msg) => GithubError::Network(msg),
        other => other,
    };
    match crate::send::classify_idempotent(&err, entry.now, entry.attempts) {
        Outcome::Retry {
            not_before,
            attempts,
        } => crate::send::retry(storage, sent, entry, err, not_before, attempts),
        Outcome::Rejected(reason) => {
            write_queue::reject(&storage.state, entry.id, reason)?;
            Ok(Flow::Next)
        }
    }
}

/// Clears prior rejected summary-level mutations for `pr_id` once a newer mutation succeeds so a
/// confirmed merge or branch deletion does not remain stuck showing an earlier refusal.
fn forget_older_summary_refusals(
    storage: &Storage,
    id: crate::replica::write_queue::MutationId,
    pr_id: &str,
) -> Result<(), DbError> {
    forget_older_refusals(storage, id, pr_id, is_summary_write)
}

/// The PR writes whose state shows on the summary (and the list row); comments and reviews
/// show on the detail only.
pub(crate) fn is_summary_write(m: &Mutation) -> bool {
    matches!(
        m,
        Mutation::SetPrDraft(_)
            | Mutation::SetPrText(_)
            | Mutation::MergePr(_)
            | Mutation::DeletePrBranch(_)
            | Mutation::RetryFailedCheck(_)
            | Mutation::RequestPrReviewer(_)
    )
}

/// Clears prior rejected entries for `pr_id` that `same_kind` picks once a newer one succeeds.
fn forget_older_refusals(
    storage: &Storage,
    id: crate::replica::write_queue::MutationId,
    pr_id: &str,
    same_kind: impl Fn(&Mutation) -> bool,
) -> Result<(), DbError> {
    for entry in write_queue::rejected_before(&storage.state, id)? {
        if let Some(m) = Mutation::parse(&entry.payload)
            && same_kind(&m)
            && m.pr_id() == Some(pr_id)
        {
            write_queue::remove(&storage.state, entry.id)?;
        }
    }
    Ok(())
}

/// A PR comment GitHub holds: its saved draft is no longer needed (kept until now so a refusal
/// gives it back), and earlier refused posts on the PR are settled.
fn comment_confirmed(
    storage: &Storage,
    id: crate::replica::write_queue::MutationId,
    pr_id: &str,
) -> Result<(), DbError> {
    crate::local::draft::save(&storage.state, format!("pr_comment:{pr_id}"), String::new())?;
    forget_older_refusals(storage, id, pr_id, |m| {
        matches!(m, Mutation::PostPrComment(_))
    })
}

/// The ids of `pr_id`'s comments already in `cache.db`.
fn known_comment_ids(
    storage: &Storage,
    pr_id: &str,
) -> Result<std::collections::HashSet<String>, DbError> {
    let pr_id = pr_id.to_string();
    storage.cache_reader.call(move |c| {
        let mut stmt = c.prepare_cached("SELECT node_id FROM pr_comment WHERE pr_id = ?1")?;
        let rows = stmt.query_map([&pr_id], |r| r.get::<_, String>(0))?;
        rows.collect()
    })
}
