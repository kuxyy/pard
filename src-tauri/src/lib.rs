//! The app: exposes the engine as typed IPC commands and events (architecture rule 4), keeps the
//! token in the OS keychain and drives the engine's time with the `advance` loop.
//! No business rules and no SQL here; those live in the engine.

mod keychain;
mod sync_loop;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use engine::clock::{Clock, SystemClock};
use engine::github::real::RealGithub;
use engine::github::real::auth::{DeviceCode, Grant, SignIn, Token};
use engine::model::RepoRef;
use engine::{Advanced, Attention, Engine, InitialPhase, InitialRead, Sources};
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;
use tauri_specta::Event;
use tokio::sync::{Mutex, Notify};

use sync_loop::Next;

/// What the window shows before any data exists.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AppInfo {
    pub name: String,
    pub header: String,
    pub version: String,
}

/// Example command: proves the typed IPC end to end.
#[tauri::command]
fn app_info() -> AppInfo {
    AppInfo {
        name: "pard".to_string(),
        header: "less noise. more progress.".to_string(),
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// What the user sees while signing in: the code is already in the clipboard and the page is
/// open in the browser (PRD › Sign-in).
#[derive(Debug, Clone, Serialize, Type)]
pub struct DeviceCodeView {
    pub user_code: String,
    pub verification_uri: String,
    /// False when the clipboard refused; the code is shown anyway.
    pub copied: bool,
}

/// Repositories as `owner/name`, Projects by `node_id`.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SourcesView {
    pub repos: Vec<String>,
    pub projects: Vec<String>,
}

/// A repository the user can sync, as `owner/name`.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AvailableRepoView {
    pub full_name: String,
    pub private: bool,
    pub archived: bool,
}

/// A Project the user can sync.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AvailableProjectView {
    pub id: String,
    pub title: String,
    pub owner: String,
    pub closed: bool,
}

/// Everything the sources picker offers. Nothing is chosen by default.
#[derive(Debug, Clone, Serialize, Type)]
pub struct AvailableView {
    pub repos: Vec<AvailableRepoView>,
    pub projects: Vec<AvailableProjectView>,
}

/// Sent when the user signs in or out, or when signing in fails.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct AuthChanged {
    pub signed_in: bool,
    /// Why signing in stopped, for the user.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, Type)]
pub enum Entity {
    Issues,
    ProjectItems,
    Links,
}

/// `changed { entity, ids }` (architecture rule 5): the UI fetches the ids that changed.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct Changed {
    pub entity: Entity,
    pub ids: Vec<String>,
}

/// After each `advance` that read something or failed: for the sync status in Settings.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct SyncStatus {
    pub rest_requests: u32,
    pub graphql_points: u32,
    /// For people: `issues of kuxyy/pard: …`.
    pub failures: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
pub enum InitialPhaseView {
    /// Never fully read and not being read now (not due yet, or its last try failed).
    Waiting,
    Reading,
    Done,
}

/// The first full read of one scope: `issues of kuxyy/pard`, `items of Project …`, `links of …`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct InitialReadView {
    pub what: String,
    pub phase: InitialPhaseView,
    /// Read so far in this run.
    pub pages: u32,
    /// `null` until GitHub says (issues: from the first page) or the last page arrives.
    pub pages_total: Option<u32>,
    pub items: u32,
}

/// While some source was never fully read: every scope's initial read, in the order of the
/// sources. Sent at the start of an `advance`, after each page and when a read ends; once every
/// scope is done, no more are sent.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Event)]
pub struct InitialReadProgress {
    pub reads: Vec<InitialReadView>,
}

impl InitialReadProgress {
    fn from_engine(reads: &[InitialRead]) -> Self {
        InitialReadProgress {
            reads: reads
                .iter()
                .map(|r| InitialReadView {
                    what: r.what.clone(),
                    phase: match r.phase {
                        InitialPhase::Waiting => InitialPhaseView::Waiting,
                        InitialPhase::Reading => InitialPhaseView::Reading,
                        InitialPhase::Done => InitialPhaseView::Done,
                    },
                    pages: r.pages,
                    pages_total: r.pages_total,
                    items: r.items,
                })
                .collect(),
        }
    }
}

