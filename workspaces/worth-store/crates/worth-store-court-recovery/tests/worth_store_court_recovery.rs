#![forbid(unsafe_code)]
#![cfg_attr(test, allow(clippy::disallowed_methods))]

#[macro_use]
extern crate worth_store_testkit_store;

#[path = "worth_store_court_recovery/sources/worth_store/physical_runtime_authority/support/durability.rs"]
mod admitted_durability;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/bounded_physical_record_access_examples/mod.rs"]
pub(crate) mod bounded_physical_record_access_examples;
#[path = "worth_store_court_recovery/compile_fail/mod.rs"]
pub(crate) mod compile_fail;
#[path = "worth_store_court_recovery/cost/mod.rs"]
pub(crate) mod cost;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/lifecycle_oracle/mod.rs"]
pub(crate) mod lifecycle_oracle;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/manifest_scale/mod.rs"]
pub(crate) mod manifest_scale;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/physical_record_journeys/mod.rs"]
pub(crate) mod physical_record_journeys;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/physical_runtime_authority_ui/mod.rs"]
pub(crate) mod physical_runtime_authority_ui;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/physical_work_recovery_source_boundary/mod.rs"]
pub(crate) mod physical_work_recovery_source_boundary;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/pressure_outcome/mod.rs"]
pub(crate) mod pressure_outcome;
#[path = "worth_store_court_recovery/process/mod.rs"]
pub(crate) mod process;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/process_death_probe/mod.rs"]
pub(crate) mod process_death_probe;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/runtime_authority_pressure_journey/mod.rs"]
pub(crate) mod runtime_authority_pressure_journey;
#[allow(dead_code, unused_imports)]
#[path = "worth_store_court_recovery/support/sealed_runtime_lifecycle_journey/mod.rs"]
pub(crate) mod sealed_runtime_lifecycle_journey;
#[path = "worth_store_court_recovery/store/mod.rs"]
pub(crate) mod store;
#[path = "worth_store_court_recovery/supported_programs/mod.rs"]
mod supported_programs;
