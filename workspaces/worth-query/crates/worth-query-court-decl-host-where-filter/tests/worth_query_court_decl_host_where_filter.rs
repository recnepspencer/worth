//! Parameterized application-query filtering, related-record absence
//! predicates, and whole-result live subscriptions through the public Host.
#[global_allocator]
static ALLOCATOR: &stats_alloc::StatsAlloc<std::alloc::System> = &stats_alloc::INSTRUMENTED_SYSTEM;

#[path = "worth_query_court_decl_host_where_filter/cost/connectivity.rs"]
mod cost;
#[path = "worth_query_court_decl_host_where_filter/live_whole_result/mod.rs"]
mod live_whole_result;
#[path = "worth_query_court_decl_host_where_filter/related_absence/mod.rs"]
mod related_absence;
#[path = "worth_query_court_decl_host_where_filter/where_filter/mod.rs"]
mod where_filter;
