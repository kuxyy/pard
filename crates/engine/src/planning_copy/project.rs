//! How the copy sees a GitHub Project (ADR-0012): its own fields, their options and iterations,
//! and what detection makes of them. Nothing outside the copy knows a Project exists.

/// The type of a Project's own field. Fields that belong to the issue (title, assignees,
/// labels, repository and so on) are left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectFieldType {
    SingleSelect,
    Iteration,
    Text,
    Number,
    Date,
}

/// An option of a single-select field.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct FieldOption {
    pub id: String,
    pub name: String,
}

/// An iteration of an iteration field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldIteration {
    pub id: String,
    pub title: String,
    /// `YYYY-MM-DD`.
    pub start_date: String,
    /// In days.
    pub duration: u32,
}

/// A Project's own field. Options and iterations keep the Project's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectField {
    /// GraphQL `node_id`.
    pub id: String,
    pub name: String,
    pub data_type: ProjectFieldType,
    pub options: Vec<FieldOption>,
    pub iterations: Vec<FieldIteration>,
}

/// What a status option means to pard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusMeaning {
    Backlog,
    Todo,
    InProgress,
    Done,
    Canceled,
}

/// What a priority option means to pard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriorityLevel {
    Urgent,
    High,
    Medium,
    Low,
}

/// Which of a Project's fields play status, priority, milestone and estimate; `None` when the
/// Project has no such field.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectMapping {
    pub status_field_id: Option<String>,
    pub priority_field_id: Option<String>,
    pub milestone_field_id: Option<String>,
    pub estimate_field_id: Option<String>,
}
