#![cfg_attr(test, allow(clippy::disallowed_methods))]
/// Attributes allocations to the calling thread's open group for the
/// checkpoint allocation courts; untracked threads pay one branch.
#[global_allocator]
static ALLOCATOR: tracking_allocator::Allocator<std::alloc::System> =
    tracking_allocator::Allocator::system();
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/array_backing/mod.rs"]
pub(crate) mod array_backing;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/byte_backing/mod.rs"]
pub(crate) mod byte_backing;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/charged_bytes_derive/mod.rs"]
pub(crate) mod charged_bytes_derive;
#[path = "worth_court_execution/compile_fail/mod.rs"]
pub(crate) mod compile_fail;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/components_differential/mod.rs"]
pub(crate) mod components_differential;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/decompose_frontier/mod.rs"]
pub(crate) mod decompose_frontier;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/decompose_pattern/mod.rs"]
pub(crate) mod decompose_pattern;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/equivalence_contracts/mod.rs"]
pub(crate) mod equivalence_contracts;
#[path = "worth_court_execution/execution/mod.rs"]
pub(crate) mod execution;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/fork_join_rounds/mod.rs"]
pub(crate) mod fork_join_rounds;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/keyed_kept_admission/mod.rs"]
pub(crate) mod keyed_kept_admission;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/map_admission/mod.rs"]
pub(crate) mod map_admission;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/memory_reservation/mod.rs"]
pub(crate) mod memory_reservation;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/nested_reduction/mod.rs"]
pub(crate) mod nested_reduction;
#[path = "worth_court_execution/oracle/mod.rs"]
pub(crate) mod oracle;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/oracle_bits/mod.rs"]
pub(crate) mod oracle_bits;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/partitioner_checked/mod.rs"]
pub(crate) mod partitioner_checked;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/partitioners/mod.rs"]
pub(crate) mod partitioners;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/phase_two_certification_repair/mod.rs"]
pub(crate) mod phase_two_certification_repair;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/phase_two_neutral_certification/mod.rs"]
pub(crate) mod phase_two_neutral_certification;
#[path = "worth_court_execution/process/mod.rs"]
pub(crate) mod process;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/process_zero_memory/mod.rs"]
pub(crate) mod process_zero_memory;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/public_nested_regressions/mod.rs"]
pub(crate) mod public_nested_regressions;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/reduce_frontier/mod.rs"]
pub(crate) mod reduce_frontier;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/reduce_pattern/mod.rs"]
pub(crate) mod reduce_pattern;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/reducer_overlap/mod.rs"]
pub(crate) mod reducer_overlap;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/scan_pattern/mod.rs"]
pub(crate) mod scan_pattern;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/sealed_request/mod.rs"]
pub(crate) mod sealed_request;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/serial_lineage/mod.rs"]
pub(crate) mod serial_lineage;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/test_process/mod.rs"]
pub(crate) mod test_process;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/test_serialization/mod.rs"]
pub(crate) mod test_serialization;
#[allow(dead_code, unused_imports)]
#[path = "worth_court_execution/support/work_ceiling/mod.rs"]
pub(crate) mod work_ceiling;

#[path = "worth_court_execution/supported_programs/mod.rs"]
mod supported_programs;

#[path = "worth_court_execution/cost/mod.rs"]
mod cost;
