use super::{GlobalRelationalRead, GlobalRelationalWorld};
use std::sync::MutexGuard;
use worth_execution::{ExecutionAllocationPolicy, ExecutionRequest};
use worth_global_substrate::{
    ExpectedSubstrateRev, SubstrateDenial, SubstrateSeq, SubstrateWritePosture,
};
use worth_relational::facade::{
    branch::{RelationalBranchBasisDenial, RelationalCommitResultSnapshotReleaseDenial},
    lineage::CommitNamingPlan,
    mvcc::{
        RelationalBranchTransactionAdmissionDenial, RelationalTransactionIntent,
        RelationalTransactionStagingDenial,
    },
    transactions::{CommitResult, TransactionCommitError, WorkerIntentBatch},
};

/// A write refused by the global owner.
#[derive(Debug)]
pub enum GlobalRelationalDenial {
    Substrate(SubstrateDenial),
    OwnerInterrupted,
    Basis(RelationalBranchBasisDenial),
    Transaction(RelationalBranchTransactionAdmissionDenial),
    Staging(RelationalTransactionStagingDenial),
    Commit(TransactionCommitError),
}

/// Holds the exact global selection stable from authorization through commit.
pub struct GlobalRelationalWrite<'world> {
    world: &'world GlobalRelationalWorld,
    read: GlobalRelationalRead<'world>,
    _publication: MutexGuard<'world, ()>,
}

/// The settled Native result and its application-wide commit sequence.
pub struct GlobalRelationalCommit<'world> {
    result: CommitResult,
    world: &'world GlobalRelationalWorld,
}

impl GlobalRelationalWorld {
    pub fn admit_write(
        &self,
        posture: SubstrateWritePosture,
    ) -> Result<GlobalRelationalWrite<'_>, GlobalRelationalDenial> {
        use GlobalRelationalDenial as Denial;
        posture.check().map_err(Denial::Substrate)?;
        let publication = self.lock_publication()?;
        let read = self.open_read()?;
        Ok(GlobalRelationalWrite {
            world: self,
            read,
            _publication: publication,
        })
    }
}

impl<'world> GlobalRelationalWrite<'world> {
    /// The only visibility view from which to resolve this write's grants.
    pub const fn read(&self) -> &GlobalRelationalRead<'world> {
        &self.read
    }

    /// Check a caller's authorized comparison against the held publication basis.
    pub fn require_revision(&self, expected: ExpectedSubstrateRev) -> Result<(), SubstrateDenial> {
        expected.check_current(self.read.rev())
    }

    /// Commit the authorized batch with Native record validation and indexes.
    pub fn commit(
        self,
        request: &ExecutionRequest<'_, '_>,
        batch: WorkerIntentBatch,
        allocation: ExecutionAllocationPolicy<'_, '_>,
    ) -> Result<GlobalRelationalCommit<'world>, GlobalRelationalDenial> {
        self.commit_with_naming(request, batch, allocation, None)
    }

    pub fn commit_with_naming(
        self,
        request: &ExecutionRequest<'_, '_>,
        batch: WorkerIntentBatch,
        allocation: ExecutionAllocationPolicy<'_, '_>,
        naming: Option<CommitNamingPlan>,
    ) -> Result<GlobalRelationalCommit<'world>, GlobalRelationalDenial> {
        use GlobalRelationalDenial as Denial;
        let runtime = &self.world.runtime;
        let mut transaction = runtime
            .begin_branch_transaction(&self.read.basis, RelationalTransactionIntent::ordinary())
            .map_err(Denial::Transaction)?;
        if let Some(naming) = naming {
            transaction.attach_naming_plan(naming);
        }
        transaction
            .push_batch(batch, allocation)
            .map_err(Denial::Staging)?;
        let result = transaction
            .commit(request, runtime)
            .map_err(Denial::Commit)?;
        Ok(GlobalRelationalCommit {
            result,
            world: self.world,
        })
    }
}

impl GlobalRelationalCommit<'_> {
    pub fn sequence(&self) -> SubstrateSeq {
        SubstrateSeq::from_position(self.result.patch_position().0)
    }

    pub const fn result(&self) -> &CommitResult {
        &self.result
    }

    /// Releases the snapshot registration Native issued for this result.
    pub fn release(self) -> Result<SubstrateSeq, RelationalCommitResultSnapshotReleaseDenial> {
        self.world
            .runtime
            .owner_component_services()
            .basis_port()
            .release_commit_result_snapshot(&self.result)?;
        Ok(self.sequence())
    }
}
