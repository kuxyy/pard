//! `workflow_dispatch` YAML schema parsing, default application and input validation.

use std::collections::BTreeMap;

use super::model::{WorkflowDispatchSchema, WorkflowInputSpec, WorkflowInputType};
use crate::model::RepoRef;

/// Errors returned when validating `workflow_dispatch` inputs before queueing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DispatchValidationError {
    #[error("workflow does not support manual dispatch on ref '{0}'")]
    NotDispatchable(String),
    #[error("git ref is required")]
    MissingRef,
    #[error("required input '{0}' is missing")]
    MissingRequired(String),
    #[error("unknown input '{0}'")]
    UnknownInput(String),
    #[error("input '{name}' must be a boolean ('true' or 'false'), got '{value}'")]
    InvalidBoolean { name: String, value: String },
    #[error("input '{name}' must be a number, got '{value}'")]
    InvalidNumber { name: String, value: String },
    #[error("input '{name}' must be one of [{allowed}], got '{value}'")]
    InvalidChoice {
        name: String,
        value: String,
        allowed: String,
    },
}

/// Parses a GitHub Actions workflow YAML file to extract whether `workflow_dispatch` is present
/// and its declared `inputs`.
pub fn parse_workflow_dispatch_yaml(
    repo: RepoRef,
    workflow_id: u64,
    git_ref: String,
    yaml: &str,
) -> WorkflowDispatchSchema {
    let lines: Vec<&str> = yaml.lines().collect();
    let mut i = 0;
    let mut dispatchable = false;
    let mut inputs = Vec::new();

    while i < lines.len() {
        let raw = strip_comment(lines[i]);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        let indent = leading_spaces(raw);
        if indent == 0
            && let Some(rest) = key_value(trimmed, "on").or_else(|| key_value(trimmed, "\"on\""))
        {
            let rest = rest.trim();
            if rest == "workflow_dispatch" {
                dispatchable = true;
                break;
            }
            if rest.starts_with('[') && rest.ends_with(']') {
                let inner = &rest[1..rest.len() - 1];
                dispatchable = inner
                    .split(',')
                    .any(|item| unquote(item.trim()) == "workflow_dispatch");
                break;
            }
            // Block under `on:`
            let (found, parsed_inputs) = parse_on_block(&lines, i + 1, indent);
            dispatchable = found;
            inputs = parsed_inputs;
            break;
        }
        i += 1;
    }

    WorkflowDispatchSchema {
        repo,
        workflow_id,
        git_ref,
        dispatchable,
        inputs,
    }
}

fn parse_on_block(
    lines: &[&str],
    start: usize,
    on_indent: usize,
) -> (bool, Vec<WorkflowInputSpec>) {
    let mut i = start;
    while i < lines.len() {
        let raw = strip_comment(lines[i]);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        let indent = leading_spaces(raw);
        if indent <= on_indent {
            break;
        }
        // Sequence under `on:`: `- workflow_dispatch`
        if let Some(item) = trimmed.strip_prefix("- ") {
            if unquote(item.trim()) == "workflow_dispatch" {
                return (true, Vec::new());
            }
            i += 1;
            continue;
        }
        if key_value(trimmed, "workflow_dispatch").is_some() {
            let inputs = parse_dispatch_block(lines, i + 1, indent);
            return (true, inputs);
        }
        i += 1;
    }
    (false, Vec::new())
}

fn parse_dispatch_block(
    lines: &[&str],
    start: usize,
    dispatch_indent: usize,
) -> Vec<WorkflowInputSpec> {
    let mut i = start;
    while i < lines.len() {
        let raw = strip_comment(lines[i]);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        let indent = leading_spaces(raw);
        if indent <= dispatch_indent {
            break;
        }
        if key_value(trimmed, "inputs").is_some() {
            return parse_inputs_block(lines, i + 1, indent);
        }
        i += 1;
    }
    Vec::new()
}

fn parse_inputs_block(
    lines: &[&str],
    start: usize,
    inputs_indent: usize,
) -> Vec<WorkflowInputSpec> {
    let mut specs = Vec::new();
    let mut i = start;
    let mut input_indent: Option<usize> = None;

    while i < lines.len() {
        let raw = strip_comment(lines[i]);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        let indent = leading_spaces(raw);
        if indent <= inputs_indent {
            break;
        }
        let expected_indent = *input_indent.get_or_insert(indent);
        if indent == expected_indent
            && let Some((name, _)) = split_key(trimmed)
        {
            let (spec, next_i) = parse_one_input(lines, i + 1, indent, unquote(name));
            specs.push(spec);
            i = next_i;
            continue;
        }
        i += 1;
    }
    specs
}

