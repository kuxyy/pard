//! What the scheduler shares with everything that must not wait for it (architecture rule 10):
//! the inputs the UI sets while a read is running, the Budget's holds and spend, and the queue
//! of on-demand PR detail reads with their load states.
//!
//! Every lock here is a short `std` mutex, never held across an `.await`. `Engine::advance`
//! holds the scheduler for a whole cycle, network included, so nothing a click needs may sit
//! behind that lock: a click reads and writes this struct instead, and `advance` takes the
//! inputs at the start of its next cycle.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Mutex, MutexGuard};

use crate::github::Usage;
use crate::prs::{CollectionLoadState, PrDetailCollection, PrDetailDemand};

use super::budget::Holds;
use super::scheduler::{InitialReadListener, Scope};

/// One on-demand PR detail read.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum PrWork {
    /// The first page of every collection, in one query.
    All { pr_id: String, head_oid: String },
    /// One collection's page after a cursor ("read more").
    One(PrDetailDemand),
}

impl PrWork {
    pub(crate) fn pr_id(&self) -> &str {
        match self {
            PrWork::All { pr_id, .. } => pr_id,
            PrWork::One(demand) => &demand.pr_id,
        }
    }

    fn collections(&self) -> Vec<PrDetailCollection> {
        match self {
            PrWork::All { .. } => PrDetailCollection::ALL.to_vec(),
            PrWork::One(demand) => vec![demand.collection],
        }
    }
}

/// What the UI set since the last cycle; `advance` applies it first.
#[derive(Default)]
pub(crate) struct Inputs {
    pub(crate) visible_prs: Option<Vec<String>>,
    pub(crate) known_agents: Option<Vec<String>>,
    pub(crate) refresh_now: bool,
    pub(crate) refresh_project_sync: bool,
    pub(crate) scopes: Option<Vec<Scope>>,
    pub(crate) listener: Option<InitialReadListener>,
    pub(crate) viewer_login: Option<String>,
    /// Spent by reads that ran outside `advance`: counted in the Budget.
    pub(crate) spent: Usage,
}

#[derive(Default)]
struct Inner {
    inputs: Inputs,
    /// The Budget's holds, published by the scheduler after each read.
    budget_holds: Holds,
    /// Held by on-demand reads that hit a rate limit.
    paused: Holds,
    spent_last_hour: Usage,
    queue: VecDeque<PrWork>,
    in_flight: Vec<PrWork>,
    states: HashMap<(String, PrDetailCollection), CollectionLoadState>,
}

#[derive(Default)]
pub(crate) struct Shared {
    inner: Mutex<Inner>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding it leaves plain data: keep going with what it held.
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    // ---- inputs ----

    pub(crate) fn set_visible_prs(&self, ids: Vec<String>) {
        self.lock().inputs.visible_prs = Some(ids);
    }

    pub(crate) fn set_known_agents(&self, agents: Vec<String>) {
        self.lock().inputs.known_agents = Some(agents);
    }

    pub(crate) fn refresh_now(&self) {
        self.lock().inputs.refresh_now = true;
    }

    pub(crate) fn refresh_project_sync(&self) {
        self.lock().inputs.refresh_project_sync = true;
    }

    pub(crate) fn set_scopes(&self, scopes: Vec<Scope>) {
        self.lock().inputs.scopes = Some(scopes);
    }

    pub(crate) fn set_listener(&self, listener: InitialReadListener) {
        self.lock().inputs.listener = Some(listener);
    }

    pub(crate) fn set_viewer_login(&self, login: String) {
        self.lock().inputs.viewer_login = Some(login);
    }

    /// Counts what a read outside `advance` spent; the Budget takes it at the next cycle.
    pub(crate) fn spend(&self, usage: Usage) {
        let mut inner = self.lock();
        inner.inputs.spent = inner.inputs.spent.plus(usage);
        // Seen in the last hour at once; the next `publish` brings the Budget's own count.
        inner.spent_last_hour = inner.spent_last_hour.plus(usage);
    }

    pub(crate) fn take_inputs(&self) -> Inputs {
        std::mem::take(&mut self.lock().inputs)
    }

    // ---- holds ----

    pub(crate) fn publish(&self, budget_holds: Holds, spent_last_hour: Usage) {
        let mut inner = self.lock();
        inner.budget_holds = budget_holds;
        inner.spent_last_hour = spent_last_hour;
    }

    pub(crate) fn spent_last_hour(&self) -> Usage {
        self.lock().spent_last_hour
    }

    /// Until when on-demand reads wait, per limit: the Budget's holds or a limit an on-demand
    /// read hit, whichever is later and still ahead of `now`.
    pub(crate) fn holds(&self, now: crate::clock::Timestamp) -> Holds {
        let inner = self.lock();
        let mut out = Holds::default();
        for (resource, until) in inner.budget_holds.iter().chain(inner.paused.iter()) {
            if until > now {
                out.hold(resource, until);
            }
        }
        out
    }

    pub(crate) fn hold(&self, limited: &Holds) {
        let mut inner = self.lock();
        for (resource, until) in limited.iter() {
            inner.paused.hold(resource, until);
        }
    }

    // ---- on-demand PR detail ----

    /// Queues `work` and shows its collections as `Loading` at once.
    pub(crate) fn request_pr(&self, work: PrWork) {
        let mut inner = self.lock();
        for collection in work.collections() {
            inner.states.insert(
                (work.pr_id().to_string(), collection),
                CollectionLoadState::Loading,
            );
        }
        if !inner.queue.contains(&work) && !inner.in_flight.contains(&work) {
            inner.queue.push_back(work);
        }
    }

    /// The next work to run, now counted in flight.
    pub(crate) fn take_pr(&self) -> Option<PrWork> {
        let mut inner = self.lock();
        let work = inner.queue.pop_front()?;
        inner.in_flight.push(work.clone());
        Some(work)
    }

    /// Ends `work`: no longer in flight; `back` puts it first in line again (a rate limit).
    pub(crate) fn finish_pr(&self, work: &PrWork, back: bool) {
        let mut inner = self.lock();
        inner.in_flight.retain(|w| w != work);
        if back {
            inner.queue.push_front(work.clone());
        }
    }

    pub(crate) fn has_pending_prs(&self) -> bool {
        !self.lock().queue.is_empty()
    }

    pub(crate) fn set_pr_state(
        &self,
        pr_id: &str,
        collection: PrDetailCollection,
        state: CollectionLoadState,
    ) {
        self.lock()
            .states
            .insert((pr_id.to_string(), collection), state);
    }

    pub(crate) fn pr_load_states(
        &self,
        pr_id: &str,
    ) -> BTreeMap<PrDetailCollection, CollectionLoadState> {
        let inner = self.lock();
        PrDetailCollection::ALL
            .into_iter()
            .filter_map(|c| {
                inner
                    .states
                    .get(&(pr_id.to_string(), c))
                    .map(|s| (c, s.clone()))
            })
            .collect()
    }
}
