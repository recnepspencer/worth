//! Bank integration evidence grouped by its required dependency surface.
#![recursion_limit = "512"]

#[path = "worth_query_bank_court_http_adapter/http_adapter/mod.rs"]
mod http_adapter;

#[path = "worth_query_bank_court_http_adapter/process/mod.rs"]
mod process;

#[path = "worth_query_bank_court_http_adapter/semantic_git/mod.rs"]
mod semantic_git;
