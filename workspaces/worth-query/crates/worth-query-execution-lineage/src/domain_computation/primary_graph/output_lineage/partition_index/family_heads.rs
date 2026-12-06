//! The head each partition of one output source offers a reader.

use super::*;
use worth_relational::facade::mvcc::CompanionPreflightStop;

pub struct FamilyPublicationHead<'a> {
    pub coordinate: ProductCoordinate,
    pub slot: usize,
    pub recorded: &'a RecordedOutput,
}

impl WorthQueryApplicationOutputLineage {
    /// The latest published output of every partition at or below
    /// `coordinate` in its own occurrence. A prepared vacancy is passed, and
    /// every visited locator is one unit of work; a partition with no locator
    /// at or below the coordinate still costs its lookup.
    #[allow(clippy::type_complexity)]
    pub fn family_partition_heads(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &SemanticSource,
        coordinate: ProductCoordinate,
    ) -> Result<Vec<(Option<[u8; 32]>, FamilyPublicationHead<'_>)>, CompanionPreflightStop> {
        self.family_partition_heads_matching(execution, source, coordinate, |_, _| Ok(true))
    }

    #[allow(clippy::type_complexity)]
    pub(in super::super) fn family_partition_heads_matching(
        &self,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
        source: &SemanticSource,
        coordinate: ProductCoordinate,
        mut matches: impl FnMut(
            Option<[u8; 32]>,
            &RecordedOutput,
        ) -> Result<bool, CompanionPreflightStop>,
    ) -> Result<Vec<(Option<[u8; 32]>, FamilyPublicationHead<'_>)>, CompanionPreflightStop> {
        let mut heads = Vec::new();
        if let Some(partitions) = self
            .partition_index
            .slots
            .get(source)
            .and_then(|occurrences| occurrences.get(&coordinate.occurrence))
        {
            for (partition, generations) in partitions {
                for (generation, slot) in generations.range(..=coordinate.generation).rev() {
                    execution
                        .consult()
                        .map_err(|stop| CompanionPreflightStop::Execution(stop.into()))?;
                    let Some(slot) = slot.get() else { continue };
                    let recorded = self.recorded_at_partition_slot(
                        source,
                        coordinate.occurrence,
                        *generation,
                        *partition,
                        *slot,
                    );
                    if !matches(*partition, recorded)? {
                        continue;
                    }
                    heads.push((
                        *partition,
                        FamilyPublicationHead {
                            coordinate: ProductCoordinate {
                                occurrence: coordinate.occurrence,
                                generation: *generation,
                            },
                            slot: *slot,
                            recorded,
                        },
                    ));
                    break;
                }
            }
        }
        Ok(heads)
    }
}
