//! SQLite storage: two files, one writer thread per file, read-only readers (ADR-0003, ADR-0008).
//!
//! No operation here commits across both files: in WAL mode such a transaction is atomic per file
//! only. Callers that touch both files do it in ordered, repeatable steps.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;

use rusqlite::{Connection, OpenFlags};

/// Bump when the cache schema changes. A `cache.db` with another version is deleted and rebuilt.
const CACHE_SCHEMA_VERSION: i64 = 25;
/// Only what GitHub returned (ADR-0008). `updated_at` is GitHub's ISO 8601 UTC text, so text order
/// is time order. The cache is rebuilt, never migrated: change the schema and bump the version.
const CACHE_SCHEMA: &str = "
CREATE TABLE issue (
    node_id TEXT PRIMARY KEY,
    repo TEXT NOT NULL,
    number INTEGER NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('open', 'closed')),
    -- JSON arrays of {name, color} and {login, avatar_url}.
    labels TEXT NOT NULL,
    assignees TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    -- JSON of the issue's status, priority, effort and milestone (ADR-0012).
    planning TEXT NOT NULL,
    UNIQUE (repo, number)
) STRICT;

-- What a chosen repository offers to plan with: a JSON `RepoPlanning` (statuses, and the
-- owner's Priority and Effort fields). One row per repository, `owner/name`.
CREATE TABLE repo_planning (
    repo TEXT PRIMARY KEY,
    definition TEXT NOT NULL
) STRICT;

-- Sub-issues and dependencies. `kind` is 'sub_issue' (to is a sub-issue of from) or
-- 'blocked_by' (from is blocked by to).
CREATE TABLE issue_link (
    from_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('sub_issue', 'blocked_by')),
    to_id TEXT NOT NULL,
    PRIMARY KEY (from_id, kind, to_id)
) STRICT;

-- Issue comments. The issue is named by repository and number, as GitHub's comment carries it;
-- comments on pull requests are left out when read. `database_id` is GitHub's REST `id`.
CREATE TABLE comment (
    node_id TEXT PRIMARY KEY,
    database_id INTEGER NOT NULL,
    repo TEXT NOT NULL,
    issue_number INTEGER NOT NULL,
    author_login TEXT NOT NULL,
    author_avatar_url TEXT NOT NULL,
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;

CREATE INDEX comment_by_issue ON comment (repo, issue_number);

-- Releases (milestone 10): drafts and published releases per repository.
CREATE TABLE release (
    node_id TEXT PRIMARY KEY,
    database_id INTEGER NOT NULL,
    repo TEXT NOT NULL,
    tag_name TEXT NOT NULL,
    target_commitish TEXT NOT NULL,
    name TEXT NOT NULL,
    body TEXT NOT NULL,
    draft INTEGER NOT NULL CHECK (draft IN (0, 1)),
    prerelease INTEGER NOT NULL CHECK (prerelease IN (0, 1)),
    author_login TEXT NOT NULL,
    author_avatar_url TEXT NOT NULL,
    created_at TEXT NOT NULL,
    published_at TEXT,
    updated_at TEXT NOT NULL,
    html_url TEXT NOT NULL
) STRICT;

CREATE INDEX release_by_repo ON release (repo, published_at, created_at);

-- Git tags per repository, resolved to commit OIDs. Preserves tags without releases.
CREATE TABLE tag (
    repo TEXT NOT NULL,
    name TEXT NOT NULL,
    commit_oid TEXT NOT NULL,
    PRIMARY KEY (repo, name)
) STRICT;

-- Repository milestones, used as a starting path for release drafts.
CREATE TABLE milestone (
    node_id TEXT PRIMARY KEY,
    repo TEXT NOT NULL,
    number INTEGER NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL,
    state TEXT NOT NULL,
    due_on TEXT,
    open_issues INTEGER NOT NULL,
    closed_issues INTEGER NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (repo, number)
) STRICT;

-- Cached release comparison previews, keyed by (repo, base_oid, target_oid, milestone_id).
-- Invalidated whenever a referenced tag moves to a new commit OID.
CREATE TABLE release_comparison (
    cache_key TEXT PRIMARY KEY,
    repo TEXT NOT NULL,
    base_oid TEXT,
    target_oid TEXT NOT NULL,
    milestone_id TEXT,
    payload TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;

-- Where each Reader stopped, per scope (a repository, say). It lives in the cache on
-- purpose: when the cache is rebuilt, the Readers start over with a full read.
CREATE TABLE read_cursor (
    reader TEXT NOT NULL,
    scope TEXT NOT NULL,
    since TEXT,
    etag TEXT,
    -- The page `etag` belongs to; NULL is page 1.
    etag_page INTEGER,
    PRIMARY KEY (reader, scope)
) STRICT;

-- Rate-limit usage per clock hour and limit (ADR-0004 point 4). `hour` is the start of the hour
-- in ms since the epoch, UTC; `resource` is GitHub's name ('core' for REST, 'graphql').
-- `spent` is what the app spent; the rest is the latest `x-ratelimit-*` reading in that hour,
-- for the whole account (agents included), NULL until one arrives.
CREATE TABLE rate_usage (
    hour INTEGER NOT NULL,
    resource TEXT NOT NULL CHECK (resource IN ('core', 'graphql')),
    spent INTEGER NOT NULL,
    limit_total INTEGER,
    remaining INTEGER,
    used INTEGER,
    reset_at INTEGER,
    PRIMARY KEY (hour, resource)
) STRICT;

-- GitHub notification threads from `GET /notifications?all=true` (Milestone 8).
CREATE TABLE notification (
    thread_id TEXT PRIMARY KEY,
    repo TEXT NOT NULL,
    repo_id TEXT,
    reason TEXT NOT NULL,
    subject_type TEXT NOT NULL,
    subject_title TEXT NOT NULL,
    subject_url TEXT,
    latest_comment_url TEXT,
    subject_id TEXT,
    subject_number INTEGER,
    unread INTEGER NOT NULL CHECK (unread IN (0, 1)),
    updated_at TEXT NOT NULL,
    last_read_at TEXT,
    -- The `updated_at` GitHub confirmed as done (`DELETE /notifications/threads/{id}`): the
    -- thread stays out of the Inbox until newer activity moves `updated_at` past it.
    done_revision TEXT
) STRICT;

-- Derived local alerts from M7 (PRs & checks), M9 (Actions runs) and M10 (draft releases).
CREATE TABLE inbox_alert (
    row_key TEXT PRIMARY KEY,
    state_key TEXT NOT NULL,
    source TEXT NOT NULL,
    repo TEXT NOT NULL,
    repo_id TEXT,
    reason TEXT NOT NULL,
    subject_id TEXT NOT NULL,
    occurrence TEXT NOT NULL,
    title TEXT NOT NULL,
    detail TEXT,
    event_time TEXT NOT NULL,
    revision TEXT NOT NULL,
    target_json TEXT
) STRICT;

CREATE INDEX inbox_alert_by_state_key ON inbox_alert (state_key);

-- Actions workflows per repository (milestone 9).
CREATE TABLE actions_workflow (
    repo TEXT NOT NULL,
    id INTEGER NOT NULL,
    node_id TEXT NOT NULL,
    name TEXT NOT NULL,
    path TEXT NOT NULL,
    state TEXT NOT NULL,
    dispatchable INTEGER NOT NULL DEFAULT 0,
    html_url TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (repo, id)
) STRICT;

-- Actions workflow runs per repository. Attempt-first comparison is enforced by storage.
CREATE TABLE actions_run (
    repo TEXT NOT NULL,
    id INTEGER NOT NULL,
    node_id TEXT NOT NULL,
    workflow_id INTEGER NOT NULL,
    workflow_name TEXT NOT NULL,
    name TEXT NOT NULL,
    run_number INTEGER NOT NULL,
    attempt INTEGER NOT NULL,
    status TEXT NOT NULL,
    conclusion TEXT,
    head_sha TEXT NOT NULL,
    head_branch TEXT NOT NULL,
    event TEXT NOT NULL,
    actor_login TEXT NOT NULL,
    actor_avatar_url TEXT NOT NULL,
    html_url TEXT NOT NULL,
    created_at TEXT NOT NULL,
    started_at TEXT,
    updated_at TEXT NOT NULL,
    completed_at TEXT,
    last_transition_at INTEGER NOT NULL,
    last_active_observed_at INTEGER,
    -- When the jobs of the current attempt were last read, by the run detail or by the
    -- Runs Reader looking for step progress before calling a run stuck.
    jobs_read_at INTEGER,
    PRIMARY KEY (repo, id)
) STRICT;

CREATE INDEX actions_run_by_repo_workflow ON actions_run (repo, workflow_id, updated_at DESC);

-- Attempt-scoped jobs for a run. Late attempt-1 jobs stay attached to attempt 1.
CREATE TABLE actions_job (
    repo TEXT NOT NULL,
    run_id INTEGER NOT NULL,
    run_attempt INTEGER NOT NULL,
    id INTEGER NOT NULL,
    name TEXT NOT NULL,
    status TEXT NOT NULL,
    conclusion TEXT,
    started_at TEXT,
    completed_at TEXT,
    html_url TEXT NOT NULL,
    steps TEXT NOT NULL,
    PRIMARY KEY (repo, run_id, run_attempt, id)
) STRICT;

-- Typed run transitions (failed / stuck) for M8 Inbox consumption.
CREATE TABLE actions_run_transition (
    key TEXT PRIMARY KEY,
    repo TEXT NOT NULL,
    run_id INTEGER NOT NULL,
    workflow_id INTEGER NOT NULL,
    workflow_name TEXT NOT NULL,
    run_name TEXT NOT NULL,
    attempt INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('failed', 'stuck')),
    occurred_at INTEGER NOT NULL,
    active INTEGER NOT NULL,
    head_sha TEXT NOT NULL,
    head_branch TEXT NOT NULL
) STRICT;

-- Pull requests (milestone 7). Closed and merged PRs stay readable by ID.
CREATE TABLE pull_request (
    node_id TEXT PRIMARY KEY,
    repo TEXT NOT NULL,
    repo_id TEXT NOT NULL DEFAULT '',
    number INTEGER NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    author_login TEXT NOT NULL,
    author_avatar_url TEXT NOT NULL DEFAULT '',
    author_is_bot INTEGER NOT NULL DEFAULT 0,
    labels TEXT NOT NULL DEFAULT '[]',
    state TEXT NOT NULL CHECK (state IN ('open', 'closed', 'merged')),
    is_draft INTEGER NOT NULL DEFAULT 0,
    head_oid TEXT NOT NULL DEFAULT '',
    head_ref_name TEXT NOT NULL DEFAULT '',
    head_ref_id TEXT,
    head_repo TEXT,
    head_repo_id TEXT,
    base_ref_name TEXT NOT NULL DEFAULT '',
    is_head_default_branch INTEGER NOT NULL DEFAULT 0,
    head_branch_deleted INTEGER NOT NULL DEFAULT 0,
    default_merge_method TEXT NOT NULL DEFAULT 'merge',
    review_decision TEXT NOT NULL DEFAULT 'none',
    requested_reviewers TEXT NOT NULL DEFAULT '[]',
    check_rollup TEXT NOT NULL DEFAULT 'none',
    merge_eligibility TEXT NOT NULL DEFAULT 'unknown',
    url TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL,
    merged_at TEXT,
    closed_at TEXT,
    -- The `updated_at` this PR had when its whole detail was last read: the detail is fresh
    -- while it equals the PR's own `updated_at` (the list's free probe keeps that one current).
    detail_updated_at TEXT NOT NULL DEFAULT '',
    UNIQUE (repo, number)
) STRICT;

