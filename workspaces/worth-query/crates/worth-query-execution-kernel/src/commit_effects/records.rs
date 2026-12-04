//! Contribute records to the worker batch the native transaction will stage.

use worth_relational::facade::identity::PartitionId;
use worth_relational::facade::transactions::{MutationIntent, WorkerIntentBatch};

/// A participant could not prepare all of its declared records.
#[derive(Debug)]
pub struct CommitRecordPreparationDenied;

pub struct CommitRecords<'batch> {
    partition: PartitionId,
    batch: &'batch mut WorkerIntentBatch,
}

impl CommitRecords<'_> {
    pub const fn partition(&self) -> PartitionId {
        self.partition
    }

    pub fn append(&mut self, intent: MutationIntent) {
        self.batch.intents.push(intent);
    }
}

pub trait CommitRecordContributor {
    fn stage_records(
        &mut self,
        records: CommitRecords<'_>,
    ) -> Result<(), CommitRecordPreparationDenied>;
}

/// A refusal drops the batch, including any partial contributions.
pub fn contribute_records(
    mut batch: WorkerIntentBatch,
    partition: PartitionId,
    contributor: &mut impl CommitRecordContributor,
) -> Result<WorkerIntentBatch, CommitRecordPreparationDenied> {
    contributor.stage_records(CommitRecords {
        partition,
        batch: &mut batch,
    })?;
    Ok(batch)
}