/// Everything the commands and the loop share.
pub struct App {
    engine: Engine,
    github: Arc<RealGithub>,
    sign_in: SignIn,
    clock: SystemClock,
    token: Mutex<Option<Token>>,
    focused: AtomicBool,
    /// Wakes the loop early: a focus change, a sign-in, new sources.
    wake: Notify,
}

impl App {
    fn attention(&self) -> Attention {
        if self.focused.load(Ordering::Relaxed) {
            Attention::Focused
        } else {
            Attention::Background
        }
    }

    async fn signed_in(&self) -> bool {
        self.token.lock().await.is_some()
    }

    /// Keeps a new token: keychain first, so a crash cannot lose it.
    async fn accept(&self, token: Token) -> Result<(), String> {
        keychain::save(&token).map_err(|e| e.to_string())?;
        self.github.set_token(token.access_token.clone());
        *self.token.lock().await = Some(token);
        self.wake.notify_one();
        Ok(())
    }

    async fn forget(&self) -> Result<(), String> {
        *self.token.lock().await = None;
        self.github.set_token(String::new());
        keychain::delete().map_err(|e| e.to_string())
    }

    /// Trades the refresh token for a new pair. False when that is not possible.
    async fn refresh(&self) -> bool {
        let refresh_token = match self.token.lock().await.as_ref() {
            Some(Token {
                refresh_token: Some(r),
                ..
            }) => r.clone(),
            _ => return false,
        };
        match self.sign_in.refresh(&refresh_token, self.clock.now()).await {
            Ok(Grant::Granted(token)) => self.accept(token).await.is_ok(),
            _ => false,
        }
    }

    async fn refresh_if_due(&self) {
        let due = self
            .token
            .lock()
            .await
            .as_ref()
            .is_some_and(|t| t.should_refresh(self.clock.now()));
        if due {
            self.refresh().await;
        }
    }
}

#[tauri::command]
async fn auth_state(state: State<'_, App>) -> Result<bool, String> {
    Ok(state.signed_in().await)
}

/// Starts the device flow: copies the code, opens the browser and waits for the approval in
/// the background. `AuthChanged` says how it ended.
#[tauri::command]
async fn sign_in(app: AppHandle, state: State<'_, App>) -> Result<DeviceCodeView, String> {
    let code = state
        .sign_in
        .start(state.clock.now())
        .await
        .map_err(|e| e.to_string())?;
    let copied = app.clipboard().write_text(code.user_code.clone()).is_ok();
    // If the browser does not open, the page is shown for the user to open.
    let _opened = app
        .opener()
        .open_url(code.verification_uri.clone(), None::<&str>);
    let view = DeviceCodeView {
        user_code: code.user_code.clone(),
        verification_uri: code.verification_uri.clone(),
        copied,
    };
    tauri::async_runtime::spawn(wait_for_approval(app.clone(), code));
    Ok(view)
}

async fn wait_for_approval(app: AppHandle, code: DeviceCode) {
    let state = app.state::<App>();
    let mut interval = code.interval_ms;
    let problem = loop {
        tokio::time::sleep(Duration::from_millis(interval.unsigned_abs())).await;
        if state.clock.now() >= code.expires_at {
            break Some("The code expired. Start again.".to_string());
        }
        match state
            .sign_in
            .poll(&code.device_code, state.clock.now())
            .await
        {
            Ok(Grant::Pending) => {}
            Ok(Grant::SlowDown { interval_ms }) => interval = interval_ms,
            Ok(Grant::Granted(token)) => break state.accept(token).await.err(),
            Ok(Grant::Expired) => break Some("The code expired. Start again.".to_string()),
            Ok(Grant::Denied) => break Some("Access was denied on GitHub.".to_string()),
            Err(e) => break Some(e.to_string()),
        }
    };
    let signed_in = state.signed_in().await;
    let _sent = AuthChanged { signed_in, problem }.emit(&app);
}