CREATE INDEX pull_request_by_repo ON pull_request (repo, state, updated_at);

-- Closing issue references for each PR (milestone 7).
CREATE TABLE linked_pr (
    issue_id TEXT NOT NULL,
    pr_id TEXT NOT NULL,
    PRIMARY KEY (issue_id, pr_id)
) STRICT;

CREATE INDEX linked_pr_by_pr ON linked_pr (pr_id);

-- Reviews on a PR, tied to their reviewed commit OID.
CREATE TABLE pr_review (
    node_id TEXT PRIMARY KEY,
    pr_id TEXT NOT NULL,
    author_login TEXT NOT NULL,
    author_avatar_url TEXT NOT NULL DEFAULT '',
    author_is_bot INTEGER NOT NULL DEFAULT 0,
    state TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    commit_oid TEXT NOT NULL DEFAULT '',
    submitted_at TEXT NOT NULL DEFAULT ''
) STRICT;

CREATE INDEX pr_review_by_pr ON pr_review (pr_id, submitted_at);

-- Conversation comments on a PR.
CREATE TABLE pr_comment (
    node_id TEXT PRIMARY KEY,
    database_id INTEGER NOT NULL DEFAULT 0,
    pr_id TEXT NOT NULL,
    repo TEXT NOT NULL,
    pr_number INTEGER NOT NULL,
    author_login TEXT NOT NULL,
    author_avatar_url TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;

CREATE INDEX pr_comment_by_pr ON pr_comment (pr_id, created_at);

-- Timeline events on a PR.
CREATE TABLE pr_timeline (
    node_id TEXT PRIMARY KEY,
    pr_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    actor_login TEXT NOT NULL DEFAULT '',
    detail TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
) STRICT;

CREATE INDEX pr_timeline_by_pr ON pr_timeline (pr_id, created_at);

-- Changed files on a PR.
CREATE TABLE pr_file (
    pr_id TEXT NOT NULL,
    path TEXT NOT NULL,
    additions INTEGER NOT NULL DEFAULT 0,
    deletions INTEGER NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'modified',
    PRIMARY KEY (pr_id, path)
) STRICT;

-- Check runs and commit statuses keyed by (repo, head_oid, context_key).
-- A new head_oid detaches old checks immediately.
CREATE TABLE check_context (
    repo TEXT NOT NULL,
    head_oid TEXT NOT NULL,
    context_key TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('check_run', 'status_context')),
    name TEXT NOT NULL,
    status TEXT NOT NULL,
    conclusion TEXT NOT NULL,
    details_url TEXT,
    provider TEXT NOT NULL DEFAULT '',
    check_run_id INTEGER,
    check_suite_id INTEGER,
    actions_job TEXT,
    step_info TEXT NOT NULL,
    retry_capability TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT '',
    started_at TEXT,
    completed_at TEXT,
    PRIMARY KEY (repo, head_oid, context_key)
) STRICT;

-- Typed facts emitted by PR and check readers for Milestone 8 (Inbox).
CREATE TABLE pr_fact (
    fact_key TEXT PRIMARY KEY,
    payload TEXT NOT NULL,
    occurred_at TEXT NOT NULL
) STRICT;

