#![recursion_limit = "32"]
#![forbid(unsafe_code)]

use worth_relational::facade;

fn assert_thread_safe<T: Send + Sync>() {}

fn main() {
    assert_thread_safe::<facade::branch::RelationalBranchBasisPort>();
    assert_thread_safe::<facade::branch::RelationalBranchLifecyclePort>();
    assert_thread_safe::<facade::branch::RelationalBranchTransactionAdmissionPort>();
    assert_thread_safe::<facade::branch::RelationalBranchTransition>();
    assert_thread_safe::<facade::branch::RelationalCommitResultSnapshotCleanup>();
    assert_thread_safe::<facade::branch::RelationalForkOutcome>();
    assert_thread_safe::<facade::branch::RelationalForkPort>();
    assert_thread_safe::<facade::branch::RelationalForkTargetReservation>();
    assert_thread_safe::<facade::branch::RelationalMaterializationPort>();
    assert_thread_safe::<facade::branch::RelationalOwnerServicePorts>();
    assert_thread_safe::<facade::mvcc::BranchBoundRelationalTransaction>();
    assert_thread_safe::<facade::mvcc::CommitResult>();
    assert_thread_safe::<facade::mvcc::PendingCompanionRegistration>();
    assert_thread_safe::<facade::mvcc::PerformedRelationalCommit>();
    assert_thread_safe::<facade::mvcc::PreparedMemoryRelationalCutover>();
    assert_thread_safe::<facade::mvcc::PreparedPublicationCompanionEffect>();
    assert_thread_safe::<facade::mvcc::PublicationCompanionRegistration>();
    assert_thread_safe::<facade::mvcc::PublicationCompanionRegistrationPort>();
    assert_thread_safe::<facade::mvcc::PublishRelationalCommit>();
    assert_thread_safe::<facade::mvcc::RelationalAuthoredCoupledOwners>();
    assert_thread_safe::<facade::mvcc::RelationalAuthoredCoupledTransaction>();
    assert_thread_safe::<facade::mvcc::RelationalCoupledChainOverlay>();
    assert_thread_safe::<facade::mvcc::RelationalPerformedOutputPublications>();
    assert_thread_safe::<facade::mvcc::RelationalPredecessorInput>();
    assert_thread_safe::<facade::mvcc::RelationalPreparationPort>();
    assert_thread_safe::<facade::mvcc::RelationalPreparedOutputPublications>();
    assert_thread_safe::<facade::mvcc::RelationalPublicationOutcome>();
    assert_thread_safe::<facade::mvcc::RelationalPublicationPort>();
    assert_thread_safe::<facade::mvcc::RelationalRequiredOutputInput>();
    assert_thread_safe::<facade::mvcc::RelationalSettlementPort>();
    assert_thread_safe::<facade::mvcc::ScopedRelationalPublication<()>>();
}