fn parse_one_input(
    lines: &[&str],
    start: usize,
    name_indent: usize,
    name: String,
) -> (WorkflowInputSpec, usize) {
    let mut description = None;
    let mut required = false;
    let mut default = None;
    let mut type_name = String::from("string");
    let mut options = Vec::new();

    let mut i = start;
    while i < lines.len() {
        let raw = strip_comment(lines[i]);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        let indent = leading_spaces(raw);
        if indent <= name_indent {
            break;
        }
        if let Some((key, val)) = split_key(trimmed) {
            let val = val.trim();
            match key {
                "description" => {
                    if !val.is_empty() {
                        description = Some(unquote(val));
                    }
                }
                "required" => {
                    required = val.eq_ignore_ascii_case("true");
                }
                "default" => {
                    if !val.is_empty() {
                        default = Some(unquote(val));
                    }
                }
                "type" => {
                    if !val.is_empty() {
                        type_name = unquote(val).to_ascii_lowercase();
                    }
                }
                "options" => {
                    if val.starts_with('[') && val.ends_with(']') {
                        let inner = &val[1..val.len() - 1];
                        options = inner
                            .split(',')
                            .map(|item| unquote(item.trim()))
                            .filter(|s| !s.is_empty())
                            .collect();
                    } else {
                        let (parsed_opts, next_i) = parse_options_list(lines, i + 1, indent);
                        options = parsed_opts;
                        i = next_i;
                        continue;
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }

    let input_type = match type_name.as_str() {
        "boolean" => WorkflowInputType::Boolean,
        "number" => WorkflowInputType::Number,
        "environment" => WorkflowInputType::Environment,
        "choice" => WorkflowInputType::Choice { options },
        _ => WorkflowInputType::String,
    };

    (
        WorkflowInputSpec {
            name,
            description,
            required,
            default,
            input_type,
        },
        i,
    )
}

fn parse_options_list(lines: &[&str], start: usize, options_indent: usize) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    let mut i = start;
    while i < lines.len() {
        let raw = strip_comment(lines[i]);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        let indent = leading_spaces(raw);
        if indent <= options_indent {
            break;
        }
        if let Some(item) = trimmed.strip_prefix("- ") {
            let value = unquote(item.trim());
            if !value.is_empty() {
                out.push(value);
            }
        } else {
            break;
        }
        i += 1;
    }
    (out, i)
}

/// Applies defaults from `schema` and validates all required fields, types, and choices.
/// Returns the normalized input map to send to GitHub.
pub fn resolve_and_validate_inputs(
    schema: &WorkflowDispatchSchema,
    git_ref: &str,
    provided: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, DispatchValidationError> {
    if git_ref.trim().is_empty() {
        return Err(DispatchValidationError::MissingRef);
    }
    if !schema.dispatchable {
        return Err(DispatchValidationError::NotDispatchable(
            git_ref.to_string(),
        ));
    }

    // Reject inputs not declared in the schema (when schema declares inputs or even when empty).
    for key in provided.keys() {
        if !schema.inputs.iter().any(|spec| spec.name == *key) {
            return Err(DispatchValidationError::UnknownInput(key.clone()));
        }
    }

    let mut resolved = BTreeMap::new();
    for spec in &schema.inputs {
        let raw_value = provided
            .get(&spec.name)
            .filter(|v| !v.is_empty())
            .cloned()
            .or_else(|| spec.default.clone());

        let Some(value) = raw_value else {
            if spec.required {
                return Err(DispatchValidationError::MissingRequired(spec.name.clone()));
            }
            continue;
        };

        let normalized = validate_one_input(spec, &value)?;
        resolved.insert(spec.name.clone(), normalized);
    }

    Ok(resolved)
}

fn validate_one_input(
    spec: &WorkflowInputSpec,
    value: &str,
) -> Result<String, DispatchValidationError> {
    match &spec.input_type {
        WorkflowInputType::String | WorkflowInputType::Environment => Ok(value.to_string()),
        WorkflowInputType::Boolean => match value.trim().to_ascii_lowercase().as_str() {
            "true" => Ok("true".to_string()),
            "false" => Ok("false".to_string()),
            _ => Err(DispatchValidationError::InvalidBoolean {
                name: spec.name.clone(),
                value: value.to_string(),
            }),
        },
        WorkflowInputType::Number => {
            if value.trim().parse::<f64>().is_ok_and(f64::is_finite) {
                Ok(value.trim().to_string())
            } else {
                Err(DispatchValidationError::InvalidNumber {
                    name: spec.name.clone(),
                    value: value.to_string(),
                })
            }
        }
        WorkflowInputType::Choice { options } => {
            if options.iter().any(|opt| opt == value) {
                Ok(value.to_string())
            } else {
                Err(DispatchValidationError::InvalidChoice {
                    name: spec.name.clone(),
                    value: value.to_string(),
                    allowed: options.join(", "),
                })
            }
        }
    }
}

fn leading_spaces(line: &str) -> usize {
    line.bytes().take_while(|&b| b == b' ').count()
}

fn strip_comment(line: &str) -> &str {
    let mut in_single = false;
    let mut in_double = false;
    for (idx, ch) in line.char_indices() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '#' if !in_single && !in_double => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn split_key(trimmed: &str) -> Option<(&str, &str)> {
    let colon = trimmed.find(':')?;
    let key = trimmed[..colon].trim();
    if key.is_empty() {
        return None;
    }
    let val = &trimmed[colon + 1..];
    Some((key, val))
}

fn key_value<'a>(trimmed: &'a str, expected: &str) -> Option<&'a str> {
    let (key, val) = split_key(trimmed)?;
    (key == expected).then_some(val)
}

fn unquote(text: &str) -> String {
    let text = text.trim();
    if text.len() >= 2
        && ((text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\'')))
    {
        return text[1..text.len() - 1].to_string();
    }
    text.to_string()
}
