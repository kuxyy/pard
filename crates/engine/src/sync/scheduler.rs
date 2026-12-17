//! The Scheduler behind `advance` (ADR-0008 decision 1): the caller drives time.
//!
//! Each scope (today, one repository for the issues Reader) is due at its last read plus its
//! interval. The interval depends on attention and is stretched by the Budget. Because "due" is
//! computed from the last read, focusing the window makes anything older than the short interval
//! due at once. One `advance` runs every due read, in order, and says when to call it again.
//!
//! Reads run one at a time, so they never pass ADR-0004's 4 at once (only the sources picker may
//! run beside them). A scope also waits while the Budget holds its limit, and a scope that hit a
//! secondary limit waits its `retry-after` alone: the other scopes go on (ADR-0004 point 4).
//!
//! While some scope was never fully read, the Scheduler tells a listener how its initial read
//! goes: at the start of each `advance`, after each page and when a read ends. It costs no call:
//! the counts come from the pages read anyway.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::clock::{Clock, Timestamp};
use crate::db::{Storage, Writer};
use crate::github::{Github, GithubError, RateReading, RateResource, Usage};
use crate::model::RepoRef;
use crate::prs::{CollectionLoadState, PrDetailCollection, PrDetailDemand};
use crate::replica::{self, Changed};

use super::budget::{self, Budget, Holds};
use super::{
    OnPage, Read, SoFar, SyncError, comments, issues, links, notifications, planning, prs, releases,
};

/// Whether the user is looking at the app (ADR-0004 point 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attention {
    Focused,
    Background,
}

/// Where the first full read of one scope stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitialPhase {
    /// Never fully read, and not being read now: not due yet, held by the Budget, or its last
    /// try failed (the failure is in `Advanced::failed`).
    Waiting,
    Reading,
    /// Fully read once, in this run or an earlier one (its cursor is in `cache.db`).
    Done,
}

/// The initial read of one scope, for the main screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialRead {
    /// For people: `issues of kuxyy/pard`.
    pub what: String,
    pub phase: InitialPhase,
    /// Pages and items read so far in this run; zero for a scope done in an earlier run.
    pub pages: u32,
    /// Known from GitHub's `Link` header (issues), or once the last page arrives.
    pub pages_total: Option<u32>,
    pub items: u32,
}

/// Hears every scope's initial read, in the order of the sources.
pub type InitialReadListener = Arc<dyn Fn(&[InitialRead]) + Send + Sync>;

/// What one Reader reads: a repository's issues, comments, links, PRs, head checks, releases,
/// tags, milestones or Actions, what the repositories offer to plan with, or the account's
/// notifications.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Scope {
    Issues(RepoRef),
    Comments(RepoRef),
    /// The links of every chosen repository, in reads batched across them (Issue #31): one
    /// scope for the account, sorted. Another set of repositories is another scope, so a
    /// repository just chosen has its links read at once.
    Links(Vec<RepoRef>),
    Notifications,
    Releases(RepoRef),
    Tags(RepoRef),
    Milestones(RepoRef),
    ActionsWorkflows(RepoRef),
    ActionsRuns(RepoRef),
    PullRequests(RepoRef),
    /// The head checks of every chosen repository's open PRs, in batched reads: one scope for
    /// the account, whose repositories are those of the `PullRequests` scopes.
    PrChecks,
    /// What every chosen repository offers to plan with (ADR-0012), in one batched query for 1
    /// GraphQL point: one scope for the account, sorted, like the links.
    Planning(Vec<RepoRef>),
}

/// Issues and comments: an agent's change shows up within 30 s while focused (PRD), so
/// 25 s leaves room for the read itself. In the background, every 5 minutes.
pub(crate) const FOCUSED_MS: i64 = 25_000;
pub(crate) const BACKGROUND_MS: i64 = 5 * 60_000;

/// Notifications minimum focused poll interval (60 s, or higher when GitHub advertises
/// `X-Poll-Interval`).
pub(crate) const NOTIFICATIONS_FOCUSED_MS: i64 = 60_000;

/// Active Actions runs refresh within 15 s under normal budget (PRD / M9 contract): 10 s leaves
/// headroom for the read itself.
pub(crate) const ACTIONS_ACTIVE_FOCUSED_MS: i64 = 10_000;

/// Links are read again in full, so they get a long interval (architecture.md › Sync).
pub(crate) const LINKS_FOCUSED_MS: i64 = 10 * 60_000;
pub(crate) const LINKS_BACKGROUND_MS: i64 = 60 * 60_000;

/// The planning definitions change rarely and have no free probe (a token with `repo` cannot
/// use `GET /user/issue-fields`): every hour focused, every 6 hours in the background. A
/// refresh, and an issue that shows something the definitions lack, read them at once.
pub(crate) const PLANNING_FOCUSED_MS: i64 = 60 * 60_000;
pub(crate) const PLANNING_BACKGROUND_MS: i64 = 6 * 60 * 60_000;

/// PR list: 25 s focused (free REST `304` probe when unchanged, Issue #29), 10 min background.
pub(crate) const PR_LIST_FOCUSED_MS: i64 = FOCUSED_MS;
pub(crate) const PR_LIST_BACKGROUND_MS: i64 = 10 * 60_000;

/// Head checks for viewer, agent, and visible open PRs: 50 s focused (within the 60 s PRD budget),
/// 10 min background.
pub(crate) const PR_CHECKS_FOCUSED_MS: i64 = 50_000;
pub(crate) const PR_CHECKS_BACKGROUND_MS: i64 = 10 * 60_000;

impl Scope {
    /// For people: `issues of kuxyy/pard`.
    pub(crate) fn describe(&self) -> String {
        match self {
            Scope::Issues(repo) => format!("issues of {}", repo.full_name()),
            Scope::Comments(repo) => format!("comments of {}", repo.full_name()),
            Scope::Links(repos) => match repos.as_slice() {
                [repo] => format!("links of {}", repo.full_name()),
                _ => format!("links of {} repositories", repos.len()),
            },
            Scope::Notifications => "notifications".to_string(),
            Scope::Releases(repo) => format!("releases of {}", repo.full_name()),
            Scope::Tags(repo) => format!("tags of {}", repo.full_name()),
            Scope::Milestones(repo) => format!("milestones of {}", repo.full_name()),
            Scope::ActionsWorkflows(repo) => format!("workflows of {}", repo.full_name()),
            Scope::ActionsRuns(repo) => format!("runs of {}", repo.full_name()),
            Scope::PullRequests(repo) => format!("pull requests of {}", repo.full_name()),
            Scope::PrChecks => "pull request checks".to_string(),
            Scope::Planning(repos) => match repos.as_slice() {
                [repo] => format!("planning options of {}", repo.full_name()),
                _ => format!("planning options of {} repositories", repos.len()),
            },
        }
    }

    /// The Reader and key of each cursor saved when a full read finishes: one, or one per
    /// repository for the links.
    fn cursors(&self) -> Vec<(&'static str, String)> {
        let one = match self {
            Scope::Links(repos) => {
                return repos
                    .iter()
                    .map(|repo| (links::READER, repo.full_name()))
                    .collect();
            }
            // Never part of the initial read: no cursor.
            Scope::Planning(_) => return Vec::new(),
            Scope::Issues(repo) => (issues::READER, repo.full_name()),
            Scope::Comments(repo) => (comments::READER, repo.full_name()),
            Scope::Notifications => (notifications::READER, notifications::SCOPE_KEY.to_string()),
            Scope::Releases(repo) => (releases::RELEASES_READER, repo.full_name()),
            Scope::Tags(repo) => (releases::TAGS_READER, repo.full_name()),
            Scope::Milestones(repo) => (releases::MILESTONES_READER, repo.full_name()),
            Scope::ActionsWorkflows(repo) => {
                (crate::actions::sync::READER_WORKFLOWS, repo.full_name())
            }
            Scope::ActionsRuns(repo) => (crate::actions::sync::READER_RUNS, repo.full_name()),
            Scope::PullRequests(repo) => (prs::PR_READER, repo.full_name()),
            Scope::PrChecks => (prs::CHECKS_READER, prs::CHECKS_SCOPE_KEY.to_string()),
        };
        vec![one]
    }

