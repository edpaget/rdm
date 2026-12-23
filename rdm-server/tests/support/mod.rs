//! What the server's suites serve requests with: the [`ext`] test extensions,
//! over a [`server`] on a git plan repo. The server names no extension, so
//! neither do its tests; the first-party pages are tested where they are
//! put together, in `rdm-cli/tests/web/`. [`git_test_support`] runs `git`.

#![allow(dead_code, unused_imports)]

pub mod ext;
#[path = "../../../rdm-git/src/git_test_support.rs"]
pub mod git_test_support;
pub mod server;

pub use ext::{host, host_with};
