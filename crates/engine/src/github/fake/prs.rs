//! In-memory GitHub pull request, review, check, and job-step state for `FakeGithub`.

use std::collections::{BTreeMap, VecDeque};

use crate::github::{
    DeleteRefRequest, GithubError, MUTATION_POINTS, MergePrRequest, Metered, NewPrReview,
    PrDetailCollectionPage, PrDetailQuery, PrEdit, PrHeadChecks, PullRequestsPage,
    PullRequestsQuery, SubmittedPrReview, Usage,
};
use crate::model::{Comment, RepoRef};
use crate::prs::{
    ActionsJobRef, CheckContext, EditedPullRequest, FailedStep, PrAuthor, PrComment,
    PrDetailCollection, PrFile, PrReview, PrState, PrTimelineEvent, RemotePullRequest,
    RequestedReviewer, ReviewDecision, ReviewEvent,
};

#[derive(Debug, Default)]
pub(super) struct PrStateStore {
    /// `node_id` → PR
    pub(super) prs: BTreeMap<String, RemotePullRequest>,
    /// `(repo_full, head_oid)` → checks
    pub(super) checks: BTreeMap<(String, String), Vec<CheckContext>>,
    /// `pr_id` → reviews
    pub(super) reviews: BTreeMap<String, Vec<PrReview>>,
    /// `pr_id` → comments
    pub(super) comments: BTreeMap<String, Vec<PrComment>>,
    /// `pr_id` → timeline
    pub(super) timeline: BTreeMap<String, Vec<PrTimelineEvent>>,
    /// `pr_id` → files
    pub(super) files: BTreeMap<String, Vec<PrFile>>,
    /// `job_id` → failed steps
    pub(super) job_steps: BTreeMap<u64, Vec<FailedStep>>,
    /// Repos where `list_pull_requests` returns `GatewayTimeout` when `per_page > limit`.
    pub(super) max_page_size: BTreeMap<RepoRef, u32>,
    /// Optional page size for PR detail collections in paging tests.
    pub(super) detail_page_size: Option<usize>,
    /// Scripted merge refusals per PR ID.
    pub(super) merge_refusals: BTreeMap<String, String>,
    /// Scripted branch delete refusals per ref ID.
    pub(super) branch_delete_refusals: BTreeMap<String, String>,
    /// Scripted review-request refusals per reviewer login (lowercase).
    pub(super) reviewer_refusals: BTreeMap<String, String>,
    /// One-shot stale `head_oid` override for `read_pr_detail_collection(Checks)` per PR ID,
    /// simulating a late old-head response arriving after the PR moved to a newer head.
    pub(super) stale_checks_head_once: BTreeMap<String, String>,
    /// Recorded `rerequest_check_suite` calls `(repo, check_suite_id)`.
    pub(super) rerequest_suite_calls: Vec<(RepoRef, u64)>,
    /// Counter for created PR comments / reviews.
    pub(super) next_id: u64,
    /// Scripted failures for the next `read_actions_job_steps` calls, one each, in order.
    pub(super) job_step_failures: VecDeque<GithubError>,
    /// One-shot failure for the next `list_pull_requests` page after the first, per repository.
    pub(super) later_page_failures: BTreeMap<RepoRef, GithubError>,
}

impl super::FakeGithub {
    /// Makes the next failed-step lookups fail with `errors`, one each, in order. A failed call
    /// is charged nothing.
    pub fn fail_next_job_steps(&self, errors: Vec<GithubError>) {
        self.lock().prs.job_step_failures.extend(errors);
    }

    /// Makes the next PR list page of `repo` after its first fail once with `error`.
    pub fn fail_next_later_pr_page(&self, repo: RepoRef, error: GithubError) {
        self.lock().prs.later_page_failures.insert(repo, error);
    }
}