    /// Whether the main screen's initial read lists it. Releases, tags and milestones are
    /// long-interval background reads (milestone 10), Actions have their own screen
    /// (milestone 9), head checks only refresh PRs the list already read: none holds back "Reading your issues".
    fn in_initial_read(&self) -> bool {
        !matches!(
            self,
            Scope::Releases(_)
                | Scope::Tags(_)
                | Scope::Milestones(_)
                | Scope::ActionsWorkflows(_)
                | Scope::ActionsRuns(_)
                | Scope::PrChecks
                | Scope::Planning(_)
        )
    }

    /// Whether an unchanged read is a free conditional probe (`304`), so a manual refresh may
    /// run it at once (Issue #33). Links, head checks and the planning definitions spend GraphQL
    /// on every read: they keep their interval.
    fn probed(&self) -> bool {
        !matches!(self, Scope::Links(_) | Scope::PrChecks | Scope::Planning(_))
    }

    /// The limit its reads spend.
    fn resource(&self) -> RateResource {
        match self {
            Scope::Issues(_)
            | Scope::Comments(_)
            | Scope::Notifications
            | Scope::Releases(_)
            | Scope::Tags(_)
            | Scope::Milestones(_)
            | Scope::ActionsWorkflows(_)
            | Scope::ActionsRuns(_) => RateResource::Rest,
            Scope::Links(_) | Scope::PullRequests(_) | Scope::PrChecks | Scope::Planning(_) => {
                RateResource::Graphql
            }
        }
    }

    fn base_interval(&self, attention: Attention, notifications_poll_ms: i64) -> i64 {
        match (self, attention) {
            (
                Scope::Links(_)
                | Scope::Releases(_)
                | Scope::Tags(_)
                | Scope::Milestones(_)
                | Scope::ActionsWorkflows(_),
                Attention::Focused,
            ) => LINKS_FOCUSED_MS,
            (
                Scope::Links(_)
                | Scope::Releases(_)
                | Scope::Tags(_)
                | Scope::Milestones(_)
                | Scope::ActionsWorkflows(_),
                Attention::Background,
            ) => LINKS_BACKGROUND_MS,
            (Scope::Notifications, Attention::Focused) => {
                NOTIFICATIONS_FOCUSED_MS.max(notifications_poll_ms)
            }
            (Scope::Notifications, Attention::Background) => {
                BACKGROUND_MS.max(notifications_poll_ms)
            }
            (Scope::PullRequests(_), Attention::Focused) => PR_LIST_FOCUSED_MS,
            (Scope::PullRequests(_), Attention::Background) => PR_LIST_BACKGROUND_MS,
            (Scope::PrChecks, Attention::Focused) => PR_CHECKS_FOCUSED_MS,
            (Scope::PrChecks, Attention::Background) => PR_CHECKS_BACKGROUND_MS,
            (Scope::Planning(_), Attention::Focused) => PLANNING_FOCUSED_MS,
            (Scope::Planning(_), Attention::Background) => PLANNING_BACKGROUND_MS,
            (_, Attention::Focused) => FOCUSED_MS,
            (_, Attention::Background) => BACKGROUND_MS,
        }
    }
}

/// What one `advance` did.
#[derive(Debug)]
pub(crate) struct Advanced {
    /// When to call `advance` again, unless an action or a focus change comes first.
    pub(crate) next_wake: Timestamp,
    pub(crate) spent: Usage,
    /// Each scope is read at most once per `advance`, so each id appears once.
    pub(crate) changed: Changed,
    /// Reads that failed; they are tried again at their next interval.
    pub(crate) failed: Vec<(Scope, SyncError)>,
}

pub(crate) struct Scheduler {
    github: Arc<dyn Github>,
    clock: Arc<dyn Clock>,
    scopes: Vec<Scope>,
    last_read: HashMap<Scope, Timestamp>,
    /// Scopes that hit a secondary limit, until when they wait.
    paused: HashMap<Scope, Timestamp>,
    budget: Budget,
    /// Each scope's initial read, filled at the start of `advance`.
    initial: HashMap<Scope, (InitialPhase, SoFar)>,
    listener: Option<InitialReadListener>,
    /// Server-advertised `X-Poll-Interval` for `/notifications`, in ms (floored at 60 s).
    notifications_poll_ms: i64,
    /// Viewer login for PR author classification and head-check targeting.
    viewer_login: Option<String>,
    /// Known agent logins for PR author classification and head-check targeting.
    known_agents: Vec<String>,
    /// Currently visible open PR IDs whose head checks refresh on the short interval.
    visible_pr_ids: HashSet<String>,
    /// Queued on-demand PR detail collection fetches, drained during `advance`.
    pr_detail_demands: VecDeque<PrDetailDemand>,
    /// Per-(pr_id, collection) load state exposed to the UI.
    pr_detail_states: HashMap<(String, PrDetailCollection), CollectionLoadState>,
    /// Until when on-demand reads of a limit wait after one of them hit that limit.
    demand_paused: Holds,
    /// The Budget's stretch at the start of the current `advance`, for reads that space out
    /// extra requests of their own (the Runs Reader's job reads for stuck runs).
    stretch: i64,
    /// Project sync (ADR-0013): not a scope, since it belongs to no chosen source.
    project_sync: crate::project_sync::Runtime,
}

impl Scheduler {
    pub(crate) fn new(github: Arc<dyn Github>, clock: Arc<dyn Clock>, scopes: Vec<Scope>) -> Self {
        Scheduler {
            github,
            clock,
            scopes,
            last_read: HashMap::new(),
            paused: HashMap::new(),
            budget: Budget::default(),
            initial: HashMap::new(),
            listener: None,
            notifications_poll_ms: NOTIFICATIONS_FOCUSED_MS,
            viewer_login: None,
            known_agents: Vec::new(),
            visible_pr_ids: HashSet::new(),
            pr_detail_demands: VecDeque::new(),
            pr_detail_states: HashMap::new(),
            demand_paused: Holds::default(),
            stretch: 1,
            project_sync: crate::project_sync::Runtime::new(Arc::default()),
        }
    }

    pub(crate) fn set_viewer_login(&mut self, login: Option<String>) {
        self.viewer_login = login;
    }

    pub(crate) fn set_known_agents(&mut self, agents: Vec<String>) {
        self.known_agents = agents;
    }

    /// The known agent logins, for the Inbox's author classification (`inbox::producers`).
    pub(crate) fn known_agents(&self) -> &[String] {
        &self.known_agents
    }

    pub(crate) fn set_visible_prs(&mut self, pr_ids: Vec<String>) {
        self.visible_pr_ids = pr_ids.into_iter().collect();
    }

    pub(crate) fn request_pr_detail(&mut self, demand: PrDetailDemand) {
        self.pr_detail_states.insert(
            (demand.pr_id.clone(), demand.collection),
            CollectionLoadState::Loading,
        );
        if !self.pr_detail_demands.contains(&demand) {
            self.pr_detail_demands.push_back(demand);
        }
    }

    pub(crate) fn pr_detail_load_states(
        &self,
        pr_id: &str,
    ) -> BTreeMap<PrDetailCollection, CollectionLoadState> {
        let mut out = BTreeMap::new();
        for col in PrDetailCollection::ALL {
            if let Some(state) = self.pr_detail_states.get(&(pr_id.to_string(), col)) {
                out.insert(col, state.clone());
            }
        }
        out
    }

    pub(crate) fn set_listener(&mut self, listener: InitialReadListener) {
        self.listener = Some(listener);
    }

