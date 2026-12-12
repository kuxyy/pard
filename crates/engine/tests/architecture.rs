//! Architecture rule 1: dependencies point inward. The engine never depends on Tauri,
//! directly or through another crate.

use std::collections::{HashMap, HashSet};
use std::process::Command;

use serde_json::Value;

const FORBIDDEN_ENGINE_PREFIXES: &[&str] = &["tauri"];
const FORBIDDEN_APP_DIRECT_DEPS: &[&str] = &["rusqlite", "reqwest"];

fn workspace_metadata() -> Value {
    let output = match Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--manifest-path"])
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml"))
        .output()
    {
        Ok(output) => output,
        Err(err) => panic!("cargo metadata failed to start: {err}"),
    };
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    match serde_json::from_slice(&output.stdout) {
        Ok(value) => value,
        Err(err) => panic!("cargo metadata is not valid JSON: {err}"),
    }
}

#[test]
fn engine_does_not_depend_on_tauri() {
    let metadata = workspace_metadata();

    let names: HashMap<&str, &str> = metadata["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .map(|p| (p["id"].as_str().unwrap(), p["name"].as_str().unwrap()))
        .collect();
    let edges: HashMap<&str, Vec<&str>> = metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes")
        .iter()
        .map(|n| {
            let deps = n["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .map(|d| d.as_str().unwrap())
                .collect();
            (n["id"].as_str().unwrap(), deps)
        })
        .collect();

    let engine_id = names
        .iter()
        .find(|(_, name)| **name == "engine")
        .map(|(id, _)| *id)
        .expect("the engine package is in the metadata");

    let mut seen = HashSet::new();
    let mut stack = vec![engine_id];
    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        let name = names[id];
        assert!(
            !FORBIDDEN_ENGINE_PREFIXES
                .iter()
                .any(|p| name.starts_with(p)),
            "the engine depends on `{name}`: keep Tauri in src-tauri, behind the facade (architecture rule 1)"
        );
        stack.extend(edges.get(id).into_iter().flatten());
    }
}

#[test]
fn app_does_not_depend_directly_on_sqlite_or_http() {
    let metadata = workspace_metadata();
    let app = metadata["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .find(|p| p["name"].as_str() == Some("pard"))
        .expect("the pard (src-tauri) package is in the metadata");

    let direct_deps: Vec<&str> = app["dependencies"]
        .as_array()
        .expect("pard dependencies")
        .iter()
        .filter_map(|d| d["name"].as_str())
        .collect();

    for forbidden in FORBIDDEN_APP_DIRECT_DEPS {
        assert!(
            !direct_deps.contains(forbidden),
            "src-tauri (`pard`) depends directly on `{forbidden}`: keep SQLite and GitHub HTTP behind the engine facade (docs/architecture.md › Parts)"
        );
    }
}