-- PR facts the Inbox already consumed (`inbox::producers`). Rebuilt with `pr_fact`, so a cache
-- rebuild replays every fact once.
CREATE TABLE inbox_fact_seen (
    fact_key TEXT PRIMARY KEY
) STRICT;";

/// `state.db` migrations, in order. `PRAGMA user_version` is the number already applied.
/// Never edit an entry that has shipped: add a new one.
const STATE_MIGRATIONS: &[&str] = &[
    "CREATE TABLE preference (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;",
    // The write queue (ADR-0008 decision 3). The response is stored only once confirmed, so the
    // confirmation can be finished after a crash without calling GitHub again.
    "CREATE TABLE write_queue (
        id INTEGER PRIMARY KEY,
        state TEXT NOT NULL
            CHECK (state IN ('pending', 'sending', 'confirmed', 'rejected', 'unknown')),
        payload TEXT NOT NULL,
        response_node_id TEXT,
        response_updated_at TEXT,
        response_body TEXT,
        CHECK ((state = 'confirmed') = (response_body IS NOT NULL))
    ) STRICT;",
    // What the user chose to sync: repositories (`owner/name`) and Projects (`node_id`).
    "CREATE TABLE source (
        kind TEXT NOT NULL CHECK (kind IN ('repo', 'project')),
        key TEXT NOT NULL,
        PRIMARY KEY (kind, key)
    ) STRICT;",
    // Which Project fields play status, priority and cycle (ADR-0011 decision 3). Detected on
    // the first read of a Project; never overwritten by later reads, so a correction stays.
    "CREATE TABLE project_mapping (
        project_id TEXT PRIMARY KEY,
        status_field_id TEXT,
        priority_field_id TEXT,
        cycle_field_id TEXT
    ) STRICT;",
    // A Project's name for people, from the picker or learned on the first read. Empty for a
    // repository, or until known.
    "ALTER TABLE source ADD COLUMN title TEXT NOT NULL DEFAULT '';",
    // The Sender (milestone 3): how many sends failed on the network, the last error (or why
    // GitHub refused it), and when the entry may be sent again (ms since the epoch).
    "ALTER TABLE write_queue ADD COLUMN attempts INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE write_queue ADD COLUMN error TEXT;
     ALTER TABLE write_queue ADD COLUMN not_before INTEGER NOT NULL DEFAULT 0;",
    // Text being written in pard and not sent yet (architecture.md › Data model), by what it is
    // for: `comment:<issue node_id>` for an issue's comment box. `sha` is a document's source,
    // for later.
    "CREATE TABLE draft (
        key TEXT PRIMARY KEY,
        body TEXT NOT NULL,
        sha TEXT
    ) STRICT;",
    // The field that plays estimate (ADR-0011 decision 4: pard can add it when missing).
    "ALTER TABLE project_mapping ADD COLUMN estimate_field_id TEXT;",
    // Who asked for the write (`write_queue::Priority`): 0 the user, 1 pard in the background
    // (auto-add). The Sender takes the lowest first, then the oldest.
    "ALTER TABLE write_queue ADD COLUMN priority INTEGER NOT NULL DEFAULT 0;",
    // User-created or imported themes (ADR-0009, architecture.md › Data model). `colors` is a
    // JSON object mapping semantic token names to color values; the UI validates tokens and
    // WCAG AA contrast.
    "CREATE TABLE theme (
        position INTEGER NOT NULL,
        name TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        colors TEXT NOT NULL
    ) STRICT;",
    // Inbox local visibility (snooze deadlines and mute) and local-only alert read revisions
    // (ADR-0003, Milestone 8). Survives cache rebuilds.
    "CREATE TABLE notification_state (
        state_key TEXT PRIMARY KEY,
        snoozed_until_ms INTEGER,
        muted INTEGER NOT NULL DEFAULT 0 CHECK (muted IN (0, 1))
    ) STRICT;
     CREATE TABLE inbox_local_read (
        row_key TEXT PRIMARY KEY,
        read_revision TEXT NOT NULL
    ) STRICT;",
    // Actions command acceptance status (milestone 9): kept separate from run state in cache.db.
    "CREATE TABLE actions_command_status (
        action_id INTEGER PRIMARY KEY,
        repo TEXT NOT NULL,
        workflow_id INTEGER,
        run_id INTEGER,
        attempt INTEGER,
        kind TEXT NOT NULL,
        state TEXT NOT NULL,
        reason TEXT,
        updated_at INTEGER NOT NULL
    ) STRICT;",
    // PR check failure episodes per (pr_id, head_oid) for the Inbox (milestone 8): repeated
    // failing samples stay one occurrence and recovery then failure starts a new one. Moved here
    // from cache.db so a cache rebuild never restarts the episode count, which would give a new
    // failure the key (and the read state in `inbox_local_read`) of an old one.
    "CREATE TABLE inbox_check_state (
        pr_id TEXT NOT NULL,
        head_oid TEXT NOT NULL,
        active_occurrence TEXT,
        episode INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (pr_id, head_oid)
    ) STRICT;",
    // Local-only Inbox alerts marked done (Milestone 8): the alert's revision when it was marked,
    // so it leaves the Inbox until a newer revision. Survives cache rebuilds.
    "CREATE TABLE inbox_local_done (
        row_key TEXT PRIMARY KEY,
        done_revision TEXT NOT NULL
    ) STRICT;",
    // What a generated theme was generated from, as JSON; NULL for a theme written color by
    // color, which every theme saved before this column is.
    "ALTER TABLE theme ADD COLUMN generator TEXT;",
    // Pard projects (ADR-0013): saved groupings that live on the user's side. `updated_at` moves
    // only when the content changes, and a delete sets `deleted_at` instead of removing the row,
    // so a later sync can tell a delete from a project it never saw. The order has its own
    // `updated_at` (`pard_project_order`, one row); `position` only ranks the rows.
    "CREATE TABLE pard_project (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        icon TEXT NOT NULL,
        position INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        deleted_at INTEGER
    ) STRICT;
     CREATE TABLE pard_project_source (
        project_id TEXT NOT NULL REFERENCES pard_project (id),
        position INTEGER NOT NULL,
        owner TEXT NOT NULL,
        repo TEXT NOT NULL,
        label TEXT,
        PRIMARY KEY (project_id, position)
    ) STRICT;
     CREATE TABLE pard_project_order (
        only_row INTEGER PRIMARY KEY CHECK (only_row = 1),
        updated_at INTEGER NOT NULL
    ) STRICT;",
    // Project sync (ADR-0013): the private repository the pard projects are kept in, and what is
    // known of its file. One row while the sync is on. The file's last text, `sha` and `ETag`
    // are what the next read and write start from; nothing is queued, what is pending is the
    // difference between that text and the projects.
    "CREATE TABLE project_sync (
        only_row INTEGER PRIMARY KEY CHECK (only_row = 1),
        owner TEXT NOT NULL,
        repo TEXT NOT NULL,
        sha TEXT,
        etag TEXT,
        content TEXT,
        matched_at INTEGER,
        problem TEXT
    ) STRICT;",
    // GitHub Projects leave the product (ADR-0012). Order matters: first the queued writes that
    // only a Project understood, in every state (a `confirmed` one holds an answer this build
    // can no longer read, which would stop `Engine::open`), then the Projects the user chose,
    // the field mapping, and the preferences auto-add kept. A `create_issue` that went into a
    // Project stays: it only loses the entries that chained after it. `priority` stays in
    // `write_queue` because migrations are append-only; nothing reads it.
    "DELETE FROM write_queue
        WHERE json_extract(payload, '$.kind') IN (
            'set_item_option', 'add_to_project', 'create_project', 'set_field_options',
            'create_field', 'link_repository', 'set_project_readme'
        );
     DELETE FROM source WHERE kind = 'project';
     DROP TABLE project_mapping;
     DELETE FROM preference WHERE key LIKE 'auto\\_add\\_%' ESCAPE '\\';",
    // Every new release draft has its own id. The one slot they shared in a repository
    // (`composer`) becomes a draft like the others, so the text left there is in the list.
    "UPDATE draft SET
        key = substr(key, 1, length(key) - length('composer')) || 'draft-release-' || rowid,
        body = json_set(body, '$.draft_id', 'draft-release-' || rowid)
      WHERE key LIKE 'release\\_draft:%:composer' ESCAPE '\\';",
    // Saved views: named, reusable issue filters and layouts kept in state.db.
    "CREATE TABLE saved_view (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        project_id TEXT,
        pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1)),
        layout TEXT NOT NULL DEFAULT 'list' CHECK (layout IN ('list', 'board')),
        filters TEXT NOT NULL,
        position INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;",
    // A saved view wears an icon of its own and opens in any of the four ways to look at issues
    // (2026-12-19). The layout check changes, so the table is rebuilt; every row keeps its order.
    "CREATE TABLE saved_view_next (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        icon TEXT NOT NULL DEFAULT 'layers',
        project_id TEXT,
        pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1)),
        layout TEXT NOT NULL DEFAULT 'list'
            CHECK (layout IN ('list', 'board', 'timeline', 'split')),
        filters TEXT NOT NULL,
        position INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
     INSERT INTO saved_view_next (id, name, project_id, pinned, layout, filters, position, updated_at)
        SELECT id, name, project_id, pinned, layout, filters, position, updated_at FROM saved_view;
     DROP TABLE saved_view;
     ALTER TABLE saved_view_next RENAME TO saved_view;",
    // The color a project or a view draws its icon in, by name; NULL is none, which every row
    // from before this column has.
    "ALTER TABLE pard_project ADD COLUMN color TEXT;
     ALTER TABLE saved_view ADD COLUMN color TEXT;",
];