    /// Learns from `cache.db` which new scopes were fully read before. A failed query counts as
    /// never read: the read then runs as usual and only the progress is shown again.
    fn load_initial(&mut self, cache: &Writer) {
        for scope in &self.scopes {
            if !self.initial.contains_key(scope) {
                let all_read = scope
                    .cursors()
                    .into_iter()
                    .try_fold(true, |all, (reader, key)| {
                        Ok::<_, crate::db::DbError>(all && replica::has_cursor(cache, reader, key)?)
                    });
                let phase = match all_read {
                    Ok(true) => InitialPhase::Done,
                    // Head checks only refresh PRs the list already read: no initial read.
                    _ if matches!(scope, Scope::PrChecks) => InitialPhase::Done,
                    _ => InitialPhase::Waiting,
                };
                self.initial
                    .insert(scope.clone(), (phase, SoFar::default()));
            }
        }
    }

    fn is_done(&self, scope: &Scope) -> bool {
        matches!(self.initial.get(scope), Some((InitialPhase::Done, _)))
    }

    /// Tells the listener every scope's initial read; `reading` is the one running now.
    fn report(&self, reading: Option<(&Scope, SoFar)>) {
        let Some(listener) = &self.listener else {
            return;
        };
        let all: Vec<InitialRead> = self
            .scopes
            .iter()
            .filter(|scope| scope.in_initial_read())
            .map(|scope| {
                let (phase, so_far) = match reading {
                    Some((current, so_far)) if current == scope => (InitialPhase::Reading, so_far),
                    _ => self
                        .initial
                        .get(scope)
                        .copied()
                        .unwrap_or((InitialPhase::Waiting, SoFar::default())),
                };
                InitialRead {
                    what: scope.describe(),
                    phase,
                    pages: so_far.pages,
                    pages_total: so_far.pages_total,
                    items: so_far.items,
                }
            })
            .collect();
        listener(&all);
    }

    /// Replaces what is read. A scope kept from before keeps its last read.
    pub(crate) fn set_scopes(&mut self, scopes: Vec<Scope>) {
        self.last_read.retain(|scope, _| scopes.contains(scope));
        self.initial.retain(|scope, _| scopes.contains(scope));
        self.paused.retain(|scope, _| scopes.contains(scope));
        self.scopes = scopes;
    }

    /// Makes every scope whose unchanged read is a free `304` probe due now (Issue #33). GraphQL
    /// reads without a probe (links, head checks, the planning definitions) keep their interval, so a refresh that finds nothing new spends
    /// nothing. Holds still apply: `due` waits for the Budget and secondary limits.
    pub(crate) fn refresh_now(&mut self) {
        self.project_sync.refresh();
        // The planning definitions have no free probe, but a refresh asks for them too.
        self.last_read
            .retain(|scope, _| !scope.probed() && !matches!(scope, Scope::Planning(_)));
    }

    /// When `scope` is due: its last read plus its interval, stretched by the Budget, or later
    /// while it is held. Never read: now.
    fn due(
        &self,
        storage: &Storage,
        scope: &Scope,
        attention: Attention,
        stretch: i64,
        now: Timestamp,
    ) -> Timestamp {
        let base_ms = match (scope, attention) {
            (Scope::ActionsRuns(repo), Attention::Focused)
                if !crate::actions::storage::read_active_run_ids(&storage.cache_reader, repo)
                    .unwrap_or_default()
                    .is_empty() =>
            {
                ACTIONS_ACTIVE_FOCUSED_MS
            }
            _ => scope.base_interval(attention, self.notifications_poll_ms),
        };
        let regular = self
            .last_read
            .get(scope)
            .map_or(now, |last| Timestamp(last.0 + base_ms * stretch));
        self.held_until(scope, now)
            .map_or(regular, |held| regular.max(held))
    }

    /// Until when `scope` must wait, whatever its interval: a secondary limit it hit, or the
    /// Budget holding its limit.
    fn held_until(&self, scope: &Scope, now: Timestamp) -> Option<Timestamp> {
        let paused = self.paused.get(scope).copied().filter(|until| *until > now);
        // The pull request list starts with a REST probe before its GraphQL pages: it waits
        // for both limits.
        let probe = match scope {
            Scope::PullRequests(_) => self.budget.held_until(RateResource::Rest, now),
            _ => None,
        };
        paused
            .max(self.budget.held_until(scope.resource(), now))
            .max(probe)
    }

    /// The Budget, for tests that need other writes to have filled it.
    #[cfg(test)]
    pub(crate) fn budget_mut(&mut self) -> &mut Budget {
        &mut self.budget
    }

    /// Takes the adapter's latest rate-limit readings. Returns those that said something new.
    fn observe_rate_limits(&mut self) -> Vec<RateReading> {
        self.github
            .rate_limits()
            .into_iter()
            .filter(|reading| self.budget.observe(*reading))
            .collect()
    }

    /// Records the spend and the new readings in `rate_usage`. The row is for Settings; the
    /// Budget in memory is what decides, so a failed write only loses that row.
    fn save_usage(cache: &Writer, now: Timestamp, spent: Usage, fresh: Vec<RateReading>) {
        let _ = budget::save(cache, now, spent, fresh);
    }

    async fn read(
        &self,
        storage: &Storage,
        scope: &Scope,
        on_page: OnPage<'_>,
    ) -> Result<(Read, Option<u64>), SyncError> {
        let github = self.github.as_ref();
        let cache = &storage.cache;
        match scope {
            Scope::Issues(repo) => Ok((issues::read(github, cache, repo, on_page).await?, None)),
            Scope::Comments(repo) => {
                Ok((comments::read(github, cache, repo, on_page).await?, None))
            }
            Scope::Links(repos) => Ok((links::read(github, cache, repos, on_page).await?, None)),
            Scope::Notifications => {
                let res = notifications::read(github, cache, on_page).await?;
                Ok((res.read, res.poll_interval_secs))
            }
            Scope::Releases(repo) => Ok((
                releases::read_releases(github, cache, repo, on_page).await?,
                None,
            )),
            Scope::Tags(repo) => Ok((
                releases::read_tags(github, cache, repo, on_page).await?,
                None,
            )),
            Scope::Milestones(repo) => Ok((
                releases::read_milestones(github, cache, repo, on_page).await?,
                None,
            )),
            Scope::ActionsWorkflows(repo) => Ok((
                crate::actions::sync::read_workflows(github, storage, repo, on_page).await?,
                None,
            )),
            Scope::ActionsRuns(repo) => Ok((
                crate::actions::sync::read_runs(
                    github,
                    storage,
                    repo,
                    self.clock.now(),
                    self.stretch,
                    on_page,
                )
                .await?,
                None,
            )),
            Scope::PullRequests(repo) => Ok((
                prs::read_pull_requests(github, cache, repo, on_page).await?,
                None,
            )),
            Scope::PrChecks => Ok((
                prs::read_head_checks(
                    github,
                    storage,
                    &self.pr_repos(),
                    self.viewer_login.as_deref(),
                    &self.known_agents,
                    &self.visible_pr_ids,
                )
                .await?,
                None,
            )),
            Scope::Planning(repos) => Ok((planning::read(github, cache, repos).await?, None)),
        }
    }

    /// The chosen repositories whose PRs are read: those of the `PullRequests` scopes, so a
    /// repository removed from the sources stops having its head checks read.
    fn pr_repos(&self) -> Vec<RepoRef> {
        self.scopes
            .iter()
            .filter_map(|scope| match scope {
                Scope::PullRequests(repo) => Some(repo.clone()),
                _ => None,
            })
            .collect()
    }

    /// Reads `scope`, telling the listener how its initial read goes if it was never done.
    async fn read_reporting(
        &mut self,
        storage: &Storage,
        scope: &Scope,
    ) -> Result<(Read, Option<u64>), SyncError> {
        if self.is_done(scope) || !scope.in_initial_read() {
            return self.read(storage, scope, &|_| {}).await;
        }
        let latest = std::sync::Mutex::new(SoFar::default());
        let on_page = |so_far: SoFar| {
            if let Ok(mut l) = latest.lock() {
                *l = so_far;
            }
            self.report(Some((scope, so_far)));
        };
        self.report(Some((scope, SoFar::default())));
        let result = self.read(storage, scope, &on_page).await;
        let so_far = latest
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ended = match result {
            Ok(_) => (InitialPhase::Done, so_far),
            Err(_) => (InitialPhase::Waiting, SoFar::default()),
        };
        self.initial.insert(scope.clone(), ended);
        self.report(None);
        result
    }

