#![cfg_attr(test, allow(clippy::disallowed_methods))]

#[global_allocator]
static ALLOCATOR: tracking_allocator::Allocator<std::alloc::System> =
    tracking_allocator::Allocator::system();

#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/support/c10_phase_five_rewrite_crash/mod.rs"]
pub(crate) mod c10_phase_five_rewrite_crash;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/support/certified_release_serving/mod.rs"]
pub(crate) mod certified_release_serving;
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/cost/mod.rs"]
pub(crate) mod cost;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/support/phase_four_planning/mod.rs"]
pub(crate) mod phase_four_planning;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/support/phase_seven_faults/mod.rs"]
pub(crate) mod phase_seven_faults;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/support/phase_three_support/mod.rs"]
pub(crate) mod phase_three_support;
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/process/mod.rs"]
pub(crate) mod process;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/support/production_entry/mod.rs"]
pub(crate) mod production_entry;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/support/publication_assertions/mod.rs"]
pub(crate) mod publication_assertions;
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/recovery_runtime/mod.rs"]
pub(crate) mod recovery_runtime;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/support/release_reopen/mod.rs"]
pub(crate) mod release_reopen;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/support/revalidation/mod.rs"]
pub(crate) mod revalidation;

#[path = "worth_store_court_recovery_runtime_replication_production_entry_certified_release_serving/oracle/mod.rs"]
pub(crate) mod oracle;
