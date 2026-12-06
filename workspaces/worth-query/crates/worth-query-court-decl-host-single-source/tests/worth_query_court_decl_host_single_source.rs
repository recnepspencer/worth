//! Single-source feature, action and schema declarations through the public facades.
#![recursion_limit = "512"]
#[path = "worth_query_court_decl_host_single_source/coupled_publication/mod.rs"]
mod coupled_publication;
#[path = "worth_query_court_decl_host_single_source/directory.rs"]
mod directory;
#[path = "worth_query_court_decl_host_single_source/keyed_expected_head/mod.rs"]
mod keyed_expected_head;
#[path = "worth_query_court_decl_host_single_source/managed_index_hard_dx/mod.rs"]
mod managed_index_hard_dx;
#[path = "worth_query_court_decl_host_single_source/managed_probe_watch/mod.rs"]
mod managed_probe_watch;
#[path = "worth_query_court_decl_host_single_source/ordered_index_adapter/mod.rs"]
mod ordered_index_adapter;
#[path = "worth_query_court_decl_host_single_source/refusal_retry.rs"]
mod refusal_retry;
#[path = "worth_query_court_decl_host_single_source/single_source/mod.rs"]
mod single_source;