    /// An issue showed something the stored planning definitions lack: reads them in this
    /// advance, after the scopes already due. While the Budget or a pause holds them, the
    /// request is not forgotten: the scope's last read is dropped, so it is due the moment the
    /// hold ends instead of an hour (or six) after its last read.
    fn ask_for_definitions(&mut self, due: &mut Vec<Scope>, next: usize, now: Timestamp) {
        let Some(planning) = self
            .scopes
            .iter()
            .find(|s| matches!(s, Scope::Planning(_)))
            .cloned()
        else {
            return;
        };
        if due[next..].contains(&planning) {
            return;
        }
        if self.held_until(&planning, now).is_some() {
            self.last_read.remove(&planning);
        } else {
            due.push(planning);
        }
    }

    pub(crate) async fn advance(&mut self, storage: &Storage, attention: Attention) -> Advanced {
        let cache = &storage.cache;
        let now = self.clock.now();
        let mut advanced = Advanced {
            next_wake: now,
            spent: Usage::NONE,
            changed: Changed::default(),
            failed: Vec::new(),
        };
        self.load_initial(cache);
        if self
            .scopes
            .iter()
            .any(|scope| scope.in_initial_read() && !self.is_done(scope))
        {
            self.report(None);
        }
        let stretch = self.budget.stretch(now);
        self.stretch = stretch;
        let mut due: Vec<Scope> = self
            .scopes
            .iter()
            .filter(|scope| self.due(storage, scope, attention, stretch, now) <= now)
            .cloned()
            .collect();
        // The account's notifications go first: at most a few pages, or a free `304`, and the
        // Inbox waited on startup behind every repository's comments, links, releases and runs.
        due.sort_by_key(|scope| !matches!(scope, Scope::Notifications));
        let mut fresh = Vec::new();
        let mut next = 0;
        let mut definitions_asked = false;
        while let Some(scope) = due.get(next).cloned() {
            next += 1;
            // An earlier read may have filled the minute or emptied the limit.
            if self.held_until(&scope, now).is_some() {
                continue;
            }
            // A failed read is also a read: it waits its interval before trying again.
            self.last_read.insert(scope.clone(), now);
            let result = self.read_reporting(storage, &scope).await;
            fresh.extend(self.observe_rate_limits());
            // A read that failed part way still spent, changed and advertised what its
            // earlier pages did.
            let result = match result {
                Err(SyncError::Partial(partial)) => {
                    let partial = *partial;
                    self.take_read(&mut advanced, now, partial.read, partial.poll_interval_secs);
                    Err(partial.error)
                }
                other => other,
            };
            match result {
                Ok((read, poll_interval_secs)) => {
                    // An issue that shows a status, priority or effort the stored definitions
                    // lack asks for them at once: one read, whatever the number of issues.
                    let unknown = if matches!(scope, Scope::Issues(_)) {
                        replica::planning::any_unknown(cache, read.changed.issues.clone())
                    } else {
                        Ok(false)
                    };
                    self.take_read(&mut advanced, now, read, poll_interval_secs);
                    match unknown {
                        Ok(true) if !definitions_asked => {
                            definitions_asked = true;
                            self.ask_for_definitions(&mut due, next, now);
                        }
                        Ok(_) => {}
                        Err(error) => advanced.failed.push((scope, error.into())),
                    }
                }
                Err(error) => {
                    if let SyncError::Github(GithubError::RateLimited {
                        retry_after_secs,
                        reset_at,
                    }) = &error
                    {
                        // GitHub: without `retry-after` or a reset to come, wait a minute.
                        let until = budget::rate_limit_wait(now, *retry_after_secs, *reset_at);
                        self.paused.insert(scope.clone(), until);
                    }
                    advanced.failed.push((scope, error));
                }
            }
        }
        // Drain on-demand PR detail collection requests during advance (only advance hits network).
        let mut detail_held: Option<Timestamp> = None;
        while let Some(demand) = self.pr_detail_demands.pop_front() {
            if let Some(until) = self.holds(now).of(&[RateResource::Graphql]) {
                self.pr_detail_demands.push_front(demand);
                detail_held = Some(until);
                break;
            }
            let pr_meta = replica::prs::read_pull_requests_by_ids(
                &storage.cache_reader,
                std::slice::from_ref(&demand.pr_id),
            )
            .ok()
            .and_then(|mut v| v.pop());
            let Some(pr) = pr_meta else {
                self.pr_detail_states.insert(
                    (demand.pr_id.clone(), demand.collection),
                    CollectionLoadState::Failed {
                        error: format!("pull request {} not found in cache", demand.pr_id),
                    },
                );
                // The UI reads the detail again on `changed` and leaves `Loading`.
                advanced.changed.pull_requests.push(demand.pr_id);
                continue;
            };
            let result = prs::read_pr_detail_demand(
                self.github.as_ref(),
                storage,
                &pr.repo,
                pr.number,
                &demand,
            )
            .await;
            fresh.extend(self.observe_rate_limits());
            match result {
                // The page was applied but a failed-step lookup after it failed (REST): what it
                // spent and changed counts, and the steps are looked up again at a later read.
                Err(SyncError::Partial(partial)) => {
                    let partial = *partial;
                    self.take_read(&mut advanced, now, partial.read, None);
                    self.pr_detail_states.insert(
                        (demand.pr_id.clone(), demand.collection),
                        CollectionLoadState::Failed {
                            error: partial.error.to_string(),
                        },
                    );
                    advanced.changed.pull_requests.push(demand.pr_id);
                }
                Ok((read, load_state)) => {
                    self.take_read(&mut advanced, now, read, None);
                    self.pr_detail_states
                        .insert((demand.pr_id, demand.collection), load_state);
                }
                Err(SyncError::Github(GithubError::RateLimited {
                    retry_after_secs,
                    reset_at,
                })) => {
                    // GraphQL waits; the demand stays first in line and keeps `Loading`.
                    let until = budget::rate_limit_wait(now, retry_after_secs, reset_at);
                    self.demand_paused.hold(RateResource::Graphql, until);
                    detail_held = Some(until);
                    self.pr_detail_demands.push_front(demand);
                    advanced.failed.push((
                        Scope::PrChecks,
                        SyncError::Github(GithubError::RateLimited {
                            retry_after_secs,
                            reset_at,
                        }),
                    ));
                    break;
                }
                Err(error) => {
                    self.pr_detail_states.insert(
                        (demand.pr_id.clone(), demand.collection),
                        CollectionLoadState::Failed {
                            error: error.to_string(),
                        },
                    );
                    advanced.changed.pull_requests.push(demand.pr_id);
                }
            }
        }
        Self::save_usage(cache, now, advanced.spent, fresh);
        let stretch = self.budget.stretch(now);
        let scopes_wake = self
            .scopes
            .iter()
            .map(|scope| self.due(storage, scope, attention, stretch, now))
            .min()
            .unwrap_or(Timestamp(now.0 + BACKGROUND_MS));
        // Queued detail demands wake as soon as GraphQL is free again.
        advanced.next_wake = match detail_held {
            Some(until) if !self.pr_detail_demands.is_empty() => scopes_wake.min(until),
            _ => scopes_wake,
        };
        advanced
    }

    /// Until when on-demand reads wait, per limit, the same for every hub: the Budget holds it,
    /// or an on-demand read hit its rate limit.
    pub(crate) fn holds(&self, now: Timestamp) -> Holds {
        let mut holds = Holds::default();
        for resource in RateResource::ALL {
            let paused = self
                .demand_paused
                .of(&[resource])
                .filter(|until| *until > now);
            if let Some(until) = paused.max(self.budget.held_until(resource, now)) {
                holds.hold(resource, until);
            }
        }
        holds
    }

