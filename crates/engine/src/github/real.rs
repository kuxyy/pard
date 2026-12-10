//! The real GitHub adapter (architecture rule 2): the only module that uses the HTTP client.
//!
//! Today it holds sign-in (`auth`). The `Github` calls arrive next.

pub mod auth;
