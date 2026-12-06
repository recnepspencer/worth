//! Index accepted descriptors by source partition and epoch.
use super::*;

#[derive(Default)]
pub(super) struct RecoveredOutputRecords {
    pub(super) records: Vec<WorthQueryReadmittedAcceptedOutput>,
    by_source_partition: Vec<usize>,
    // Declared last: every retained row/string/role/wire and index drops first.
    _metadata: Option<CheckpointMetadataFunding>,
}
impl RecoveredOutputRecords {
    pub(super) fn from_records(
        records: Vec<WorthQueryReadmittedAcceptedOutput>,
        mut metadata: CheckpointMetadataFunding,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, CheckpointDecodeDenial> {
        let mut by_source_partition = metadata.vec::<usize>(records.len(), execution)?;
        by_source_partition.extend(0..records.len());
        by_source_partition.sort_unstable_by_key(|slot| {
            (
                records[*slot].checkpoint.scope,
                records[*slot].checkpoint.source_partition,
                records[*slot].checkpoint.source,
            )
        });
        metadata.check_live(execution)?;
        Ok(Self {
            records,
            by_source_partition,
            _metadata: Some(metadata),
        })
    }
    pub(super) fn matching_source_partition(
        &self,
        scope: WorthQueryOperationScopeEntityBinding,
        partition: [u8; 32],
    ) -> impl Iterator<Item = &WorthQueryReadmittedAcceptedOutput> {
        let key = (scope, partition);
        let start = self.by_source_partition.partition_point(|slot| {
            (
                self.records[*slot].checkpoint.scope,
                self.records[*slot].checkpoint.source_partition,
            ) < key
        });
        self.by_source_partition[start..]
            .iter()
            .map(|slot| &self.records[*slot])
            .take_while(move |output| {
                (output.checkpoint.scope, output.checkpoint.source_partition) == key
            })
    }
    pub(super) fn matching_source_epoch(
        &self,
        scope: WorthQueryOperationScopeEntityBinding,
        partition: [u8; 32],
        epoch: [u8; 32],
    ) -> impl Iterator<Item = &WorthQueryReadmittedAcceptedOutput> {
        let key = (scope, partition, epoch);
        let coordinate = |output: &WorthQueryReadmittedAcceptedOutput| {
            let checkpoint = &output.checkpoint;
            (
                checkpoint.scope,
                checkpoint.source_partition,
                checkpoint.source,
            )
        };
        let start = self
            .by_source_partition
            .partition_point(|slot| coordinate(&self.records[*slot]) < key);
        self.by_source_partition[start..]
            .iter()
            .map(|slot| &self.records[*slot])
            .take_while(move |output| coordinate(output) == key)
    }
}
