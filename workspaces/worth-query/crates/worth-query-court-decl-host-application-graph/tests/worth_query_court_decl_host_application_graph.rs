#![cfg_attr(test, allow(clippy::disallowed_methods))]
//! Query proofs grouped by their product frontier.
#![recursion_limit = "512"]

#[path = "worth_query_court_decl_host_application_graph/certification/mod.rs"]
mod certification;
#[path = "worth_query_court_decl_host_application_graph/cost/mod.rs"]
mod cost;
#[path = "worth_query_court_decl_host_application_graph/oracle/mod.rs"]
mod oracle;
#[path = "worth_query_court_decl_host_application_graph/process/mod.rs"]
mod process;

#[path = "../../../../../specs/quint/semantic_git/trace_rows.rs"]
mod semantic_git_trace_rows;
