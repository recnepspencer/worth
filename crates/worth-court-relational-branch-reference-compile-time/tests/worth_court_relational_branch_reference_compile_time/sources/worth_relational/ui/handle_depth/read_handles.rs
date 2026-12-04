#![recursion_limit = "32"]
#![forbid(unsafe_code)]

use worth_relational::facade;

fn assert_thread_safe<T: Send + Sync>() {}

fn main() {
    assert_thread_safe::<facade::branch::AdmittedRelationalBranchBasis>();
    assert_thread_safe::<facade::branch::AdmittedRelationalForkSourceBasis>();
    assert_thread_safe::<facade::branch::AdmittedRelationalMemoryComponent>();
    assert_thread_safe::<facade::branch::AdmittedRelationalRetainedForkSource>();
    assert_thread_safe::<facade::branch::ObservedRelationalMemoryComponent>();
    assert_thread_safe::<facade::branch::RelationalBasisCustodyWitness>();
    assert_thread_safe::<facade::branch::RelationalBranchBasisRetirement>();
    assert_thread_safe::<facade::branch::RelationalBranchForkBasis>();
    assert_thread_safe::<facade::branch::RelationalBranchObservation>();
    assert_thread_safe::<facade::branch::RelationalBranchRetentionLease>();
    assert_thread_safe::<facade::branch::RelationalCommittedTransitionEvidence>();
    assert_thread_safe::<facade::branch::RetiredRelationalBranchBasis>();
    assert_thread_safe::<facade::change_source::RelationalChangeReceipt>();
    assert_thread_safe::<facade::change_source::RelationalPinnedCommitObservation>();
    assert_thread_safe::<facade::change_source::RelationalRetainedObservation>();
    assert_thread_safe::<facade::change_source::RelationalRetainedObservationRetirement>();
    assert_thread_safe::<facade::change_source::RelationalSelectedCommit>();
    assert_thread_safe::<facade::change_source::RetiredRelationalRetainedObservation>();
    assert_thread_safe::<facade::runtime::PinnedStructuralWalk>();
    assert_thread_safe::<facade::runtime::PositionedRelationalSnapshot>();
    assert_thread_safe::<facade::runtime::RelationalPinnedEntityMetadata>();
    assert_thread_safe::<facade::runtime::RelationalPinnedRead>();
    assert_thread_safe::<facade::runtime::RelationalReadView>();
    assert_thread_safe::<facade::runtime::RelationalRetainedCommitSnapshot>();
    assert_thread_safe::<facade::runtime::SnapshotGuard>();
    assert_thread_safe::<facade::runtime::VisibilityProjectionView>();
    assert_thread_safe::<facade::runtime::VisibilityReadContext<'static>>();
    assert_thread_safe::<facade::snapshots::SnapshotHandle>();
}
