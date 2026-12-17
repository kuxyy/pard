//! Copies the planning of a GitHub Project onto the issues, once, when the user asks
//! (ADR-0012). GitHub Projects are not part of pard: this module reads one and writes only the
//! issues' own planning. It depends on the `Github` port, `planning`, `send/planning` and the
//! chosen sources, and on nothing else about Projects.

pub(crate) mod detect;
mod facade;
pub mod plan;
#[cfg(test)]
mod plan_tests;
mod project;
#[cfg(test)]
mod tests;

pub(crate) use facade::CopyReads;
pub use facade::{CopyError, CopyOutcome};
pub use plan::{
    Choices, FieldCounts, FieldPick, IssueChange, LeftOut, Plan, PlannedField, Reason, StatusPick,
    UsedFields, plan,
};
pub use project::{
    FieldIteration, FieldOption, PriorityLevel, ProjectField, ProjectFieldType, ProjectMapping,
    StatusMeaning,
};