#[tauri::command]
async fn sign_out(app: AppHandle, state: State<'_, App>) -> Result<(), String> {
    state.forget().await?;
    let _sent = AuthChanged {
        signed_in: false,
        problem: None,
    }
    .emit(&app);
    Ok(())
}

#[tauri::command]
async fn sources(state: State<'_, App>) -> Result<SourcesView, String> {
    let sources = state.engine.sources().map_err(|e| e.to_string())?;
    Ok(SourcesView {
        repos: sources.repos.iter().map(RepoRef::full_name).collect(),
        projects: sources.projects,
    })
}

/// Asks GitHub what the user can sync: repositories most recently pushed first, then Projects.
#[tauri::command]
async fn available_sources(state: State<'_, App>) -> Result<AvailableView, String> {
    let available = state.engine.available().await.map_err(|e| e.to_string())?;
    Ok(AvailableView {
        repos: available
            .repos
            .into_iter()
            .map(|r| AvailableRepoView {
                full_name: r.repo.full_name(),
                private: r.private,
                archived: r.archived,
            })
            .collect(),
        projects: available
            .projects
            .into_iter()
            .map(|p| AvailableProjectView {
                id: p.id,
                title: p.title,
                owner: p.owner,
                closed: p.closed,
            })
            .collect(),
    })
}

#[tauri::command]
async fn set_sources(state: State<'_, App>, sources: SourcesView) -> Result<(), String> {
    let mut repos = Vec::new();
    for full_name in &sources.repos {
        let (owner, name) = full_name
            .split_once('/')
            .ok_or_else(|| format!("{full_name} is not owner/name"))?;
        repos.push(RepoRef::new(owner.trim(), name.trim()));
    }
    state
        .engine
        .set_sources(Sources {
            repos,
            projects: sources.projects,
        })
        .await
        .map_err(|e| e.to_string())?;
    state.wake.notify_one();
    Ok(())
}

fn report(app: &AppHandle, advanced: &Advanced) {
    let changed = [
        (Entity::Issues, &advanced.changed.issues),
        (Entity::ProjectItems, &advanced.changed.project_items),
        (Entity::Links, &advanced.changed.links),
    ];
    for (entity, ids) in changed {
        if !ids.is_empty() {
            let _sent = Changed {
                entity,
                ids: ids.clone(),
            }
            .emit(app);
        }
    }
    let did_something =
        advanced.spent != engine::github::Usage::NONE || !advanced.failed.is_empty();
    if did_something {
        let _sent = SyncStatus {
            rest_requests: advanced.spent.rest_requests,
            graphql_points: advanced.spent.graphql_points,
            failures: advanced
                .failed
                .iter()
                .map(|f| {
                    let why = match &f.cause {
                        engine::FailureCause::Github(e) => e.to_string(),
                        engine::FailureCause::Storage(e) => e.clone(),
                    };
                    format!("{}: {why}", f.what)
                })
                .collect(),
        }
        .emit(app);
    }
}

/// The `advance` loop. Sleeps while signed out; otherwise advances, reports and sleeps until
/// `next_wake` or until something wakes it.
async fn run_loop(app: AppHandle) {
    let state = app.state::<App>();
    let progress_app = app.clone();
    state
        .engine
        .on_initial_read(Arc::new(move |reads: &[InitialRead]| {
            let _sent = InitialReadProgress::from_engine(reads).emit(&progress_app);
        }))
        .await;
    let mut just_refreshed = false;
    loop {
        if !state.signed_in().await {
            state.wake.notified().await;
            continue;
        }
        state.refresh_if_due().await;
        let advanced = state.engine.advance(state.attention()).await;
        report(&app, &advanced);
        match sync_loop::after_advance(&advanced, state.clock.now(), just_refreshed) {
            Next::Sleep { ms } => {
                just_refreshed = false;
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_millis(ms.unsigned_abs())) => {}
                    () = state.wake.notified() => {}
                }
            }
            Next::Refresh => just_refreshed = state.refresh().await,
            Next::SignOut => {
                just_refreshed = false;
                let problem = state.forget().await.err();
                let _sent = AuthChanged {
                    signed_in: false,
                    problem: Some(problem.unwrap_or_else(|| {
                        "GitHub refused the sign-in. Sign in again.".to_string()
                    })),
                }
                .emit(&app);
            }
        }
    }
}