/// Tokenizer for every FTS5 table: ignores case and diacritics ("decisao" finds "decisão").
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by the first FTS5 table, in milestone 1")
)]
pub(crate) const FTS_TOKENIZE: &str = "unicode61 remove_diacritics 2";

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("could not reset {path}: {source}")]
    Reset {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("could not start the {name} writer thread: {source}")]
    WriterThread {
        name: &'static str,
        source: std::io::Error,
    },
    #[error("the {0} writer thread has stopped")]
    WriterGone(&'static str),
    #[error(
        "state.db is at version {found}, newer than this build knows ({known}); update the app"
    )]
    StateFromNewerBuild { found: i64, known: i64 },
}

#[derive(Debug, Clone, Copy)]
enum Durability {
    /// A power cut may undo the last commits, never corrupt the file. Fine for a rebuildable cache.
    Normal,
    /// One more fsync per commit. For the write queue, which holds the user's actions.
    Full,
}

pub(crate) struct Storage {
    pub(crate) cache: Writer,
    pub(crate) state: Writer,
    /// Reads of `cache.db` for the UI's store (`snapshot`, `fetch`), apart from the writer.
    pub(crate) cache_reader: Reader,
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only the tests open more readers")
    )]
    pub(crate) cache_path: PathBuf,
}

impl Storage {
    pub(crate) fn open(dir: &Path) -> Result<Storage, DbError> {
        let cache_path = dir.join("cache.db");
        let state_path = dir.join("state.db");
        let cache = Writer::spawn("cache", open_cache(&cache_path)?)?;
        let state = Writer::spawn("state", open_state(&state_path)?)?;
        // After the writer, so the file and its schema exist.
        let cache_reader = Reader {
            conn: Mutex::new(open_reader(&cache_path)?),
        };
        Ok(Storage {
            cache,
            state,
            cache_reader,
            cache_path,
        })
    }

    /// In-memory `Storage` for tests that do not exercise disk durability, WAL or reopening.
    /// Uses a unique shared-cache URI per call so `cache` and `cache_reader` see the same DB.
    #[cfg(test)]
    pub(crate) fn open_in_memory() -> Result<Storage, DbError> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let cache_uri = format!("file:pard_test_cache_{id}?mode=memory&cache=shared");
        let state_uri = format!("file:pard_test_state_{id}?mode=memory&cache=shared");

        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
            | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
            | rusqlite::OpenFlags::SQLITE_OPEN_URI;

        let mut cache_conn = Connection::open_with_flags(&cache_uri, flags)?;
        cache_conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")?;
        {
            let tx = cache_conn.transaction()?;
            tx.execute_batch(CACHE_SCHEMA)?;
            tx.pragma_update(None, "user_version", CACHE_SCHEMA_VERSION)?;
            tx.commit()?;
        }

        let mut state_conn = Connection::open_with_flags(&state_uri, flags)?;
        state_conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")?;
        migrate_state(&mut state_conn)?;

        let reader_flags =
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI;
        let reader_conn = Connection::open_with_flags(&cache_uri, reader_flags)?;
        reader_conn.execute_batch("PRAGMA busy_timeout = 5000;")?;

        let cache = Writer::spawn("cache", cache_conn)?;
        let state = Writer::spawn("state", state_conn)?;
        let cache_reader = Reader {
            conn: Mutex::new(reader_conn),
        };
        Ok(Storage {
            cache,
            state,
            cache_reader,
            cache_path: PathBuf::from(cache_uri),
        })
    }
}

fn configure(conn: &Connection, durability: Durability) -> rusqlite::Result<()> {
    let synchronous = match durability {
        Durability::Normal => "NORMAL",
        Durability::Full => "FULL",
    };
    conn.execute_batch(&format!(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = {synchronous};
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;
         PRAGMA temp_store = MEMORY;"
    ))
}

fn user_version(conn: &Connection) -> rusqlite::Result<i64> {
    conn.pragma_query_value(None, "user_version", |row| row.get(0))
}

fn open_cache(path: &Path) -> Result<Connection, DbError> {
    let mut conn = Connection::open(path)?;
    let mut version = user_version(&conn)?;
    if version != 0 && version != CACHE_SCHEMA_VERSION {
        drop(conn);
        delete_db_files(path)?;
        conn = Connection::open(path)?;
        version = 0;
    }
    configure(&conn, Durability::Normal)?;
    if version == 0 {
        let tx = conn.transaction()?;
        tx.execute_batch(CACHE_SCHEMA)?;
        tx.pragma_update(None, "user_version", CACHE_SCHEMA_VERSION)?;
        tx.commit()?;
    }
    Ok(conn)
}

fn open_state(path: &Path) -> Result<Connection, DbError> {
    let mut conn = Connection::open(path)?;
    configure(&conn, Durability::Full)?;
    migrate_state(&mut conn)?;
    Ok(conn)
}

fn migrate_state(conn: &mut Connection) -> Result<(), DbError> {
    let known = i64::try_from(STATE_MIGRATIONS.len()).unwrap_or(i64::MAX);
    let found = user_version(conn)?;
    if found > known {
        return Err(DbError::StateFromNewerBuild { found, known });
    }
    for (index, sql) in STATE_MIGRATIONS
        .iter()
        .enumerate()
        .skip(usize::try_from(found).unwrap_or(0))
    {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(
            None,
            "user_version",
            i64::try_from(index + 1).unwrap_or(i64::MAX),
        )?;
        tx.commit()?;
    }
    Ok(())
}

