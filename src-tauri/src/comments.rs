//! The comment box's commands (milestone 3): the viewer, the draft, and post, edit and delete.
//! Like `set_issue_field`, a write never waits on GitHub: the UI hears `changed` for the comment
//! at once and the Sender sends it in the background (ADR-0005).

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, State};

use crate::{App, emit_changed};

/// Where a comment written in pard stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "state")]
pub enum CommentWriteView {
    /// Not answered by GitHub yet.
    Pending,
    /// GitHub could not be reached, or a post whose answer was lost was not found there: it is
    /// sent again later.
    Retrying { error: String },
    /// A post was sent and its answer never came: pard is looking for it on GitHub before
    /// sending it again.
    Unconfirmed,
    /// GitHub refused it. A refused post leaves the list (its text is back in the box); a
    /// refused edit or delete shows GitHub's comment again.
    Rejected { reason: String },
}

impl CommentWriteView {
    pub(crate) fn from_engine(write: engine::model::CommentWrite) -> Self {
        use engine::model::CommentWrite;
        match write {
            CommentWrite::Pending => CommentWriteView::Pending,
            CommentWrite::Retrying { error } => CommentWriteView::Retrying { error },
            CommentWrite::Unconfirmed => CommentWriteView::Unconfirmed,
            CommentWrite::Rejected { reason } => CommentWriteView::Rejected { reason },
        }
    }
}

/// The signed-in user's login: asked of GitHub once, then kept. The UI marks the viewer's own
/// comments with it.
#[tauri::command]
pub(crate) async fn viewer(state: State<'_, App>) -> Result<String, String> {
    state.engine.viewer().await.map_err(|e| e.to_string())
}

/// The text left in an issue's comment box (`issue_id` is its `node_id`); empty when none.
#[tauri::command]
pub(crate) async fn comment_draft(
    state: State<'_, App>,
    issue_id: String,
) -> Result<String, String> {
    state
        .engine
        .comment_draft(&issue_id)
        .map_err(|e| e.to_string())
}

/// Keeps the text of an issue's comment box, so it survives closing the detail and restarting.
#[tauri::command]
pub(crate) async fn set_comment_draft(
    state: State<'_, App>,
    issue_id: String,
    body: String,
) -> Result<(), String> {
    state
        .engine
        .set_comment_draft(&issue_id, body)
        .map_err(|e| e.to_string())
}

/// Posts a comment on an issue. `local_id` (`pending:…`) is the id the UI gave the comment it
/// already shows; GitHub's answer replaces it. Clears the issue's draft.
#[tauri::command]
pub(crate) async fn post_comment(
    app: AppHandle,
    state: State<'_, App>,
    issue_id: String,
    local_id: String,
    body: String,
) -> Result<(), String> {
    // The post shows the viewer as its author: learned from GitHub the first time only.
    state.engine.viewer().await.map_err(|e| e.to_string())?;
    execute(
        &app,
        &state,
        engine::Action::PostComment {
            issue_id,
            local_id,
            body,
        },
    )
    .map(|_| ())
}

/// Replaces the body of one of the viewer's comments. Answers whether a change was queued:
/// `false` when the comment already shows that text.
#[tauri::command]
pub(crate) async fn edit_comment(
    app: AppHandle,
    state: State<'_, App>,
    comment_id: String,
    body: String,
) -> Result<bool, String> {
    execute(
        &app,
        &state,
        engine::Action::EditComment { comment_id, body },
    )
}

/// Deletes one of the viewer's comments. Answers whether a change was queued.
#[tauri::command]
pub(crate) async fn delete_comment(
    app: AppHandle,
    state: State<'_, App>,
    comment_id: String,
) -> Result<bool, String> {
    execute(&app, &state, engine::Action::DeleteComment { comment_id })
}

fn execute(app: &AppHandle, state: &App, action: engine::Action) -> Result<bool, String> {
    let changed = state.engine.execute(action).map_err(|e| e.to_string())?;
    if changed.is_empty() {
        return Ok(false);
    }
    emit_changed(app, &changed);
    // The Sender runs in `advance`.
    state.wake.notify_one();
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comment_write_reaches_the_ui_tagged_by_state() {
        use engine::model::CommentWrite;
        let cases = [
            (
                CommentWrite::Pending,
                serde_json::json!({"state": "Pending"}),
            ),
            (
                CommentWrite::Unconfirmed,
                serde_json::json!({"state": "Unconfirmed"}),
            ),
            (
                CommentWrite::Retrying {
                    error: "offline".into(),
                },
                serde_json::json!({"state": "Retrying", "error": "offline"}),
            ),
            (
                CommentWrite::Rejected {
                    reason: "locked".into(),
                },
                serde_json::json!({"state": "Rejected", "reason": "locked"}),
            ),
        ];
        for (write, json) in cases {
            let view = CommentWriteView::from_engine(write);
            assert_eq!(serde_json::to_value(&view).unwrap(), json);
        }
    }
}