/// Every command and event the UI may use. The TypeScript bindings are generated from this.
pub fn ipc() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::<tauri::Wry>::new()
        .commands(tauri_specta::collect_commands![
            app_info,
            auth_state,
            sign_in,
            sign_out,
            sources,
            set_sources,
            available_sources
        ])
        .events(tauri_specta::collect_events![
            AuthChanged,
            Changed,
            SyncStatus,
            InitialReadProgress
        ])
}

/// Where the generated bindings live, relative to this crate.
pub const BINDINGS_PATH: &str = "../ui/src/ipc/bindings.ts";

/// Writes the TypeScript bindings. CI runs this and fails if the committed file differs.
pub fn export_bindings(path: &std::path::Path) -> Result<(), String> {
    ipc()
        .export(specta_typescript::Typescript::default(), path)
        .map_err(|e| e.to_string())
}

pub fn run() -> Result<(), tauri::Error> {
    let ipc = ipc();
    tauri::Builder::default()
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(ipc.invoke_handler())
        .on_window_event(|window, event| {
            if let WindowEvent::Focused(focused) = event {
                let state = window.state::<App>();
                state.focused.store(*focused, Ordering::Relaxed);
                // Focusing makes stale sources due at once (ADR-0004 point 2).
                if *focused {
                    state.wake.notify_one();
                }
            }
        })
        .setup(move |app| {
            ipc.mount_events(app)?;
            let token = keychain::load()?;
            let github = Arc::new(RealGithub::new(
                token
                    .as_ref()
                    .map(|t| t.access_token.clone())
                    .unwrap_or_default(),
            ));
            let data_dir = app.path().app_data_dir()?.join("default");
            let deps = engine::Deps {
                github: github.clone(),
                clock: Arc::new(SystemClock),
            };
            let engine = Engine::open(engine::Config { data_dir }, deps)?;
            app.manage(App {
                engine,
                github,
                sign_in: SignIn::new(),
                clock: SystemClock,
                token: Mutex::new(token),
                focused: AtomicBool::new(true),
                wake: Notify::new(),
            });
            tauri::async_runtime::spawn(run_loop(app.handle().clone()));
            Ok(())
        })
        .run(tauri::generate_context!())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Regenerates the bindings. CI then runs `git diff --exit-code ui/src/ipc`.
    #[test]
    fn export_typescript_bindings() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(BINDINGS_PATH);
        export_bindings(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("appInfo"),
            "the example command is in the bindings"
        );
        for name in [
            "signIn",
            "setSources",
            "availableSources",
            "authChanged",
            "changed",
            "syncStatus",
            "initialReadProgress",
        ] {
            assert!(text.contains(name), "{name} is in the bindings");
        }
    }

    #[test]
    fn the_initial_read_reaches_the_ui_as_is() {
        let progress = InitialReadProgress::from_engine(&[
            InitialRead {
                what: "issues of kuxyy/pard".into(),
                phase: InitialPhase::Reading,
                pages: 2,
                pages_total: Some(5),
                items: 200,
            },
            InitialRead {
                what: "links of kuxyy/pard".into(),
                phase: InitialPhase::Waiting,
                pages: 0,
                pages_total: None,
                items: 0,
            },
        ]);
        assert_eq!(
            progress.reads,
            [
                InitialReadView {
                    what: "issues of kuxyy/pard".into(),
                    phase: InitialPhaseView::Reading,
                    pages: 2,
                    pages_total: Some(5),
                    items: 200,
                },
                InitialReadView {
                    what: "links of kuxyy/pard".into(),
                    phase: InitialPhaseView::Waiting,
                    pages: 0,
                    pages_total: None,
                    items: 0,
                },
            ]
        );
    }
}