fn delete_db_files(path: &Path) -> Result<(), DbError> {
    for suffix in ["", "-wal", "-shm"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        let file = PathBuf::from(file);
        match std::fs::remove_file(&file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => return Err(DbError::Reset { path: file, source }),
        }
    }
    Ok(())
}

/// A read-only connection. `query_only` makes any write fail, even through a bug.
pub(crate) fn open_reader(path: &Path) -> Result<Connection, DbError> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.execute_batch("PRAGMA query_only = ON; PRAGMA busy_timeout = 5000;")?;
    Ok(conn)
}

/// A read-only connection to one file (architecture rule 3), shared by the reads that do not
/// go through the writer. Reads see what the writer committed (WAL).
pub(crate) struct Reader {
    conn: Mutex<Connection>,
}

impl Reader {
    /// Runs `work` on the read connection, one call at a time.
    pub(crate) fn call<R>(
        &self,
        work: impl FnOnce(&Connection) -> rusqlite::Result<R>,
    ) -> Result<R, DbError> {
        // A panic during a read leaves the connection usable: nothing was written.
        let conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(work(&conn)?)
    }

    /// Runs `work` inside one read transaction: every read in it sees the file as it was when
    /// the first one started, even if the writer commits meanwhile (WAL). `work` must not call
    /// this reader again.
    pub(crate) fn transaction<R>(
        &self,
        work: impl FnOnce(&Connection) -> rusqlite::Result<R>,
    ) -> Result<R, DbError> {
        self.call(|conn| {
            let tx = conn.unchecked_transaction()?;
            let result = work(&tx)?;
            tx.commit()?;
            Ok(result)
        })
    }
}

type Job = Box<dyn FnOnce(&mut Connection) + Send>;

/// The only write connection of one file (architecture rule 3).
///
/// Owns a thread that runs each job in order. Deliberately not `Clone`, and it never leaves
/// this crate: every write to a file goes through its single `Writer`.
pub(crate) struct Writer {
    name: &'static str,
    jobs: Option<mpsc::Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    fn spawn(name: &'static str, mut conn: Connection) -> Result<Writer, DbError> {
        let (jobs, inbox) = mpsc::channel::<Job>();
        let thread = std::thread::Builder::new()
            .name(format!("{name}-writer"))
            .spawn(move || {
                for job in inbox {
                    job(&mut conn);
                }
                // Best effort on close: refreshes the query planner statistics.
                let _ = conn.execute_batch("PRAGMA optimize;");
            })
            .map_err(|source| DbError::WriterThread { name, source })?;
        Ok(Writer {
            name,
            jobs: Some(jobs),
            thread: Some(thread),
        })
    }

    /// Runs `work` on the writer thread and waits for its result.
    pub(crate) fn call<R, F>(&self, work: F) -> Result<R, DbError>
    where
        R: Send + 'static,
        F: FnOnce(&mut Connection) -> rusqlite::Result<R> + Send + 'static,
    {
        let (reply, answer) = mpsc::sync_channel(1);
        let job: Job = Box::new(move |conn| {
            let _ = reply.send(work(conn));
        });
        let jobs = self.jobs.as_ref().ok_or(DbError::WriterGone(self.name))?;
        jobs.send(job).map_err(|_| DbError::WriterGone(self.name))?;
        let result = answer.recv().map_err(|_| DbError::WriterGone(self.name))?;
        Ok(result?)
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pragma_text(conn: &Connection, name: &str) -> String {
        conn.pragma_query_value(None, name, |row| row.get::<_, rusqlite::types::Value>(0))
            .map(|v| match v {
                rusqlite::types::Value::Integer(i) => i.to_string(),
                rusqlite::types::Value::Text(t) => t,
                other => format!("{other:?}"),
            })
            .unwrap()
    }

    #[test]
    fn files_use_wal_and_their_own_durability() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();

        let cache = storage
            .cache
            .call(|c| {
                Ok((
                    pragma_text(c, "journal_mode"),
                    pragma_text(c, "synchronous"),
                    pragma_text(c, "foreign_keys"),
                ))
            })
            .unwrap();
        let state = storage
            .state
            .call(|c| {
                Ok((
                    pragma_text(c, "journal_mode"),
                    pragma_text(c, "synchronous"),
                ))
            })
            .unwrap();

        // synchronous: 1 = NORMAL, 2 = FULL.
        assert_eq!(cache, ("wal".to_string(), "1".to_string(), "1".to_string()));
        assert_eq!(state, ("wal".to_string(), "2".to_string()));
    }

    #[test]
    fn writer_commits_survive_a_reopen() {
        let dir = tempfile::tempdir().unwrap();
        {
            let storage = Storage::open(dir.path()).unwrap();
            storage
                .state
                .call(|c| {
                    c.execute(
                        "INSERT INTO preference (key, value) VALUES ('theme', 'ayu-dark')",
                        [],
                    )
                })
                .unwrap();
        }
        let storage = Storage::open(dir.path()).unwrap();
        let theme: String = storage
            .state
            .call(|c| {
                c.query_row(
                    "SELECT value FROM preference WHERE key = 'theme'",
                    [],
                    |r| r.get(0),
                )
            })
            .unwrap();
        assert_eq!(theme, "ayu-dark");
    }

    #[test]
    fn reader_refuses_writes() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        storage
            .cache
            .call(|c| c.execute_batch("CREATE TABLE note (body TEXT) STRICT;"))
            .unwrap();

        let reader = open_reader(&storage.cache_path).unwrap();
        let write = reader.execute("INSERT INTO note (body) VALUES ('x')", []);
        assert!(write.is_err(), "a reader connection must not write");
        let count: i64 = reader
            .query_row("SELECT count(*) FROM note", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn a_read_transaction_sees_one_moment_of_the_file_while_the_writer_commits() {
        let dir = tempfile::tempdir().unwrap();
        let storage = Storage::open(dir.path()).unwrap();
        storage
            .cache
            .call(|c| c.execute_batch("CREATE TABLE note (body TEXT) STRICT;"))
            .unwrap();
        let count =
            |c: &Connection| c.query_row("SELECT count(*) FROM note", [], |r| r.get::<_, i64>(0));
        let insert = || {
            storage
                .cache
                .call(|c| c.execute("INSERT INTO note (body) VALUES ('x')", []))
                .unwrap();
        };

        let (first, second) = storage
            .cache_reader
            .transaction(|c| {
                let first = count(c)?;
                insert();
                Ok((first, count(c)?))
            })
            .unwrap();
        assert_eq!((first, second), (0, 0), "the commit in between stays out");

        let (again, after) = storage
            .cache_reader
            .call(|c| Ok((count(c)?, count(c)?)))
            .unwrap();
        assert_eq!((again, after), (1, 1), "the next read sees it");

        // Outside a transaction two reads can differ: that is what the transaction prevents.
        let (first, second) = storage
            .cache_reader
            .call(|c| {
                let first = count(c)?;
                insert();
                Ok((first, count(c)?))
            })
            .unwrap();
        assert_eq!((first, second), (1, 2));
    }

    #[test]
    fn cache_with_another_schema_version_is_rebuilt() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.db");
        {
            let conn = open_cache(&path).unwrap();
            conn.execute_batch("CREATE TABLE marker (x INTEGER) STRICT;")
                .unwrap();
            conn.pragma_update(None, "user_version", CACHE_SCHEMA_VERSION + 1)
                .unwrap();
        }

        let conn = open_cache(&path).unwrap();
        let markers: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name = 'marker'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(markers, 0, "the old cache must be gone");
        assert_eq!(user_version(&conn).unwrap(), CACHE_SCHEMA_VERSION);
    }

