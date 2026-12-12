//! Milestone 9: GitHub Actions workflows, runs, attempt-scoped jobs, controls, bounded log tails,
//! isolated M7 bridge, and M8 run transitions.

pub mod dispatch;
pub mod log_tail;
pub mod m7_bridge;
pub mod model;
pub(crate) mod send;
pub(crate) mod storage;
pub(crate) mod sync;

#[cfg(test)]
mod tests;

pub use dispatch::{
    DispatchValidationError, parse_workflow_dispatch_yaml, resolve_and_validate_inputs,
};
pub use log_tail::{DEFAULT_LOG_TAIL_BYTES, compute_tail_range, matches_content_range};
pub use m7_bridge::{ActionsTarget, JobStepSummary, M7ActionsBridge};
pub use model::{
    ActionsCommandKind, ActionsCommandState, ActionsCommandStatus, ActionsRunDetail,
    DispatchRequest, JobStep, LogTailScope, LogTailState, LogTailUnavailableReason, ReadPhase,
    RerunMode, RunConclusion, RunStatus, RunTransition, RunTransitionKind, STUCK_RUN_THRESHOLD_MS,
    Workflow, WorkflowDispatchSchema, WorkflowInputSpec, WorkflowInputType, WorkflowJob,
    WorkflowRun, WorkflowState,
};
