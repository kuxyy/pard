//! What a row's context menu asks of the system: a page of github.com in the browser, and text
//! on the clipboard.

use tauri::AppHandle;
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;

/// Opens an issue's or pull request's page on github.com in the browser. Only such a page:
/// anything else is refused.
#[tauri::command]
pub(crate) fn open_on_github(app: AppHandle, url: String) -> Result<(), String> {
    if !is_issue_page(&url) {
        return Err(format!(
            "{url} is not an issue or pull request page on github.com"
        ));
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

/// Puts `text` on the clipboard.
#[tauri::command]
pub(crate) fn copy_text(app: AppHandle, text: String) -> Result<(), String> {
    app.clipboard().write_text(text).map_err(|e| e.to_string())
}

/// `https://github.com/<owner>/<repository>/(issues|pull)/<number>` and nothing else.
fn is_issue_page(url: &str) -> bool {
    let Some(path) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    let name = |part: &str| {
        !matches!(part, "" | "." | "..")
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match path.split('/').collect::<Vec<_>>()[..] {
        [owner, repo, "issues" | "pull", number] => {
            name(owner)
                && name(repo)
                && !number.is_empty()
                && number.chars().all(|c| c.is_ascii_digit())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::is_issue_page;

    #[test]
    fn only_an_issue_or_pull_request_page_on_github_opens() {
        assert!(is_issue_page("https://github.com/kuxyy/pard/issues/12"));
        assert!(is_issue_page("https://github.com/acme-co/web.app/pull/3"));
        for other in [
            "https://github.com/kuxyy/pard",
            "https://github.com/kuxyy/pard/issues/x",
            "https://github.com/kuxyy/pard/issues/1/../../..",
            "https://github.com/kuxyy/../issues/1",
            "https://github.com/kuxyy/pard/issues/1?x=1",
            "http://github.com/kuxyy/pard/issues/1",
            "https://github.com.evil.io/kuxyy/pard/issues/1",
            "file:///etc/passwd",
        ] {
            assert!(!is_issue_page(other), "{other}");
        }
    }
}