    /// GitHub Projects leave the product (ADR-0012): a cache of the version before still holds
    /// their tables and their read cursors, so it is rebuilt, and read again, without them.
    #[test]
    fn a_cache_from_before_the_removal_of_projects_is_rebuilt_without_their_tables() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.db");
        {
            let conn = open_cache(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE project (id TEXT PRIMARY KEY) STRICT;
                 CREATE TABLE project_field (field_id TEXT PRIMARY KEY) STRICT;
                 CREATE TABLE project_item (node_id TEXT PRIMARY KEY) STRICT;
                 INSERT INTO read_cursor (reader, scope) VALUES ('project_items', 'P');",
            )
            .unwrap();
            // The last version that had the Project tables: the bump must go past it.
            const LAST_CACHE_WITH_PROJECTS: i64 = 23;
            conn.pragma_update(None, "user_version", LAST_CACHE_WITH_PROJECTS)
                .unwrap();
        }

        let conn = open_cache(&path).unwrap();

        let left: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_schema
                 WHERE name IN ('project', 'project_field', 'project_item')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let cursors: i64 = conn
            .query_row("SELECT count(*) FROM read_cursor", [], |r| r.get(0))
            .unwrap();
        assert_eq!((left, cursors), (0, 0));
        assert_eq!(user_version(&conn).unwrap(), CACHE_SCHEMA_VERSION);
    }

    /// ADR-0012 added the planning columns and the definitions table: a cache from before has
    /// neither, so it is rebuilt (and read again) rather than patched.
    #[test]
    fn a_cache_from_before_the_planning_columns_is_rebuilt_with_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.db");
        {
            let conn = open_cache(&path).unwrap();
            conn.execute_batch("DROP TABLE repo_planning; ALTER TABLE issue DROP COLUMN planning;")
                .unwrap();
            conn.pragma_update(None, "user_version", CACHE_SCHEMA_VERSION - 1)
                .unwrap();
        }

        let conn = open_cache(&path).unwrap();

        let has = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(
            has("SELECT count(*) FROM pragma_table_info('issue') WHERE name = 'planning'"),
            1
        );
        assert_eq!(
            has("SELECT count(*) FROM sqlite_schema WHERE name = 'repo_planning'"),
            1
        );
        assert_eq!(user_version(&conn).unwrap(), CACHE_SCHEMA_VERSION);
    }

    #[test]
    fn cache_with_the_same_schema_version_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cache.db");
        {
            let conn = open_cache(&path).unwrap();
            conn.execute_batch("CREATE TABLE marker (x INTEGER) STRICT;")
                .unwrap();
        }

        let conn = open_cache(&path).unwrap();
        let markers: i64 = conn
            .query_row(
                "SELECT count(*) FROM sqlite_schema WHERE name = 'marker'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(markers, 1);
    }

    #[test]
    fn state_is_migrated_to_the_latest_version() {
        let dir = tempfile::tempdir().unwrap();
        let conn = open_state(&dir.path().join("state.db")).unwrap();
        assert_eq!(user_version(&conn).unwrap(), STATE_MIGRATIONS.len() as i64);
        conn.execute("INSERT INTO preference (key, value) VALUES ('k', 'v')", [])
            .unwrap();
    }

    /// Blind spot: upgrading an existing populated `state.db` from an older schema version
    /// preserves existing rows, populates defaults on added columns, and survives reopening.
    #[test]
    fn populated_older_state_migrates_preserving_rows_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        {
            let conn = Connection::open(&path).unwrap();
            configure(&conn, Durability::Full).unwrap();
            for (index, sql) in STATE_MIGRATIONS.iter().take(3).enumerate() {
                conn.execute_batch(sql).unwrap();
                conn.pragma_update(None, "user_version", (index + 1) as i64)
                    .unwrap();
            }
            conn.execute(
                "INSERT INTO preference (key, value) VALUES ('theme', 'ayu-dark')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO source (kind, key) VALUES ('repo', 'kuxyy/pard'), ('project', 'PVT_1')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO write_queue (id, state, payload) VALUES (1, 'pending', '{\"kind\":\"test\"}')",
                [],
            )
            .unwrap();
        }

        // First open migrates through every remaining migration; second open must be idempotent.
        for _ in 0..2 {
            let storage = Storage::open(dir.path()).unwrap();
            let (ver, pref, sources, queue_row): (i64, String, i64, (String, i64, i64)) = storage
                .state
                .call(|c| {
                    let ver = user_version(c)?;
                    let pref: String = c.query_row(
                        "SELECT value FROM preference WHERE key = 'theme'",
                        [],
                        |r| r.get(0),
                    )?;
                    let sources: i64 =
                        c.query_row("SELECT count(*) FROM source", [], |r| r.get(0))?;
                    let queue_row: (String, i64, i64) = c.query_row(
                        "SELECT payload, attempts, not_before FROM write_queue WHERE id = 1",
                        [],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )?;
                    Ok((ver, pref, sources, queue_row))
                })
                .unwrap();
            assert_eq!(ver, STATE_MIGRATIONS.len() as i64);
            assert_eq!(pref, "ayu-dark");
            assert_eq!(sources, 1, "the repository stays, the Project goes");
            assert_eq!(queue_row, ("{\"kind\":\"test\"}".to_string(), 0, 0));
        }
    }

    /// The migration that adds pard projects (ADR-0013) runs over a `state.db` of the version
    /// before it, with data in it, and leaves that data alone.
    #[test]
    fn a_state_from_before_pard_projects_migrates_with_its_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let previous = STATE_MIGRATIONS.len() - 1;
        {
            let conn = Connection::open(&path).unwrap();
            configure(&conn, Durability::Full).unwrap();
            for sql in STATE_MIGRATIONS.iter().take(previous) {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", previous as i64)
                .unwrap();
            conn.execute_batch(
                "INSERT INTO preference (key, value) VALUES ('theme', 'ayu-dark');
                 INSERT INTO source (kind, key) VALUES ('repo', 'kuxyy/pard');
                 INSERT INTO draft (key, body) VALUES ('comment:I_1', 'half written');",
            )
            .unwrap();
        }

        let storage = Storage::open(dir.path()).unwrap();
        let (version, theme, repo, draft, projects): (i64, String, String, String, i64) = storage
            .state
            .call(|c| {
                c.execute_batch(
                    "INSERT INTO pard_project (id, name, icon, position, updated_at)
                         VALUES ('pp_1', 'Backend', 'Cube', 0, 1);
                     INSERT INTO pard_project_source (project_id, position, owner, repo)
                         VALUES ('pp_1', 0, 'kuxyy', 'pard');",
                )?;
                Ok((
                    user_version(c)?,
                    c.query_row("SELECT value FROM preference", [], |r| r.get(0))?,
                    c.query_row("SELECT key FROM source", [], |r| r.get(0))?,
                    c.query_row("SELECT body FROM draft", [], |r| r.get(0))?,
                    c.query_row("SELECT count(*) FROM pard_project", [], |r| r.get(0))?,
                ))
            })
            .unwrap();
        assert_eq!(version, STATE_MIGRATIONS.len() as i64);
        assert_eq!(
            (theme.as_str(), repo.as_str(), draft.as_str(), projects),
            ("ayu-dark", "kuxyy/pard", "half written", 1)
        );
    }

    /// The text left in the one slot new release drafts shared becomes a draft like the others,
    /// one per repository, and every other draft keeps its key.
    #[test]
    fn the_shared_release_draft_slot_becomes_a_draft_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let before = STATE_MIGRATIONS
            .iter()
            .position(|sql| sql.contains(":composer"))
            .unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            configure(&conn, Durability::Full).unwrap();
            for sql in STATE_MIGRATIONS.iter().take(before) {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", before as i64)
                .unwrap();
            conn.execute_batch(
                r#"
                INSERT INTO draft (key, body) VALUES
                    ('comment:composer', 'half written'),
                    ('release_draft:kuxyy/pard:composer', '{"draft_id":"composer","body":"One"}'),
                    ('release_draft:kuxyy/other:composer', '{"draft_id":"composer","body":"Two"}'),
                    ('release_draft:kuxyy/pard:RE_1', '{"draft_id":"RE_1","body":"Three"}');
                "#,
            )
            .unwrap();
        }
        let rows = || {
            let storage = Storage::open(dir.path()).unwrap();
            storage
                .state
                .call(|c| {
                    c.prepare("SELECT key, body FROM draft ORDER BY rowid")?
                        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect::<rusqlite::Result<Vec<(String, String)>>>()
                })
                .unwrap()
        };
        let seen = rows();
        let expected = [
            ("comment:composer", "half written"),
            (
                "release_draft:kuxyy/pard:draft-release-2",
                r#"{"draft_id":"draft-release-2","body":"One"}"#,
            ),
            (
                "release_draft:kuxyy/other:draft-release-3",
                r#"{"draft_id":"draft-release-3","body":"Two"}"#,
            ),
            (
                "release_draft:kuxyy/pard:RE_1",
                r#"{"draft_id":"RE_1","body":"Three"}"#,
            ),
        ]
        .map(|(key, body)| (key.to_string(), body.to_string()));
        assert_eq!(seen, expected);
        assert_eq!(rows(), seen, "opening again changes nothing");
    }

    /// The migration that removes GitHub Projects (ADR-0012) over a `state.db` the previous
    /// entries built, with every Project row in every state: the Project rows go, everything
    /// else stays, and a second open changes nothing.
    #[test]
    fn a_state_with_github_projects_migrates_keeping_what_is_not_a_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        let before = STATE_MIGRATIONS
            .iter()
            .position(|sql| sql.contains("DROP TABLE project_mapping"))
            .unwrap();
        {
            let conn = Connection::open(&path).unwrap();
            configure(&conn, Durability::Full).unwrap();
            for sql in STATE_MIGRATIONS.iter().take(before) {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", before as i64)
                .unwrap();
            for kind in [
                "set_item_option",
                "add_to_project",
                "create_project",
                "set_field_options",
                "create_field",
                "link_repository",
                "set_project_readme",
            ] {
                for state in ["pending", "sending", "rejected", "unknown"] {
                    conn.execute(
                        "INSERT INTO write_queue (state, payload) VALUES (?1, ?2)",
                        (state, format!(r#"{{"kind":"{kind}"}}"#)),
                    )
                    .unwrap();
                }
                conn.execute(
                    "INSERT INTO write_queue (state, payload, response_body)
                     VALUES ('confirmed', ?1, '{\"field_project\":\"P\"}')",
                    [format!(r#"{{"kind":"{kind}"}}"#)],
                )
                .unwrap();
            }
            conn.execute_batch(
                r#"
                INSERT INTO write_queue (state, payload) VALUES
                    ('pending', '{"kind":"set_issue_text","issue_id":"I_1","field":"title","target":"n","base":"o"}');
                INSERT INTO source (kind, key, title) VALUES
                    ('repo', 'kuxyy/pard', ''), ('project', 'PVT_1', 'Roadmap'), ('project', 'PVT_2', '');
                INSERT INTO project_mapping (project_id, status_field_id) VALUES ('PVT_1', 'F_1');
                INSERT INTO preference (key, value) VALUES
                    ('theme', 'ayu-dark'), ('autoXadd', 'kept'), ('auto_add_status:PVT_1', 'Todo'),
                    ('auto_add_watch:PVT_1', 'I_1'), ('auto_add_github_status:PVT_1', 'Todo'),
                    ('auto_add_off:PVT_1', '1');
                INSERT INTO draft (key, body) VALUES ('comment:I_1', 'half written');
                INSERT INTO theme (position, name, kind, colors) VALUES (0, 'Night', 'dark', '{}');
                INSERT INTO pard_project (id, name, icon, position, updated_at)
                    VALUES ('pp_1', 'Backend', 'Cube', 0, 1);
                "#,
            )
            .unwrap();
        }

        let counts = |storage: &Storage| {
            storage
                .state
                .call(|c| {
                    let count = |sql: &str| c.query_row(sql, [], |r| r.get::<_, i64>(0));
                    let kinds: Vec<String> = c
                        .prepare("SELECT payload FROM write_queue ORDER BY id")?
                        .query_map([], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    let preferences: Vec<String> = c
                        .prepare("SELECT key FROM preference ORDER BY key")?
                        .query_map([], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    let mapping_table =
                        count("SELECT count(*) FROM sqlite_schema WHERE name = 'project_mapping'")?;
                    Ok((
                        user_version(c)?,
                        kinds,
                        count("SELECT count(*) FROM source WHERE kind = 'project'")?,
                        count("SELECT count(*) FROM source WHERE kind = 'repo'")?,
                        mapping_table,
                        preferences,
                        count("SELECT count(*) FROM draft")?
                            + count("SELECT count(*) FROM theme")?
                            + count("SELECT count(*) FROM pard_project")?,
                    ))
                })
                .unwrap()
        };
        let mut seen = Vec::new();
        for _ in 0..2 {
            seen.push(counts(&Storage::open(dir.path()).unwrap()));
        }
        let (version, queue, projects, repos, mapping_table, preferences, kept) = &seen[0];
        assert_eq!(*version, STATE_MIGRATIONS.len() as i64);
        assert_eq!(
            queue,
            &[
                r#"{"kind":"set_issue_text","issue_id":"I_1","field":"title","target":"n","base":"o"}"#
            ],
            "only the entry that is not a Project's stays"
        );
        assert_eq!((*projects, *repos, *mapping_table), (0, 1, 0));
        assert_eq!(preferences, &["autoXadd", "theme"]);
        assert_eq!(*kept, 3, "a draft, a theme and a pard project");
        assert_eq!(seen[0], seen[1], "opening again changes nothing");
    }

    /// A user who closed pard with a new issue going into a GitHub Project, and an answer of
    /// GitHub's not yet applied, opens the new build: the engine starts, the Project's entries
    /// are gone, and the issue is still created, with what the previous build stored for it.
    #[tokio::test]
    async fn an_engine_opens_over_a_create_that_was_going_into_a_project() {
        use crate::clock::{FakeClock, Timestamp};
        use crate::github::FakeGithub;
        use crate::model::RepoRef;
        use crate::{Attention, Config, Deps, Engine};
        use std::sync::Arc;

        // Stored by the previous build: the create, its add to the Project, the status the
        // auto-add put on it, and a Project item's answer GitHub confirmed before the crash.
        const CREATE: &str = r#"{"kind":"create_issue","issue_id":"new-1","repo":{"owner":"kuxyy","name":"pard"},"title":"Crash on start","body":"Steps","sent_at":null,"lookups":0,"picks":{"status":null,"priority":null,"priority_field_id":null,"effort":null,"effort_field_id":null,"milestone":null,"labels":[]}}"#;
        const ADD: &str = r#"{"kind":"add_to_project","project_id":"P","item_id":"new-1:item","issue_id":"new-1"}"#;
        const SET: &str = r#"{"kind":"set_item_option","project_id":"P","item_id":"new-1:item","field_id":"F_Status","field_name":"Status","target":{"option_id":"O_Todo","name":"Todo"},"base":null,"picked":"auto_add"}"#;
        const ITEM: &str = r#"{"node_id":"PVTI_1","project_id":"P","content_id":"I_9","fields":{"Status":"Todo"},"updated_at":"2026-12-09T00:00:00Z"}"#;
        const CONFIRMED_EDIT: &str = r#"{"node_id":"I_1","repo":{"owner":"kuxyy","name":"pard"},"number":1,"title":"Renamed","body":"","state":"open","labels":[],"assignees":[],"updated_at":"2026-12-09T00:00:00Z","planning":{"status":null,"priority":null,"effort":null,"milestone":null}}"#;
        const EDIT: &str = r#"{"kind":"set_issue_text","issue_id":"I_1","field":"title","target":"Renamed","base":"Issue 1"}"#;

        let dir = tempfile::tempdir().unwrap();
        let before = STATE_MIGRATIONS
            .iter()
            .position(|sql| sql.contains("DROP TABLE project_mapping"))
            .unwrap();
        {
            let conn = Connection::open(dir.path().join("state.db")).unwrap();
            configure(&conn, Durability::Full).unwrap();
            for sql in STATE_MIGRATIONS.iter().take(before) {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", before as i64)
                .unwrap();
            conn.execute_batch(
                "INSERT INTO source (kind, key) VALUES ('repo', 'kuxyy/pard'), ('project', 'P');",
            )
            .unwrap();
            let mut insert = conn
                .prepare(
                    "INSERT INTO write_queue (state, payload, response_body, priority)
                     VALUES (?1, ?2, ?3, ?4)",
                )
                .unwrap();
            insert
                .execute(("pending", CREATE, None::<&str>, 0))
                .unwrap();
            insert.execute(("pending", ADD, None::<&str>, 0)).unwrap();
            insert.execute(("pending", SET, None::<&str>, 1)).unwrap();
            insert.execute(("confirmed", ADD, Some(ITEM), 0)).unwrap();
            insert
                .execute(("confirmed", EDIT, Some(CONFIRMED_EDIT), 0))
                .unwrap();
        }

        let github = Arc::new(FakeGithub::signed_in("octo"));
        github.put_repo(RepoRef::new("kuxyy", "pard"));
        let clock = Arc::new(FakeClock::at(Timestamp(1_796_774_400_000)));
        github.set_clock(clock.clone());
        let engine = Engine::open(
            Config {
                data_dir: dir.path().to_path_buf(),
            },
            Deps {
                github: github.clone(),
                clock,
            },
        )
        .unwrap();
        assert_eq!(
            engine.snapshot().unwrap().issues.len(),
            2,
            "the new issue shows while it waits, and the confirmed edit's answer was applied"
        );

        let sent = engine.advance(Attention::Focused).await;

        assert_eq!(sent.failed, []);
        let created = github.issues_titled(&RepoRef::new("kuxyy", "pard"), "Crash on start");
        assert_eq!(created.len(), 1, "created once");
        let shown = engine.snapshot().unwrap().issues;
        assert!(shown.iter().all(|i| !i.node_id.starts_with("new-")));
        assert!(shown.iter().any(|i| i.node_id == created[0].node_id));
    }

    /// A theme saved before generated themes existed stays as it was: same colors, no inputs.
    #[test]
    fn a_theme_saved_before_the_generator_migrates_without_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let before = STATE_MIGRATIONS
            .iter()
            .position(|sql| sql.contains("ADD COLUMN generator"))
            .unwrap();
        {
            let conn = Connection::open(dir.path().join("state.db")).unwrap();
            configure(&conn, Durability::Full).unwrap();
            for sql in STATE_MIGRATIONS.iter().take(before) {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", before as i64)
                .unwrap();
            conn.execute(
                "INSERT INTO theme (position, name, kind, colors)
                 VALUES (0, 'Night', 'dark', '{\"bg/app\":\"#10141C\"}')",
                [],
            )
            .unwrap();
        }

        let storage = Storage::open(dir.path()).unwrap();
        let themes = crate::local::appearance::load(&storage.state)
            .unwrap()
            .themes;
        assert_eq!(themes.len(), 1);
        assert_eq!(themes[0].name, "Night");
        assert_eq!(
            themes[0].colors.get("bg/app").map(String::as_str),
            Some("#10141C")
        );
        assert_eq!(themes[0].generator, None);
    }

    /// A view saved before views had icons and four layouts keeps its row, its order and its
    /// filters, and wears the Views drawing.
    #[test]
    fn a_view_saved_before_icons_migrates_with_its_row() {
        let dir = tempfile::tempdir().unwrap();
        let before = STATE_MIGRATIONS
            .iter()
            .position(|sql| sql.contains("CREATE TABLE saved_view_next"))
            .unwrap();
        {
            let conn = Connection::open(dir.path().join("state.db")).unwrap();
            configure(&conn, Durability::Full).unwrap();
            for sql in STATE_MIGRATIONS.iter().take(before) {
                conn.execute_batch(sql).unwrap();
            }
            conn.pragma_update(None, "user_version", before as i64)
                .unwrap();
            conn.execute_batch(
                "INSERT INTO saved_view (id, name, project_id, pinned, layout, filters, position, updated_at)
                 VALUES ('sv_1', 'Bugs', NULL, 1, 'board', '{\"text\":\"crash\"}', 3, 7);",
            )
            .unwrap();
        }

        let storage = Storage::open(dir.path()).unwrap();
        let views = crate::saved_views::list(&storage.state).unwrap();
        assert_eq!(views.len(), 1);
        assert_eq!(views[0].id, "sv_1");
        assert_eq!(views[0].icon.as_str(), "layers");
        assert!(views[0].pinned);
        assert_eq!(views[0].layout, crate::saved_views::ViewLayout::Board);
        assert_eq!(views[0].filters.text, "crash");
        let timeline = storage.state.call(|c| {
            c.execute(
                "UPDATE saved_view SET layout = 'timeline' WHERE id = 'sv_1'",
                [],
            )
            .map(|_| ())
        });
        assert!(timeline.is_ok());
    }

    #[test]
    fn state_from_a_newer_build_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.db");
        {
            let conn = Connection::open(&path).unwrap();
            conn.pragma_update(None, "user_version", 99).unwrap();
        }
        match open_state(&path) {
            Err(DbError::StateFromNewerBuild { found: 99, .. }) => {}
            Err(other) => panic!("unexpected error: {other}"),
            Ok(_) => panic!("a state.db from a newer build must be refused"),
        }
    }

    #[test]
    fn fts5_is_available_and_ignores_diacritics() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&format!(
            "CREATE VIRTUAL TABLE doc USING fts5(body, tokenize = '{FTS_TOKENIZE}');
             INSERT INTO doc (body) VALUES ('Registrar a decisão de arquitetura');
             INSERT INTO doc (body) VALUES ('Nothing to see here');"
        ))
        .unwrap();

        for query in ["decisao", "DECISÃO", "arquitetura"] {
            let hits: i64 = conn
                .query_row(
                    "SELECT count(*) FROM doc WHERE doc MATCH ?1",
                    [query],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(hits, 1, "query {query:?}");
        }
    }
}
