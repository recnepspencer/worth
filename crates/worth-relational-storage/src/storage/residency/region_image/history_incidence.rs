//! Replace the historical incidence buckets of the journal's endpoint slots.
use super::{RegionAdjacencyKinds, RegionHistoryImage};
use crate::identity::data::PartitionId;
use crate::storage::data::RelationalStorageUnavailableCause as Cause;
use crate::storage::overlay::{PartitionMutationJournal, PartitionState};
use crate::storage::partition::{AdjacencyKindBasis, RegionRelationProjection};
use crate::storage::residency::RelationalResidencyDemandFailure as Failure;
use crate::storage::substrate::maintenance::ReconstructionLane;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct HistoryIncidence {
    outgoing: BTreeMap<usize, Option<RegionAdjacencyKinds>>,
    incoming: BTreeMap<usize, Option<RegionAdjacencyKinds>>,
}

impl HistoryIncidence {
    pub fn capture<'p>(
        lane: &ReconstructionLane<'_>,
        partition_id: PartitionId,
        pages: impl IntoIterator<Item = &'p PartitionState>,
        journal: &PartitionMutationJournal,
        execution: &worth_execution::ExecutionRequest<'_, '_>,
    ) -> Result<Self, Failure> {
        use crate::storage::residency::kind_admission::recover;
        recover(lane, execution, partition_id, |checkpoint, _| {
            let mut result = Self {
                outgoing: journal
                    .adjacency_slots
                    .iter()
                    .map(|&slot| (slot, None))
                    .collect(),
                incoming: journal
                    .reverse_adjacency_slots
                    .iter()
                    .map(|&slot| (slot, None))
                    .collect(),
            };
            for page in pages {
                for (buckets, table) in [
                    (&mut result.outgoing, &page.adjacency),
                    (&mut result.incoming, &page.reverse_adjacency),
                ] {
                    for (&slot, adjacency) in table.iter() {
                        if let Some(bucket) = buckets.get_mut(&slot) {
                            let mut kinds = adjacency.checkpoint_kind_memberships(
                                lane,
                                AdjacencyKindBasis::Historical,
                                checkpoint,
                            )?;
                            kinds.retain(|(_, ids)| !ids.is_empty());
                            *bucket = Some(RegionAdjacencyKinds {
                                slot: slot as u64,
                                kinds,
                            });
                        }
                    }
                }
            }
            Ok(result)
        })
    }

    pub fn extend(&mut self, next: Self) {
        self.outgoing.extend(next.outgoing);
        self.incoming.extend(next.incoming);
    }

    pub fn apply(&self, image: &mut RegionHistoryImage) -> Result<(), Cause> {
        if self.outgoing.is_empty() && self.incoming.is_empty() {
            return Ok(());
        }
        let mut projection = std::mem::take(&mut image.kind_projection)
            .into_iter()
            .map(|mut entry| {
                entry
                    .outgoing
                    .retain(|slot| !self.outgoing.contains_key(slot));
                entry
                    .incoming
                    .retain(|slot| !self.incoming.contains_key(slot));
                (entry.relation, entry)
            })
            .collect::<BTreeMap<_, _>>();
        for (incoming, edited, buckets) in [
            (false, &self.outgoing, &mut image.adjacency_kinds),
            (true, &self.incoming, &mut image.reverse_adjacency_kinds),
        ] {
            buckets.retain(|entry| !edited.contains_key(&(entry.slot as usize)));
            for entry in edited.values().flatten() {
                buckets.push(entry.clone());
                for (kind, relations) in &entry.kinds {
                    for &relation in relations {
                        let claim = projection.entry(relation).or_insert_with(|| {
                            RegionRelationProjection {
                                relation,
                                kind: *kind,
                                outgoing: Default::default(),
                                incoming: Default::default(),
                            }
                        });
                        if claim.kind != *kind {
                            return Err(Cause::IntegrityMismatch);
                        }
                        let slots = if incoming {
                            &mut claim.incoming
                        } else {
                            &mut claim.outgoing
                        };
                        slots.insert(entry.slot as usize);
                    }
                }
            }
            buckets.sort_unstable_by_key(|entry| entry.slot);
        }
        image.kind_projection = projection
            .into_values()
            .filter(|entry| !(entry.outgoing.is_empty() && entry.incoming.is_empty()))
            .collect();
        Ok(())
    }
}
