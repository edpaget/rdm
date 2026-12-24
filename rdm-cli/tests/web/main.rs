//! The first-party pages and resource routes, over the whole server: the
//! router, every built-in extension and a real plan repo. `rdm` is where
//! those meet, so their suites are here.

mod a11y;
mod annotation_views;
mod canonical;
mod change_reviews;
mod code_annotations;
#[cfg(feature = "git")]
mod docs;
mod extension_ui;
mod git_history;
#[cfg(feature = "git")]
mod history;
#[cfg(feature = "git")]
mod host_writes;
mod integration;
#[cfg(feature = "git")]
mod last_changed;
mod link_render;
#[cfg(feature = "git")]
mod mutation_policy;
#[cfg(feature = "git")]
mod page;
mod phases;
mod problem;
mod projects;
mod reference_links;
mod review_forms;
mod reviewed_gate;
mod reviews;
mod roadmaps;
mod root;
#[cfg(feature = "git")]
mod route_operations;
mod routes;
#[path = "../common/sandbox.rs"]
mod sandbox;
mod search;
mod search_status;
mod selection_runs;
#[cfg(feature = "git")]
mod source_repo;
mod static_assets;
mod support;
#[cfg(feature = "git")]
mod sync;
mod tasks;
mod templates;
mod uncommitted;

pub(crate) use support::{
    call as test_call, host as test_host, hosted as test_hosted, kinds as test_kinds,
    session_at as test_session_at,
};
