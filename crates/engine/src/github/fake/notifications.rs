//! In-memory GitHub notifications state for [`super::FakeGithub`].

use std::collections::{BTreeMap, VecDeque};

use crate::github::{
    Conditional, GithubError, Metered, NOTIFICATIONS_PER_PAGE, NotificationsPage,
    NotificationsQuery, NotificationsResponse, Usage,
};
use crate::inbox::model::RemoteNotification;

#[derive(Debug)]
pub(super) struct FakeNotifications {
    threads: BTreeMap<String, RemoteNotification>,
    rev: u64,
    poll_interval_secs: Option<u64>,
    page_size: Option<usize>,
    read_error: Option<GithubError>,
    /// One-shot failures by page number, for a read that fails part way.
    page_failures: BTreeMap<u32, GithubError>,
    mark_read_failures: VecDeque<GithubError>,
    mark_done_failures: VecDeque<GithubError>,
}

impl Default for FakeNotifications {
    fn default() -> Self {
        Self {
            threads: BTreeMap::new(),
            rev: 1,
            poll_interval_secs: Some(60),
            page_size: None,
            read_error: None,
            page_failures: BTreeMap::new(),
            mark_read_failures: VecDeque::new(),
            mark_done_failures: VecDeque::new(),
        }
    }
}

impl FakeNotifications {
    pub(super) fn put(&mut self, thread: RemoteNotification) {
        self.threads.insert(thread.thread_id.clone(), thread);
        self.rev += 1;
    }

    pub(super) fn set_poll_interval(&mut self, secs: Option<u64>) {
        self.poll_interval_secs = secs;
    }

    pub(super) fn set_page_size(&mut self, size: usize) {
        self.page_size = Some(size.max(1));
    }

    pub(super) fn set_read_error(&mut self, error: Option<GithubError>) {
        self.read_error = error;
    }

    pub(super) fn fail_page_once(&mut self, page: u32, error: GithubError) {
        self.page_failures.insert(page, error);
    }

    pub(super) fn push_mark_read_failure(&mut self, error: GithubError) {
        self.mark_read_failures.push_back(error);
    }

    pub(super) fn push_mark_done_failure(&mut self, error: GithubError) {
        self.mark_done_failures.push_back(error);
    }

    pub(super) fn get(&self, thread_id: &str) -> Option<&RemoteNotification> {
        self.threads.get(thread_id)
    }

    pub(super) fn list(
        &mut self,
        query: &NotificationsQuery,
    ) -> Result<Metered<NotificationsResponse>, GithubError> {
        if let Some(err) = &self.read_error {
            return Err(err.clone());
        }
        if let Some(err) = self.page_failures.remove(&query.page) {
            return Err(err);
        }
        let etag = format!("\"notif-v{}-p{}-{}\"", self.rev, query.page, query.all);
        if query.etag.as_deref() == Some(etag.as_str()) {
            return Ok(Metered {
                value: NotificationsResponse {
                    outcome: Conditional::NotModified,
                    poll_interval_secs: self.poll_interval_secs,
                },
                usage: Usage::NONE,
            });
        }

        let mut all: Vec<RemoteNotification> = self
            .threads
            .values()
            .filter(|t| query.all || t.unread)
            .cloned()
            .collect();
        all.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.thread_id.cmp(&b.thread_id))
        });

        let per_page = self.page_size.unwrap_or(NOTIFICATIONS_PER_PAGE);
        let total_pages = all.len().div_ceil(per_page).max(1);
        let page_index = usize::try_from(query.page.saturating_sub(1)).unwrap_or(0);
        let start = page_index.saturating_mul(per_page);
        let slice = if start < all.len() {
            let end = (start + per_page).min(all.len());
            all[start..end].to_vec()
        } else {
            Vec::new()
        };
        let has_next = page_index + 1 < total_pages;
        let last_page = has_next.then(|| u32::try_from(total_pages).unwrap_or(u32::MAX));

        Ok(Metered {
            value: NotificationsResponse {
                outcome: Conditional::Modified {
                    value: NotificationsPage {
                        threads: slice,
                        has_next,
                        last_page,
                    },
                    etag: Some(etag),
                },
                poll_interval_secs: self.poll_interval_secs,
            },
            usage: Usage::rest(1),
        })
    }

    pub(super) fn mark_read(&mut self, thread_id: &str) -> Result<Metered<()>, GithubError> {
        if let Some(err) = self.mark_read_failures.pop_front() {
            return Err(err);
        }
        let Some(thread) = self.threads.get_mut(thread_id) else {
            return Err(GithubError::NotFound(format!(
                "notification thread {thread_id}"
            )));
        };
        thread.unread = false;
        self.rev += 1;
        Ok(Metered {
            value: (),
            usage: Usage::rest(1),
        })
    }

    /// `DELETE /notifications/threads/{id}`: the thread leaves the list (GitHub's "Done").
    pub(super) fn mark_done(&mut self, thread_id: &str) -> Result<Metered<()>, GithubError> {
        if let Some(err) = self.mark_done_failures.pop_front() {
            return Err(err);
        }
        if self.threads.remove(thread_id).is_none() {
            return Err(GithubError::NotFound(format!(
                "notification thread {thread_id}"
            )));
        }
        self.rev += 1;
        Ok(Metered {
            value: (),
            usage: Usage::rest(1),
        })
    }
}