    /// Keeps the limits that on-demand reads hit, so the next `advance` waits for them too.
    pub(crate) fn hold(&mut self, limited: &Holds) {
        for (resource, until) in limited.iter() {
            self.demand_paused.hold(resource, until);
        }
    }

    /// Counts what a read spent in the Budget, keeps what it changed and honors the
    /// `X-Poll-Interval` it advertised.
    fn take_read(
        &mut self,
        advanced: &mut Advanced,
        now: Timestamp,
        read: Read,
        poll_interval_secs: Option<u64>,
    ) {
        if let Some(secs) = poll_interval_secs {
            let advertised_ms = i64::try_from(secs)
                .unwrap_or(i64::MAX / 1000)
                .saturating_mul(1000);
            self.notifications_poll_ms = NOTIFICATIONS_FOCUSED_MS.max(advertised_ms);
        }
        self.budget.record(now, read.usage);
        advanced.spent = advanced.spent.plus(read.usage);
        advanced.changed.extend(read.changed);
    }

    /// Sends the due writes (`send::send_due`), paced by the same Budget as the reads.
    pub(crate) async fn send(&mut self, storage: &Storage) -> crate::send::Sent {
        let now = self.clock.now();
        let sent =
            crate::send::send_due(self.github.as_ref(), storage, now, &mut self.budget).await;
        let mut fresh = sent.readings.clone();
        fresh.extend(self.observe_rate_limits());
        Self::save_usage(&storage.cache, now, sent.spent, fresh);
        sent
    }

    /// Hands project sync the time of the user's last change to a project, which the facade
    /// writes whenever one is saved, deleted or reordered.
    pub(crate) fn set_project_sync_signal(&mut self, signal: Arc<std::sync::atomic::AtomicI64>) {
        self.project_sync = crate::project_sync::Runtime::new(signal);
    }

    /// Makes the next project sync read due at once.
    pub(crate) fn refresh_project_sync(&mut self) {
        self.project_sync.refresh();
    }

    /// The project sync step of an `advance` (ADR-0013), paced by the same Budget as the reads
    /// and the writes.
    pub(crate) async fn project_sync(
        &mut self,
        storage: &Storage,
        attention: Attention,
    ) -> crate::project_sync::Outcome {
        let now = self.clock.now();
        let stretch = self.budget.stretch(now);
        let ctx = crate::project_sync::Ctx {
            github: self.github.as_ref(),
            storage,
            clock: self.clock.as_ref(),
            budget: &mut self.budget,
        };
        let outcome =
            crate::project_sync::step(&mut self.project_sync, ctx, attention, stretch).await;
        let fresh = self.observe_rate_limits();
        Self::save_usage(&storage.cache, now, outcome.spent, fresh);
        outcome
    }

    /// Counts a call made outside the Readers (the sources picker) against the Budget.
    pub(crate) fn record(&mut self, cache: &Writer, usage: Usage) {
        let now = self.clock.now();
        self.budget.record(now, usage);
        let fresh = self.observe_rate_limits();
        Self::save_usage(cache, now, usage, fresh);
    }

