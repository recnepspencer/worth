#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

#[macro_use]
extern crate worth_store_testkit_store;

#[global_allocator]
static ALLOCATOR: &stats_alloc::StatsAlloc<std::alloc::System> =
    worth_store_testkit_store::allocation_probe::physical_record_journeys::ALLOCATOR;

#[path = "worth_store_court_durability/compile_fail/mod.rs"]
mod compile_fail;
#[path = "worth_store_court_durability/format_vectors/mod.rs"]
mod format_vectors;
#[path = "worth_store_court_durability/oracle/mod.rs"]
mod oracle;
#[path = "worth_store_court_durability/physical_durability_fixtures/mod.rs"]
mod physical_durability_fixtures;
#[path = "worth_store_court_durability/process/mod.rs"]
mod process;
#[path = "worth_store_court_durability/record_chunk_view_fixtures/mod.rs"]
mod record_chunk_view_fixtures;
#[path = "worth_store_court_durability/store/mod.rs"]
mod store;
#[path = "worth_store_court_durability/store_durability_fixtures/mod.rs"]
mod store_durability_fixtures;
