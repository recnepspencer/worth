//! Independent nested demands may run on many workers at once. Their parent
//! answers, records, refuses and is invalidated exactly as if it had
//! demanded them one after another.

mod budgets;
mod contention;
mod footprints;
mod principals;
pub(super) mod program;
mod scheduling;
mod sibling_answers;
mod stops;
mod storage_faults;

#[test]
fn compile_fences_keep_a_parents_reads_on_its_own_thread() {
    trybuild::TestCases::new().compile_fail("tests/suite/ui/ordered_demand_parent_reads.rs");
}
