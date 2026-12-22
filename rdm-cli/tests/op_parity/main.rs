//! Operation parity, binary against binary: every first-party command
//! family's operations against the commands they wrap.
//!
//! [`fixture`] builds one seeded template plan repo (and a code repo it
//! names as project `fbm`'s source) through the CLI, cached across this
//! binary's test processes. [`harness`] copies it per test and compares:
//!
//! - a **read row** runs `rdm --format json <command>` and `rdm op call
//!   <op> --input <json>` against one copy and asserts the two outputs are
//!   equal as JSON values;
//! - a **write row** runs the command in one copy and the operation in
//!   another and asserts both staged the same changes — paths, change kinds
//!   and bytes — and, where the command prints JSON, printed the same
//!   output, after redacting minted ids and datetimes.
//!
//! One module per command family holds that family's rows; each row is its
//! own test, named `<family>::<row>`.

#[macro_use]
#[path = "../common/workflow_support.rs"]
#[allow(unused_macros)]
mod workflow_support;

#[path = "../git_test_support.rs"]
mod git_test_support;

#[path = "../common/plan_fixture.rs"]
mod plan_fixture;

#[path = "../common/seeded_plan.rs"]
mod seeded_plan;

#[allow(dead_code)]
#[path = "../golden_json/redact.rs"]
mod redact;

mod cache;
mod fixture;
#[macro_use]
mod harness;

mod guidance;
mod links;
mod models;
mod plans;
mod projects;
mod reviews;
mod roadmaps;
mod runs;
mod search;
mod tasks;
