//! Architecture rule 2: GitHub sits behind the `Github` trait. Only the real adapter
//! (`src/github/real.rs` or `src/github/real/`) may use the HTTP client.

use std::path::{Path, PathBuf};

const HTTP_CLIENTS: &[&str] = &["reqwest"];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

fn is_real_adapter(relative: &Path) -> bool {
    let parts: Vec<_> = relative.iter().map(|p| p.to_string_lossy()).collect();
    matches!(parts.as_slice(), [github, real] if github == "github" && real == "real.rs")
        || matches!(parts.as_slice(), [github, real, ..] if github == "github" && real == "real")
}

#[test]
fn only_the_real_adapter_uses_the_http_client() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files).unwrap();
    assert!(!files.is_empty(), "no source files found under {src:?}");

    let offenders: Vec<String> = files
        .iter()
        .filter(|f| !is_real_adapter(f.strip_prefix(&src).unwrap()))
        .filter(|f| {
            let text = std::fs::read_to_string(f).unwrap();
            HTTP_CLIENTS.iter().any(|client| text.contains(client))
        })
        .map(|f| f.strip_prefix(&src).unwrap().display().to_string())
        .collect();

    assert!(
        offenders.is_empty(),
        "these files use an HTTP client outside github::real: {offenders:?}. \
         Call GitHub through the `Github` trait instead (architecture rule 2)."
    );
}
