//! A family read retains the Native origins of the exact snapshot it observed.
use super::super::owned_selection::OutputPublicationSelection;
use super::*;
use std::borrow::Cow;
use std::collections::BTreeMap;
use worth_relational::facade::{
    history::CommitId, identity::PartitionId,
    mvcc::RelationalInstalledApplicationPublicationAuthority,
};

type Origins = BTreeMap<[u8; 32], CommitId>;

pub(crate) struct OwnedFamilyFrontier {
    native: RelationalInstalledApplicationPublicationAuthority,
    selected: Origins,
}

impl OwnedFamilyFrontier {
    pub(crate) fn observe(
        native: &RelationalInstalledApplicationPublicationAuthority,
        selected: BTreeMap<[u8; 32], OutputPublicationSelection<'_>>,
    ) -> Self {
        Self {
            native: native.clone(),
            selected: selected
                .into_iter()
                .filter_map(|(partition, publication)| {
                    publication
                        .origin_commit()
                        .map(|commit| (partition, commit))
                })
                .collect(),
        }
    }

    pub(super) fn at(
        &self,
        execution: &ExecutionRequest<'_, '_>,
        image: &FactReadImage<'_>,
        selected: &PositionedRelationalSnapshot,
        observed: &PositionedRelationalSnapshot,
        address: &FamilySelectionAddress,
    ) -> Result<Option<Cow<'_, Origins>>, Stop> {
        if selected == observed {
            return Ok(Some(Cow::Borrowed(&self.selected)));
        }
        let Ok(branch) = image.runtime.branch_identity(selected.branch_id()) else {
            return Ok(None);
        };
        let Ok(basis) = image.runtime.admit_branch_basis(&branch) else {
            return Ok(None);
        };
        if basis.descriptor().root_identity() != selected.root_id() {
            return Ok(None);
        }
        let scope = EntityId::new(
            PartitionId::new(address.scope.partition_id()),
            address.scope.local_slot(),
            address.scope.generation(),
        );
        self.native
            .owned_outputs_at(execution, &basis, address.family, scope)
            .map_err(|stop| {
                publication_admission_stop(super::super::owned_selection::native_stop(stop))
            })
            .map(|publications| {
                Some(Cow::Owned(
                    publications
                        .into_iter()
                        .map(|publication| {
                            (
                                *publication.meaning().source_partition.bytes(),
                                publication.origin_commit(),
                            )
                        })
                        .collect(),
                ))
            })
    }
}
