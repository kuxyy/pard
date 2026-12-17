//! What the planning copy reads from a GitHub Project (ADR-0012): the Projects the account can
//! read, and one Project's fields and items with their values, page by page. GitHub Projects are
//! not part of pard, so these types stand alone: they share nothing with the Project Readers.

use crate::model::RepoRef;
use crate::planning_copy::ProjectField;

/// Items per page of a Project read, the most GitHub accepts.
pub const COPY_ITEMS_PER_PAGE: usize = 100;

/// What one page of [`COPY_ITEMS_PER_PAGE`] items costs: about 103 requests (the Project, its
/// fields, its items and each item's field values), which GitHub rounds to 1 point. Counted by
/// GitHub's published formula; the 201 requests of a links page measured 2 points
/// (api-proof.md › Issue #31 Proof C), so this one is not measured on its own.
pub const COPY_PAGE_POINTS: u32 = 1;

/// A Project the signed-in user can read: their own or one of their organizations'.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyableProject {
    pub id: String,
    pub title: String,
    /// The user's or the organization's login.
    pub owner: String,
    pub url: String,
    pub closed: bool,
}

/// The answer to "which Projects can I copy from".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyableProjects {
    Found(Vec<CopyableProject>),
    /// The token has neither `project` nor `read:project`.
    NeedsPermission,
}

/// One page of a Project read.
#[derive(Debug, Clone, PartialEq)]
pub enum CopyAnswer {
    Page(CopyPage),
    /// The token has neither `project` nor `read:project`.
    NeedsPermission,
}

/// What an item is. Only an issue can be copied onto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CopyItemKind {
    Issue {
        node_id: String,
        repo: RepoRef,
        number: u64,
    },
    PullRequest,
    Draft,
}

/// An item's value for one of the Project's own fields.
#[derive(Debug, Clone, PartialEq)]
pub enum CopyValue {
    /// A single-select field: the option's id.
    Option(String),
    /// An iteration field: the iteration's title.
    Iteration(String),
    Number(f64),
}

/// One item of a Project with the values of its single-select, iteration and number fields.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyItem {
    pub kind: CopyItemKind,
    /// `ProjectV2Item.isArchived`.
    pub archived: bool,
    /// Field id to value; a field the item has no value for is absent.
    pub values: Vec<(String, CopyValue)>,
}

/// One page of items. The first page also names the Project and its fields.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyPage {
    pub head: Option<CopyHead>,
    pub items: Vec<CopyItem>,
    /// `Some` when there is another page.
    pub end_cursor: Option<String>,
}

/// A Project's title and fields, in the Project's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyHead {
    pub id: String,
    pub title: String,
    pub fields: Vec<ProjectField>,
}

/// `GET` a page of a Project's items by GraphQL `node(id:)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyQuery {
    pub project_id: String,
    pub after: Option<String>,
}