impl PrStateStore {
    pub(super) fn next_seq(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// The `ETag` of `GET /repos/{o}/{r}/pulls?sort=updated&per_page=1`. On GitHub it follows
    /// the newest pull request, so every change that moves a pull request's `updated_at` moves
    /// it, and a check finishing does not (api-proof.md › Part 2). The fake hashes every pull
    /// request of `repo` as it is stored, leaving out its check rollup; checks themselves live
    /// apart (`put_pr_checks`), so they never move it either.
    pub(super) fn probe_etag(&self, repo: &RepoRef) -> String {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hasher = DefaultHasher::new();
        for pr in self.prs.values().filter(|pr| &pr.repo == repo) {
            let without_checks = RemotePullRequest {
                check_rollup: Default::default(),
                ..pr.clone()
            };
            format!("{without_checks:?}").hash(&mut hasher);
        }
        format!("W/\"pr{:016x}\"", hasher.finish())
    }

    pub(super) fn list_pull_requests(
        &mut self,
        query: &PullRequestsQuery,
    ) -> Result<Metered<PullRequestsPage>, GithubError> {
        if query.after.is_some()
            && let Some(error) = self.later_page_failures.remove(&query.repo)
        {
            return Err(error);
        }
        if let Some(&limit) = self.max_page_size.get(&query.repo)
            && query.per_page > limit
        {
            return Err(GithubError::GatewayTimeout(format!(
                "502 Bad Gateway for {} at per_page={}",
                query.repo.full_name(),
                query.per_page
            )));
        }

        let mut all: Vec<RemotePullRequest> = self
            .prs
            .values()
            .filter(|pr| pr.repo == query.repo)
            .cloned()
            .collect();
        // Descending UPDATED_AT, tie-broken deterministically by node_id descending.
        all.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.node_id.cmp(&a.node_id))
        });

        let start = query
            .after
            .as_deref()
            .and_then(|c| c.parse::<usize>().ok())
            .unwrap_or(0);
        let per_page = usize::try_from(query.per_page.max(1)).unwrap_or(50);
        let slice_end = (start + per_page).min(all.len());
        let page_prs = if start < all.len() {
            all[start..slice_end].to_vec()
        } else {
            Vec::new()
        };
        let end_cursor = if slice_end < all.len() {
            Some(slice_end.to_string())
        } else {
            None
        };

        Ok(Metered {
            value: PullRequestsPage {
                prs: page_prs,
                end_cursor,
            },
            usage: Usage::graphql(1),
        })
    }

    pub(super) fn read_pr_head_checks(
        &self,
        pr_ids: &[String],
    ) -> Result<Metered<Vec<PrHeadChecks>>, GithubError> {
        let mut out = Vec::new();
        for id in pr_ids {
            if let Some(pr) = self.prs.get(id) {
                let checks = self
                    .checks
                    .get(&(pr.repo.full_name(), pr.head_oid.clone()))
                    .cloned()
                    .unwrap_or_default();
                out.push(PrHeadChecks {
                    pr_id: pr.node_id.clone(),
                    repo: pr.repo.clone(),
                    head_oid: pr.head_oid.clone(),
                    check_rollup: pr.check_rollup,
                    checks,
                });
            }
        }
        Ok(Metered {
            value: out,
            usage: Usage::graphql(1),
        })
    }

    pub(super) fn read_pr_detail_collection(
        &mut self,
        query: &PrDetailQuery,
    ) -> Result<Metered<PrDetailCollectionPage>, GithubError> {
        let pr = self
            .prs
            .get(&query.pr_id)
            .ok_or_else(|| GithubError::NotFound(query.pr_id.clone()))?;
        let start = query
            .after
            .as_deref()
            .and_then(|c| c.parse::<usize>().ok())
            .unwrap_or(0);
        let limit = self.detail_page_size.unwrap_or(50);

        let mut page = PrDetailCollectionPage {
            body: Some(pr.body.clone()),
            closing_issue_ids: Some(pr.closing_issue_ids.clone()),
            head_oid: pr.head_oid.clone(),
            ..PrDetailCollectionPage::default()
        };

        match query.collection {
            PrDetailCollection::Reviews => {
                let all = self.reviews.get(&query.pr_id).cloned().unwrap_or_default();
                let (slice, next) = paginate(&all, start, limit);
                page.reviews = slice;
                page.end_cursor = next;
            }
            PrDetailCollection::Comments => {
                let all = self.comments.get(&query.pr_id).cloned().unwrap_or_default();
                let (slice, next) = paginate(&all, start, limit);
                page.comments = slice;
                page.end_cursor = next;
            }
            PrDetailCollection::Timeline => {
                let all = self.timeline.get(&query.pr_id).cloned().unwrap_or_default();
                let (slice, next) = paginate(&all, start, limit);
                page.timeline = slice;
                page.end_cursor = next;
            }
            PrDetailCollection::Files => {
                let all = self.files.get(&query.pr_id).cloned().unwrap_or_default();
                let (slice, next) = paginate(&all, start, limit);
                page.files = slice;
                page.end_cursor = next;
            }
            PrDetailCollection::Checks => {
                let effective_head = self
                    .stale_checks_head_once
                    .remove(&query.pr_id)
                    .unwrap_or_else(|| pr.head_oid.clone());
                page.head_oid = effective_head.clone();
                let all = self
                    .checks
                    .get(&(pr.repo.full_name(), effective_head))
                    .cloned()
                    .unwrap_or_default();
                let (slice, next) = paginate(&all, start, limit);
                page.checks = slice;
                page.end_cursor = next;
            }
        }

        Ok(Metered {
            value: page,
            usage: Usage::graphql(1),
        })
    }

    pub(super) fn read_actions_job_steps(
        &mut self,
        job: &ActionsJobRef,
    ) -> Result<Metered<Vec<FailedStep>>, GithubError> {
        if let Some(error) = self.job_step_failures.pop_front() {
            return Err(error);
        }
        let steps = self.job_steps.get(&job.job_id).cloned().unwrap_or_default();
        Ok(Metered {
            value: steps,
            usage: Usage::rest(1),
        })
    }

    pub(super) fn add_pr_comment(
        &mut self,
        pr_id: &str,
        body: String,
        viewer: &str,
        now_iso: String,
    ) -> Result<(PrComment, Comment), GithubError> {
        let pr = self
            .prs
            .get(pr_id)
            .cloned()
            .ok_or_else(|| GithubError::NotFound(pr_id.to_string()))?;
        let seq = self.next_seq();
        let node_id = format!("PRRC_fake_{seq}");
        let pr_comment = PrComment {
            node_id: node_id.clone(),
            database_id: 50_000 + seq,
            pr_id: pr.node_id.clone(),
            repo: pr.repo.clone(),
            pr_number: pr.number,
            author_login: viewer.to_string(),
            author_avatar_url: String::new(),
            body: body.clone(),
            created_at: now_iso.clone(),
            updated_at: now_iso.clone(),
            write: None,
        };
        self.comments
            .entry(pr.node_id.clone())
            .or_default()
            .push(pr_comment.clone());

        let issue_comment = Comment {
            node_id,
            database_id: 50_000 + seq,
            repo: pr.repo,
            issue_number: pr.number,
            author_login: viewer.to_string(),
            author_avatar_url: String::new(),
            body,
            created_at: now_iso.clone(),
            updated_at: now_iso,
        };
        Ok((pr_comment, issue_comment))
    }

    pub(super) fn submit_pr_review(
        &mut self,
        req: NewPrReview,
        viewer: &str,
        now_iso: String,
    ) -> Result<Metered<SubmittedPrReview>, GithubError> {
        let pr = self
            .prs
            .get_mut(&req.pr_id)
            .ok_or_else(|| GithubError::NotFound(req.pr_id.clone()))?;
        if pr.author.login.eq_ignore_ascii_case(viewer) {
            return Err(GithubError::Unexpected(
                "Can not approve or request changes on your own pull request".into(),
            ));
        }
        if req.event == ReviewEvent::RequestChanges && req.body.trim().is_empty() {
            return Err(GithubError::Unexpected(
                "Body can't be blank when requesting changes".into(),
            ));
        }
        let decision = match req.event {
            ReviewEvent::Approve => ReviewDecision::Approved,
            ReviewEvent::RequestChanges => ReviewDecision::ChangesRequested,
        };
        pr.review_decision = decision;
        pr.updated_at = now_iso.clone();
        let pr_id = pr.node_id.clone();

        let seq = self.next_seq();
        let review = PrReview {
            node_id: format!("PRR_fake_{seq}"),
            pr_id: pr_id.clone(),
            author: PrAuthor {
                login: viewer.to_string(),
                avatar_url: String::new(),
                is_bot: false,
            },
            state: req.event.review_state(),
            body: req.body,
            commit_oid: req.head_oid,
            submitted_at: now_iso,
            write: None,
        };
        self.reviews.entry(pr_id).or_default().push(review.clone());
        Ok(Metered {
            value: SubmittedPrReview {
                review,
                review_decision: Some(decision),
            },
            usage: Usage::graphql(MUTATION_POINTS),
        })
    }

    pub(super) fn edit_pr(
        &mut self,
        edit: PrEdit,
        now_iso: String,
    ) -> Result<Metered<EditedPullRequest>, GithubError> {
        let pr = self
            .prs
            .get_mut(&edit.pr_id)
            .ok_or_else(|| GithubError::NotFound(edit.pr_id.clone()))?;
        if let Some(title) = edit.title {
            pr.title = title;
        }
        if let Some(body) = edit.body {
            pr.body = body;
        }
        pr.updated_at = now_iso;
        Ok(Metered {
            value: EditedPullRequest {
                edited_pr_id: pr.node_id.clone(),
                title: pr.title.clone(),
                body: pr.body.clone(),
                updated_at: pr.updated_at.clone(),
            },
            usage: Usage::graphql(MUTATION_POINTS),
        })
    }

    /// Gives the conversation comment `node_id` a new body, if it is one of a PR's.
    pub(super) fn edit_comment(&mut self, node_id: &str, body: &str, now_iso: &str) {
        for comment in self.comments.values_mut().flatten() {
            if comment.node_id == node_id {
                comment.body = body.to_string();
                comment.updated_at = now_iso.to_string();
            }
        }
    }

    /// Takes the conversation comment `node_id` out of its PR, if it is one of a PR's.
    pub(super) fn delete_comment(&mut self, node_id: &str) {
        for comments in self.comments.values_mut() {
            comments.retain(|c| c.node_id != node_id);
        }
    }

    pub(super) fn set_pr_draft(
        &mut self,
        pr_id: &str,
        is_draft: bool,
        now_iso: String,
    ) -> Result<Metered<RemotePullRequest>, GithubError> {
        let pr = self
            .prs
            .get_mut(pr_id)
            .ok_or_else(|| GithubError::NotFound(pr_id.to_string()))?;
        pr.is_draft = is_draft;
        pr.updated_at = now_iso;
        Ok(Metered {
            value: pr.clone(),
            usage: Usage::graphql(MUTATION_POINTS),
        })
    }

    pub(super) fn rerequest_check_suite(
        &mut self,
        repo: RepoRef,
        check_suite_id: u64,
    ) -> Result<Metered<()>, GithubError> {
        self.rerequest_suite_calls.push((repo, check_suite_id));
        Ok(Metered {
            value: (),
            usage: Usage::rest(1),
        })
    }

    pub(super) fn merge_pr(
        &mut self,
        req: MergePrRequest,
        now_iso: String,
    ) -> Result<Metered<RemotePullRequest>, GithubError> {
        if let Some(reason) = self.merge_refusals.get(&req.pr_id) {
            return Err(GithubError::Unexpected(reason.clone()));
        }
        let pr = self
            .prs
            .get_mut(&req.pr_id)
            .ok_or_else(|| GithubError::NotFound(req.pr_id.clone()))?;
        if pr.state != PrState::Open {
            return Err(GithubError::Unexpected("Pull request is not open".into()));
        }
        if pr.is_draft {
            return Err(GithubError::Unexpected(
                "Pull request is still a draft".into(),
            ));
        }
        if !req.expected_head_oid.is_empty() && pr.head_oid != req.expected_head_oid {
            return Err(GithubError::Unexpected(format!(
                "Head branch was modified (expected {}, found {})",
                req.expected_head_oid, pr.head_oid
            )));
        }
        pr.state = PrState::Merged;
        pr.merged_at = Some(now_iso.clone());
        pr.updated_at = now_iso;
        Ok(Metered {
            value: pr.clone(),
            usage: Usage::graphql(MUTATION_POINTS),
        })
    }

    pub(super) fn delete_pr_branch(
        &mut self,
        req: DeleteRefRequest,
    ) -> Result<Metered<()>, GithubError> {
        if let Some(reason) = self.branch_delete_refusals.get(&req.ref_id) {
            return Err(GithubError::Unexpected(reason.clone()));
        }
        for pr in self.prs.values_mut() {
            if pr.head_ref_id.as_deref() == Some(req.ref_id.as_str()) {
                pr.head_branch_deleted = true;
            }
        }
        Ok(Metered {
            value: (),
            usage: Usage::graphql(MUTATION_POINTS),
        })
    }

    /// Adds `login` to the PR's requested reviewers, as GitHub does: the author cannot be asked
    /// (`422`), asking twice keeps one entry, and a scripted refusal answers its reason.
    pub(super) fn request_pr_reviewer(
        &mut self,
        repo: &RepoRef,
        number: u64,
        login: &str,
        now_iso: String,
    ) -> Result<Metered<RequestedReviewer>, GithubError> {
        if let Some(reason) = self.reviewer_refusals.get(&login.to_ascii_lowercase()) {
            return Err(GithubError::Unexpected(reason.clone()));
        }
        let pr = self
            .prs
            .values_mut()
            .find(|p| &p.repo == repo && p.number == number)
            .ok_or_else(|| GithubError::NotFound(format!("{}#{number}", repo.full_name())))?;
        if pr.author.login.eq_ignore_ascii_case(login) {
            return Err(GithubError::Unexpected(
                "Review cannot be requested from pull request author.".into(),
            ));
        }
        let reviewer = RequestedReviewer {
            login: login.to_string(),
            avatar_url: format!("https://avatars.example/{login}"),
            is_team: false,
        };
        if !pr
            .requested_reviewers
            .iter()
            .any(|r| !r.is_team && r.login.eq_ignore_ascii_case(login))
        {
            pr.requested_reviewers.push(reviewer.clone());
            pr.updated_at = now_iso;
        }
        Ok(Metered {
            value: reviewer,
            usage: Usage::rest(1),
        })
    }
}

fn paginate<T: Clone>(items: &[T], start: usize, limit: usize) -> (Vec<T>, Option<String>) {
    if start >= items.len() {
        return (Vec::new(), None);
    }
    let end = (start + limit).min(items.len());
    let next = if end < items.len() {
        Some(end.to_string())
    } else {
        None
    };
    (items[start..end].to_vec(), next)
}
