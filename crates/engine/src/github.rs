//! The Github port (architecture rule 2). Every call to GitHub goes through [`Github`].
//!
//! Two adapters: the real one (`github::real`, from milestone 1, the only module allowed to use
//! the HTTP client) and [`FakeGithub`], which keeps state in memory and counts what each call costs.

mod fake;

use std::future::Future;
use std::pin::Pin;

pub use fake::FakeGithub;

/// A boxed future, so `Github` can be used as `dyn Github`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What one call spent of each GitHub limit. The budget adds these up (ADR-0004, ADR-0011).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub graphql_points: u32,
    pub rest_requests: u32,
}

impl Usage {
    pub const NONE: Usage = Usage {
        graphql_points: 0,
        rest_requests: 0,
    };

    pub fn graphql(points: u32) -> Usage {
        Usage {
            graphql_points: points,
            rest_requests: 0,
        }
    }

    pub fn plus(self, other: Usage) -> Usage {
        Usage {
            graphql_points: self.graphql_points.saturating_add(other.graphql_points),
            rest_requests: self.rest_requests.saturating_add(other.rest_requests),
        }
    }
}

/// A call's result together with what it cost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metered<T> {
    pub value: T,
    pub usage: Usage,
}

/// The signed-in user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum GithubError {
    #[error("GitHub refused the token: sign in again")]
    Unauthorized,
}

/// The port. Methods grow with the Readers and the Sender that need them.
pub trait Github: Send + Sync {
    /// Who the token belongs to. GraphQL `viewer { login }`, 1 point.
    fn viewer(&self) -> BoxFuture<'_, Result<Metered<Viewer>, GithubError>>;
}