    /// What was spent in the last hour, for the Settings screen and the simulated-day test.
    pub(crate) fn spent_last_hour(&mut self) -> Usage {
        let now = self.clock.now();
        self.budget.last_hour(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FakeClock;
    use crate::db::Storage;
    use crate::github::FakeGithub;
    use crate::github::fake::scenario::{comment, issue};
    use crate::sync::budget::{HOUR_MS, MINUTE_MS};

    const START: Timestamp = Timestamp(1_796_774_400_000); // 2026-12-09 00:00 UTC

    struct World {
        storage: Storage,
        github: Arc<FakeGithub>,
        clock: Arc<FakeClock>,
        scheduler: Scheduler,
        /// Wakes in a row that did not move the clock.
        spins: std::cell::Cell<u32>,
    }

    fn repo(n: usize) -> RepoRef {
        RepoRef::new("kuxyy", &format!("repo-{n}"))
    }

    /// `repos` repositories with `issues` issues each, and no links read.
    fn world(repos: usize, issues: u64) -> World {
        world_linking(repos, issues, 0)
    }

    /// Plus the links of the first `links_for` repositories.
    fn world_linking(repos: usize, issues: u64, links_for: usize) -> World {
        let storage = Storage::open_in_memory().unwrap();
        let github = Arc::new(FakeGithub::signed_in("octo"));
        for r in 0..repos {
            for n in 1..=issues {
                let mut i = issue(n, 0);
                i.repo = repo(r);
                i.node_id = format!("I_{r}_{n}");
                github.put_issue(i);
            }
        }
        let clock = Arc::new(FakeClock::at(START));
        let scopes = (0..repos)
            .map(|r| Scope::Issues(repo(r)))
            .chain((links_for > 0).then(|| Scope::Links((0..links_for).map(repo).collect())))
            .collect();
        let scheduler = Scheduler::new(github.clone(), clock.clone(), scopes);
        World {
            storage,
            github,
            clock,
            scheduler,
            spins: std::cell::Cell::new(0),
        }
    }

    /// An agent edits issue `n` of repository `r` now.
    fn edit(w: &World, r: usize, n: u64) {
        let minute = u32::try_from((w.clock.now().0 - START.0) / 60_000).unwrap();
        let mut i = issue(n, minute);
        i.repo = repo(r);
        i.node_id = format!("I_{r}_{n}");
        i.title = format!("Edited at minute {minute}");
        w.github.put_issue(i);
    }

    /// Gives every issue of the first `repos` repositories `per_issue` comments, written the day
    /// before a minute apart, and reads their comments too.
    fn with_comments(w: &mut World, repos: usize, issues: u64, per_issue: u64) {
        for r in 0..repos {
            for n in 1..=issues {
                for k in 0..per_issue {
                    let id = n * per_issue + k;
                    let mut c = comment_on(r, id, n, 0);
                    let minute = id % (24 * 60);
                    c.created_at = format!("2026-12-08T{:02}:{:02}:00Z", minute / 60, minute % 60);
                    c.updated_at.clone_from(&c.created_at);
                    w.github.put_comment(c);
                }
            }
        }
        let mut scopes = w.scheduler.scopes.clone();
        scopes.extend((0..repos).map(|r| Scope::Comments(repo(r))));
        w.scheduler.set_scopes(scopes);
    }

    /// Gives the issues of the first `repos` repositories the update dates of a real repository,
    /// a minute apart the day before, as `with_comments` does. In `world`, every issue is updated
    /// at minute 0: 300 issues in one second fill three pages exactly, and such a list is read
    /// again in full on every read until a newer change (architecture.md › Sync).
    fn spread_issues(w: &World, repos: usize, issues: u64) {
        for r in 0..repos {
            for n in 1..=issues {
                let mut i = issue(n, 0);
                i.repo = repo(r);
                i.node_id = format!("I_{r}_{n}");
                let minute = n % (24 * 60);
                i.updated_at = format!("2026-12-08T{:02}:{:02}:00Z", minute / 60, minute % 60);
                w.github.put_issue(i);
            }
        }
    }

    /// Comment `id` on issue `n` of repository `r`, updated at `minute`.
    fn comment_on(r: usize, id: u64, n: u64, minute: u32) -> crate::model::Comment {
        let mut c = comment(id, n, minute);
        c.repo = repo(r);
        c.node_id = format!("IC_{r}_{id}");
        c
    }

    /// An agent comments on issue `n` of repository `r` now. On GitHub a new comment also moves
    /// its issue's `updated_at`, so the issues read brings the issue again.
    fn add_comment(w: &World, r: usize, id: u64, n: u64) {
        let minute = u32::try_from((w.clock.now().0 - START.0) / 60_000).unwrap();
        w.github.put_comment(comment_on(r, id, n, minute));
        let mut i = issue(n, minute);
        i.repo = repo(r);
        i.node_id = format!("I_{r}_{n}");
        w.github.put_issue(i);
    }

    /// An agent edits comment `id` (on issue `n`) of repository `r` now. The issue does not move.
    fn edit_comment(w: &World, r: usize, id: u64, n: u64) {
        let minute = u32::try_from((w.clock.now().0 - START.0) / 60_000).unwrap();
        let mut c = comment_on(r, id, n, 0);
        c.created_at = "2026-12-08T00:00:00Z".into();
        c.body = format!("Edited at minute {minute}");
        c.updated_at = crate::github::fake::scenario::at(minute);
        w.github.put_comment(c);
    }

    /// Moves the clock to `wake`. A Scheduler that keeps asking to wake now would make the test
    /// spin forever; fail instead.
    fn sleep_until(w: &World, wake: Timestamp) {
        let now = w.clock.now();
        if wake <= now {
            w.spins.set(w.spins.get() + 1);
            assert!(w.spins.get() < 1_000, "advance keeps asking to wake now");
        } else {
            w.spins.set(0);
        }
        w.clock.advance((wake.0 - now.0).max(0));
    }

    #[tokio::test]
    async fn the_first_advance_reads_every_repository() {
        let mut w = world(3, 150);
        let advanced = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(advanced.changed.issues.len(), 450);
        assert_eq!(advanced.spent, Usage::rest(6), "two pages per repository");
        assert_eq!(advanced.next_wake, Timestamp(START.0 + FOCUSED_MS));
    }

    #[tokio::test]
    async fn notifications_are_read_first_on_startup_even_when_chosen_last() {
        // `Sources::scopes` lists the account's notifications after every repository's reads;
        // the Inbox must not wait for comments, links, releases and runs on startup.
        let mut w = world(2, 5);
        with_comments(&mut w, 2, 5, 1);
        let mut scopes = w.scheduler.scopes.clone();
        scopes.push(Scope::Links(vec![repo(0), repo(1)]));
        scopes.extend((0..2).map(|r| Scope::Releases(repo(r))));
        scopes.extend((0..2).map(|r| Scope::ActionsRuns(repo(r))));
        scopes.push(Scope::Notifications);
        w.scheduler.set_scopes(scopes);

        let advanced = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(advanced.failed.len(), 0, "{:?}", advanced.failed);
        let calls = w.github.calls();
        assert_eq!(
            calls.first().copied(),
            Some("list_notifications"),
            "calls in order: {calls:?}"
        );
    }

    #[tokio::test]
    async fn nothing_is_read_before_it_is_due() {
        let mut w = world(2, 5);
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        w.clock.advance(FOCUSED_MS - 1);
        let early = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(early.spent, Usage::NONE);
        assert_eq!(w.github.calls().len(), 2, "no call made");
    }

    #[tokio::test]
    async fn in_the_background_reads_wait_longer_and_focus_brings_them_back() {
        let mut w = world(1, 5);
        let first = w.scheduler.advance(&w.storage, Attention::Background).await;
        assert_eq!(first.next_wake, Timestamp(START.0 + BACKGROUND_MS));

        w.clock.advance(FOCUSED_MS);
        let background = w.scheduler.advance(&w.storage, Attention::Background).await;
        assert_eq!(w.github.calls().len(), 1, "still waiting in the background");

        let focused = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(w.github.calls().len(), 2, "focus made it due at once");
        assert_eq!(background.spent, Usage::NONE);
        assert_eq!(focused.next_wake, Timestamp(w.clock.now().0 + FOCUSED_MS));
    }

    /// With the free REST `ETag` probe (#29), a newly opened pull request appears within 30 s
    /// while focused, matching the Issues latency target at zero idle cost.
    #[tokio::test]
    async fn a_new_pull_request_shows_up_within_30_seconds_while_focused() {
        let mut w = world(1, 0);
        w.scheduler.set_scopes(vec![Scope::PullRequests(repo(0))]);
        w.scheduler.advance(&w.storage, Attention::Focused).await;

        let opened_at = w.clock.now().0 + 3_000;
        w.clock.advance(3_000);
        w.github.put_pr(crate::prs::RemotePullRequest {
            node_id: "PR_new".into(),
            repo: repo(0),
            repo_id: "R_0".into(),
            number: 42,
            title: "Agent opened PR".into(),
            body: String::new(),
            author: crate::prs::PrAuthor {
                login: "codex-bot".into(),
                avatar_url: String::new(),
                is_bot: true,
            },
            labels: Vec::new(),
            state: crate::prs::PrState::Open,
            is_draft: false,
            head_oid: "sha_42".into(),
            head_ref_name: "agent/42".into(),
            head_ref_id: None,
            head_repo: Some(repo(0)),
            head_repo_id: Some("R_0".into()),
            base_ref_name: "main".into(),
            is_head_default_branch: false,
            head_branch_deleted: false,
            default_merge_method: crate::prs::MergeMethod::Squash,
            review_decision: crate::prs::ReviewDecision::None,
            requested_reviewers: Vec::new(),
            check_rollup: crate::prs::CheckRollupState::Pending,
            merge_eligibility: crate::prs::MergeEligibility::Mergeable,
            closing_issue_ids: Vec::new(),
            url: String::new(),
            created_at: Timestamp(opened_at).to_iso(),
            updated_at: Timestamp(opened_at).to_iso(),
            merged_at: None,
            closed_at: None,
        });

        let mut seen_at = None;
        for _ in 0..5 {
            let adv = w.scheduler.advance(&w.storage, Attention::Focused).await;
            if adv.changed.pull_requests.iter().any(|id| id == "PR_new") {
                seen_at = Some(w.clock.now().0);
                break;
            }
            sleep_until(&w, adv.next_wake);
        }
        let delay = seen_at.expect("new PR was seen") - opened_at;
        assert!(delay <= 30_000, "new PR took {delay} ms (> 30 s)");
    }

    #[tokio::test]
    async fn links_wait_their_long_interval_while_issues_keep_up() {
        let mut w = world_linking(1, 5, 1);
        let links_calls = |w: &World| {
            w.github
                .calls()
                .iter()
                .filter(|c| **c == "list_issue_links_batch")
                .count()
        };
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(links_calls(&w), 1);

        w.clock.advance(FOCUSED_MS);
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(links_calls(&w), 1, "issues were read again, links were not");
        assert_eq!(w.github.calls().len(), 3);

        w.clock.advance(LINKS_FOCUSED_MS - FOCUSED_MS);
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(links_calls(&w), 2);
    }

    /// Issue #31 Proof C: the links of 10 repositories of 20 open issues are read in two
    /// queries of 100 issues, 2 points each. Unbatched, at 2 points per repository, the same
    /// hour cost 120 points focused and 20 in the background.
    #[tokio::test]
    async fn the_links_of_ten_repositories_cost_24_points_a_focused_hour_and_4_in_the_background() {
        for (attention, points) in [(Attention::Focused, 24), (Attention::Background, 4)] {
            let mut w = world_linking(10, 20, 10);
            while w.clock.now().0 < START.0 + HOUR_MS {
                let advanced = w.scheduler.advance(&w.storage, attention).await;
                sleep_until(&w, advanced.next_wake);
            }
            assert_eq!(
                w.github.spent().graphql_points,
                points,
                "{attention:?}: only the links read spends GraphQL here"
            );
        }
    }

    #[tokio::test]
    async fn a_failing_repository_does_not_stop_the_others() {
        let mut w = world(1, 5);
        w.scheduler
            .scopes
            .insert(0, Scope::Issues(RepoRef::new("kuxyy", "gone")));
        let advanced = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(advanced.failed.len(), 1);
        assert_eq!(advanced.changed.issues.len(), 5);

        let calls = w.github.calls().len();
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(
            w.github.calls().len(),
            calls,
            "the failed read waits its interval too"
        );
    }

    fn rate_limited(retry_after_secs: Option<i64>) -> GithubError {
        GithubError::RateLimited {
            retry_after_secs,
            reset_at: None,
        }
    }

    fn reading(resource: RateResource, remaining: u32, reset_at: Timestamp) -> RateReading {
        RateReading {
            resource,
            limit: 5_000,
            remaining,
            used: 5_000 - remaining,
            reset_at,
        }
    }

    #[tokio::test]
    async fn a_secondary_limit_pauses_only_the_scope_that_hit_it() {
        let mut w = world(2, 5);
        w.github
            .fail_reads_of(&repo(0), Some(rate_limited(Some(120))));
        let first = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(first.failed.len(), 1);
        assert_eq!(first.changed.issues.len(), 5, "repo-1 was read");
        assert_eq!(first.next_wake, Timestamp(START.0 + FOCUSED_MS));

        w.clock.advance(FOCUSED_MS);
        let paused = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert!(paused.failed.is_empty(), "repo-0 is not tried before 120 s");
        assert_eq!(w.github.calls().len(), 3, "repo-1 is read on its interval");

        w.clock.advance(120_000 - FOCUSED_MS);
        let retried = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(retried.failed.len(), 1, "tried again once 120 s passed");

        w.github.fail_reads_of(&repo(0), None);
        w.clock.advance(120_000);
        let back = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert!(back.changed.issues.iter().all(|id| id.starts_with("I_0_")));
        assert_eq!(back.changed.issues.len(), 5);
    }

    /// Issue #33: "Sync now" never passes a hold. A scope paused by a secondary limit waits its
    /// `retry-after`, and an empty REST limit holds every REST scope until its reset.
    #[tokio::test]
    async fn sync_now_waits_for_secondary_limits_and_empty_limits() {
        let mut w = world(2, 5);
        w.github
            .fail_reads_of(&repo(0), Some(rate_limited(Some(120))));
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        w.github.fail_reads_of(&repo(0), None);
        let reads_of =
            |w: &World, from: usize| w.github.count_calls_since(from, |c| c == "list_issues");

        w.clock.advance(1_000);
        let from = w.github.calls_len();
        w.scheduler.refresh_now();
        let refreshed = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert!(refreshed.failed.is_empty());
        assert_eq!(reads_of(&w, from), 1, "repo-1 only: repo-0 waits its 120 s");

        let reset = Timestamp(START.0 + 30 * MINUTE_MS);
        w.github
            .set_rate_limit(reading(RateResource::Rest, 0, reset));
        w.clock.advance(1_000);
        // The reading comes with the next answer.
        w.scheduler.refresh_now();
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        w.clock.advance(1_000);
        let from = w.github.calls_len();
        w.scheduler.refresh_now();
        let held = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(
            reads_of(&w, from),
            0,
            "REST has nothing left until the reset"
        );
        assert!(held.next_wake >= reset, "waits for the reset");
    }

    #[tokio::test]
    async fn a_secondary_limit_without_retry_after_waits_a_minute() {
        let mut w = world(1, 5);
        w.github.fail_reads_of(&repo(0), Some(rate_limited(None)));
        let first = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(first.next_wake, Timestamp(START.0 + MINUTE_MS));
    }

    #[tokio::test]
    async fn an_empty_limit_holds_its_reads_until_the_reset_while_the_others_go_on() {
        let mut w = world_linking(1, 5, 1);
        let reset = Timestamp(START.0 + 30 * MINUTE_MS);
        w.github
            .set_rate_limit(reading(RateResource::Graphql, 0, reset));
        let links_calls = |w: &World| {
            w.github
                .calls()
                .iter()
                .filter(|c| **c == "list_issue_links_batch")
                .count()
        };
        // The first answer brings the reading; the links read is the last scope.
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(links_calls(&w), 0, "GraphQL has nothing left");

        w.clock.advance(LINKS_FOCUSED_MS);
        let advanced = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(links_calls(&w), 0);
        assert_eq!(w.github.calls().len(), 2, "issues are still read");
        assert!(advanced.next_wake <= reset);

        w.clock.advance(reset.0 - w.clock.now().0);
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(links_calls(&w), 1, "read at the reset");
    }

    /// The pull request list spends REST on its probe before GraphQL on its pages: an empty
    /// REST limit holds it too, though GraphQL has room.
    #[tokio::test]
    async fn an_empty_rest_limit_holds_the_pull_request_list_until_the_reset() {
        let mut w = world(1, 5);
        let mut scopes = w.scheduler.scopes.clone();
        scopes.push(Scope::PullRequests(repo(0)));
        w.scheduler.set_scopes(scopes);
        let reset = Timestamp(START.0 + 30 * MINUTE_MS);
        w.github
            .set_rate_limit(reading(RateResource::Rest, 0, reset));
        let probes = |w: &World| {
            w.github.count_calls_since(0, |c| {
                c == "probe_pull_requests" || c == "list_pull_requests"
            })
        };
        // The issues read brings the reading; the pull request list is the last scope.
        let advanced = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(probes(&w), 0, "REST has nothing left");
        assert!(advanced.failed.is_empty());

        w.clock.advance(reset.0 - w.clock.now().0);
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(probes(&w), 2, "the probe and the list, at the reset");
    }

    #[tokio::test]
    async fn a_full_minute_defers_reads_to_the_next_one() {
        let mut w = world(2, 5);
        w.scheduler
            .budget
            .record(START, Usage::rest(budget::REST_PER_MINUTE));
        let held = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert!(w.github.calls().is_empty());
        assert_eq!(held.next_wake, Timestamp(START.0 + MINUTE_MS));

        w.clock.advance(MINUTE_MS);
        let read = w.scheduler.advance(&w.storage, Attention::Focused).await;
        assert_eq!(read.changed.issues.len(), 10);
    }

    #[tokio::test]
    async fn the_spend_and_the_readings_are_kept_per_hour_in_rate_usage() {
        let mut w = world(1, 150);
        let reset = Timestamp(START.0 + 50 * MINUTE_MS);
        w.github
            .set_rate_limit(reading(RateResource::Rest, 4_000, reset));
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        w.github
            .set_rate_limit(reading(RateResource::Rest, 3_900, reset));
        w.clock.advance(FOCUSED_MS);
        // Two pages again: every issue has the `since` time.
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        w.clock.advance(HOUR_MS);
        w.scheduler.advance(&w.storage, Attention::Focused).await;
        let rows: Vec<(i64, String, i64, i64, i64, i64)> = w
            .storage
            .cache
            .call(|c| {
                let mut statement = c.prepare(
                    "SELECT hour, resource, spent, limit_total, remaining, reset_at
                     FROM rate_usage ORDER BY hour, resource",
                )?;
                let rows = statement
                    .query_map([], |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok(rows)
            })
            .unwrap();
        assert_eq!(
            rows,
            [
                (START.0, "core".into(), 4, 5_000, 3_900, reset.0),
                // Next hour: a free `304` and the same reading, so no row.
            ]
        );
    }

    #[tokio::test]
    async fn an_agent_edit_shows_up_within_30_seconds_while_focused() {
        let mut w = world(10, 20);
        let mut wake = w
            .scheduler
            .advance(&w.storage, Attention::Focused)
            .await
            .next_wake;
        // Settle into 304s, then edit at an awkward moment: just after a read.
        for _ in 0..3 {
            sleep_until(&w, wake);
            wake = w
                .scheduler
                .advance(&w.storage, Attention::Focused)
                .await
                .next_wake;
        }
        w.clock.advance(1);
        edit(&w, 7, 3);
        let edited_at = w.clock.now();
        loop {
            sleep_until(&w, wake);
            let advanced = w.scheduler.advance(&w.storage, Attention::Focused).await;
            wake = advanced.next_wake;
            if advanced.changed.issues.contains(&"I_7_3".to_string()) {
                break;
            }
        }
        assert!(w.clock.now().0 - edited_at.0 <= 30_000);
    }

    /// The user adds a label to the first `count` issues of the first repository at once, as a
    /// bulk action would (milestone 4): one write queue entry each, which the Sender sends in
    /// batches.
    fn bulk_label(w: &World, count: u64) {
        use crate::replica::write_queue;
        use crate::send::Mutation;
        for n in 1..=count {
            let mutation = Mutation::AddIssueLabels {
                issue_id: format!("I_0_{n}"),
                repo: repo(0),
                labels: vec![crate::model::Label {
                    name: "bug".into(),
                    color: "d73a4a".into(),
                }],
            };
            write_queue::enqueue(&w.storage.state, serde_json::to_string(&mutation).unwrap())
                .unwrap();
        }
    }

    /// What the app spent in the last minute and the last hour, from what each send and read
    /// returned, with the writes counted apart: the peaks ADR-0004 halves.
    #[derive(Default)]
    struct Peaks {
        spent: std::collections::VecDeque<(Timestamp, Usage, usize)>,
        minute: Usage,
        writes_minute: usize,
        writes_hour: usize,
    }

    impl Peaks {
        fn add(&mut self, at: Timestamp, usage: Usage, writes: usize) {
            self.spent.push_back((at, usage, writes));
            while self
                .spent
                .front()
                .is_some_and(|(t, ..)| t.0 <= at.0 - HOUR_MS)
            {
                self.spent.pop_front();
            }
            let (mut minute, mut writes_minute, mut writes_hour) = (Usage::NONE, 0, 0);
            for (t, usage, writes) in &self.spent {
                writes_hour += writes;
                if t.0 > at.0 - MINUTE_MS {
                    minute = minute.plus(*usage);
                    writes_minute += writes;
                }
            }
            self.minute.rest_requests = self.minute.rest_requests.max(minute.rest_requests);
            self.minute.graphql_points = self.minute.graphql_points.max(minute.graphql_points);
            self.writes_minute = self.writes_minute.max(writes_minute);
            self.writes_hour = self.writes_hour.max(writes_hour);
        }
    }

    /// ADR-0004 point 5: a day of use against FakeGithub stays under 30% of each limit.
    /// 10 repositories of 300 open issues, with their links and 2 comments per issue; 8 focused
    /// hours with an agent change every 2 minutes, then 16 hours in the background with one every
    /// 10. The changes rotate between editing an issue, writing a comment (which moves its issue
    /// too) and editing a comment.
    ///
    /// ADR-0004: two hours in, the user labels 100 issues at once. The writes go through the
    /// Sender with the same Budget as the reads, as `Engine::advance` runs them, and every minute
    /// and hour stays under half of GitHub's secondary limits: 450 REST requests and 1,000
    /// GraphQL points a minute, 40 writes a minute and 250 an hour.
    #[tokio::test]
    async fn a_simulated_day_stays_under_30_percent_of_each_limit() {
        use crate::sync::budget::{
            GRAPHQL_PER_MINUTE, REST_PER_MINUTE, WRITES_PER_HOUR, WRITES_PER_MINUTE,
        };
        let mut w = world_linking(10, 300, 10);
        spread_issues(&w, 10, 300);
        with_comments(&mut w, 10, 300, 2);
        w.github.set_clock(w.clock.clone());
        let burst_at = START.0 + 2 * HOUR_MS;
        let mut burst_done = false;
        let mut peaks = Peaks::default();
        let mut written = 0_usize;
        let target = Budget::target();
        let day_end = START.0 + 24 * 60 * 60_000;
        let mut next_edit = START.0 + 60_000;
        let mut edits = 0_u64;
        let mut wake = START;
        let (mut peak_focused, mut peak_background) = (Usage::NONE, Usage::NONE);
        // Change events seen, and changes made, per kind.
        let (mut issue_events, mut comment_events) = (0_usize, 0_usize);
        let mut issue_edits = 0_usize;
        let (mut new_comments, mut comment_edits) = (0_usize, 0_usize);
        while w.clock.now().0 < day_end {
            let now = w.clock.now();
            let focused = now.0 - START.0 < 8 * 60 * 60_000;
            let attention = if focused {
                Attention::Focused
            } else {
                Attention::Background
            };
            if now.0 >= next_edit {
                edits += 1;
                let (r, n) = (usize::try_from(edits % 10).unwrap(), edits % 300 + 1);
                match edits % 3 {
                    0 => {
                        edit(&w, r, n);
                        issue_edits += 1;
                    }
                    1 => {
                        add_comment(&w, r, 10_000 + edits, n);
                        new_comments += 1;
                    }
                    _ => {
                        // Comment `2n` is on issue `n` (`with_comments`).
                        edit_comment(&w, r, 2 * n, n);
                        comment_edits += 1;
                    }
                }
                next_edit += if focused { 2 * 60_000 } else { 10 * 60_000 };
            }
            if !burst_done && now.0 >= burst_at {
                bulk_label(&w, 100);
                burst_done = true;
                wake = now;
            }
            if now >= wake {
                let before = w.github.calls_len();
                let sent = w.scheduler.send(&w.storage).await;
                assert!(sent.failed.is_empty(), "{:?}", sent.failed);
                let writes = w
                    .github
                    .count_calls_since(before, |c| c == "batch_issue_writes");
                written += writes;
                let advanced = w.scheduler.advance(&w.storage, attention).await;
                assert!(advanced.failed.is_empty());
                peaks.add(now, sent.spent.plus(advanced.spent), writes);
                wake = sent
                    .next_wake
                    .map_or(advanced.next_wake, |w| w.min(advanced.next_wake));
                issue_events += advanced.changed.issues.len();
                comment_events += advanced.changed.comments.len();
            }
            let hour = w.scheduler.spent_last_hour();
            let peak = if focused {
                &mut peak_focused
            } else {
                &mut peak_background
            };
            peak.rest_requests = peak.rest_requests.max(hour.rest_requests);
            peak.graphql_points = peak.graphql_points.max(hour.graphql_points);
            sleep_until(&w, Timestamp(wake.0.min(next_edit)));
        }
        assert!(edits > 300, "the day had real activity: {edits} edits");
        // Every change reached the cache exactly once: the first read of 3,000 issues and 6,000
        // comments, then one event per change (no two changes to one id fall in the same
        // interval); a new comment is also an issue change.
        assert!(new_comments > 50 && comment_edits > 50);
        assert_eq!(issue_events, 3_000 + issue_edits + new_comments);
        assert_eq!(comment_events, 6_000 + new_comments + comment_edits);
        for (when, peak) in [("focused", peak_focused), ("background", peak_background)] {
            assert!(
                peak.rest_requests <= target.rest_requests
                    && peak.graphql_points <= target.graphql_points,
                "peak {when} hour {peak:?} is over the target {target:?}"
            );
        }
        assert_eq!(
            written,
            100_usize.div_ceil(crate::send::batch::MAX_BATCH_SIZE),
            "100 changes sent in 5 batches"
        );
        assert!(
            crate::replica::write_queue::entries(&w.storage.state)
                .unwrap()
                .is_empty(),
            "the bulk change went out whole"
        );
        assert!(
            peaks.minute.rest_requests <= REST_PER_MINUTE
                && peaks.minute.graphql_points <= GRAPHQL_PER_MINUTE,
            "peak minute {:?}",
            peaks.minute
        );
        assert!(
            peaks.writes_minute <= WRITES_PER_MINUTE,
            "peak writes/min {} over {}",
            peaks.writes_minute,
            WRITES_PER_MINUTE
        );
        assert!(peaks.writes_hour <= WRITES_PER_HOUR);
        // Printed with --nocapture, to follow the margin as Readers are added.
        println!(
            "simulated day: {edits} changes, peak focused hour {peak_focused:?}, peak background \
             hour {peak_background:?}, target {target:?}, peak minute {:?} and {} writes",
            peaks.minute, peaks.writes_minute
        );
    }
}
