//! Replay original journals in physical order; retain coordinates, not result storage.
use super::{SignalOwnerReadmissionDenial as D, SignalRecordedIdentityContribution};
mod branch_replay;
use crate::durability::{
    SignalDefinitionTransitionArtifact, SignalDurableBranchDescriptor, SignalDurableMedium,
    SignalDurableReadSource,
};
use std::collections::BTreeMap;
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    DurableSignalBranchIdentity, DurableSignalSnapshotIdentity, SignalDefinitionTransitionIdentity,
    SignalDefinitionTransitionReference, SignalDurableJournal,
};

#[derive(Clone, Debug)]
pub(crate) struct RecordedDefinitionLocation {
    pub(crate) position: u64,
    pub(crate) reference: SignalDefinitionTransitionReference,
    branch: DurableSignalBranchIdentity,
    topology: Option<DefinitionTopologyLocation>,
    predecessor: Option<SignalDefinitionTransitionReference>,
    pub(crate) fork_projection: crate::durability::SignalForkProjection,
    pub(crate) node_issuance: worth_execution::ExecutionOrderedMap<u32, u32>,
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct DefinitionTopologyLocation {
    pub(crate) position: u64,
    pub(crate) reference: SignalDefinitionTransitionReference,
    pub(crate) branch: DurableSignalBranchIdentity,
}
impl RecordedDefinitionLocation {
    pub(in crate::durability::readmission) fn original(
        position: u64,
        artifact: &SignalDefinitionTransitionArtifact,
        topology: Option<DefinitionTopologyLocation>,
        fork_projection: crate::durability::SignalForkProjection,
    ) -> Self {
        Self {
            position,
            reference: artifact.reference(),
            branch: artifact.branch(),
            topology,
            predecessor: artifact.predecessor(),
            fork_projection,
            node_issuance: Default::default(),
        }
    }
    pub(crate) fn topology(&self) -> DefinitionTopologyLocation {
        self.topology.unwrap_or(DefinitionTopologyLocation {
            position: self.position,
            reference: self.reference,
            branch: self.branch,
        })
    }
    pub(crate) fn inherited_topology(&self) -> Option<DefinitionTopologyLocation> {
        self.topology
    }
    pub(in crate::durability::readmission) fn matches(
        &self,
        reference: SignalDefinitionTransitionReference,
        branch: DurableSignalBranchIdentity,
    ) -> bool {
        self.reference == reference && self.branch == branch
    }
    pub(crate) fn branch(&self) -> DurableSignalBranchIdentity {
        self.branch
    }
}
#[derive(Clone, Copy)]
pub(in crate::durability::readmission) struct RecordedAdvanceLocation {
    pub(in crate::durability::readmission) position: u64,
    pub(in crate::durability::readmission) digest: [u8; 32],
}
#[derive(Clone, Debug)]
pub(crate) struct RecoveredAuthoredBranch {
    pub(crate) name: String,
    pub(crate) parent: Option<SignalDurableBranchDescriptor>,
    pub(crate) head: crate::durability::SignalRecordedSourcePoint,
    pub(crate) restored: bool,
}
#[derive(Clone, Debug)]
pub(crate) struct RecoveredAuthoredSnapshot {
    pub(crate) descriptor: SignalDurableBranchDescriptor,
    pub(crate) name: String,
    pub(crate) parent: Option<SignalDurableBranchDescriptor>,
}
pub(crate) struct SignalOwnerSourceReadmission {
    original: Box<dyn SignalDurableReadSource>,
    pub(crate) definitions: Vec<RecordedDefinitionLocation>,
    definitions_by_identity: BTreeMap<SignalDefinitionTransitionIdentity, usize>,
    advances:
        BTreeMap<worth_foundational::facade::SignalBranchAdvanceIdentity, RecordedAdvanceLocation>,
    pub(crate) branches: BTreeMap<DurableSignalBranchIdentity, RecoveredAuthoredBranch>,
    pub(super) branch_descriptors:
        BTreeMap<(DurableSignalBranchIdentity, u64), SignalDurableBranchDescriptor>,
    pub(crate) snapshots: BTreeMap<DurableSignalSnapshotIdentity, RecoveredAuthoredSnapshot>,
    pub(crate) frontiers: SignalRecordedIdentityContribution,
    _storage: Option<worth_execution::ExecutionMemoryReservation>,
}
impl SignalOwnerSourceReadmission {
    pub(crate) fn into_locations(
        self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<super::SignalRecoveredSourceLocations, D> {
        let Self {
            original,
            definitions,
            advances,
            frontiers,
            _storage,
            branches,
            branch_descriptors,
            snapshots,
            definitions_by_identity,
        } = self;
        let locations = super::SignalRecoveredSourceLocations::from_original(
            definitions,
            advances,
            frontiers,
            execution,
        )?;
        drop((
            original,
            branches,
            branch_descriptors,
            snapshots,
            definitions_by_identity,
        ));
        drop(_storage);
        Ok(locations)
    }
    pub(crate) fn capture(
        medium: &dyn SignalDurableMedium,
        mut contribution: SignalRecordedIdentityContribution,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, D> {
        match medium.publication_task_posture() {
            crate::durability::SignalPublicationTaskPosture::Terminal => {}
            posture @ (crate::durability::SignalPublicationTaskPosture::Busy
            | crate::durability::SignalPublicationTaskPosture::Unsettled) => {
                return Err(D::PublicationNotQuiescent(posture))
            }
        }
        let original = medium
            .capture_recovery_source(execution)
            .map_err(D::Medium)?;
        if original.owner() != medium.binding().owner() || contribution.owner() != original.owner()
        {
            return Err(D::ForeignOwner);
        }
        contribution.merge(&original.identity_contribution(), execution)?;
        use crate::data::retained_storage::{
            btree_structure_charge, RetainedStorageCharge as Charge,
        };
        let definitions = usize::try_from(
            original
                .frontier(SignalDurableJournal::Definitions, execution)
                .map_err(D::Medium)?,
        )
        .map_err(|_| D::MetadataCapacity)?;
        let advances = usize::try_from(
            original
                .frontier(SignalDurableJournal::Advances, execution)
                .map_err(D::Medium)?,
        )
        .map_err(|_| D::MetadataCapacity)?;
        let storage = Charge::capacity::<RecordedDefinitionLocation>(definitions)
            .and_then(|charge| {
                charge.checked_add(btree_structure_charge::<
                    SignalDefinitionTransitionIdentity,
                    usize,
                >(definitions)?)
            })
            .and_then(|charge| {
                charge.checked_add(btree_structure_charge::<
                    worth_foundational::facade::SignalBranchAdvanceIdentity,
                    RecordedAdvanceLocation,
                >(advances)?)
            })
            .and_then(|charge| {
                charge.checked_add(btree_structure_charge::<
                    DurableSignalBranchIdentity,
                    RecoveredAuthoredBranch,
                >(advances)?)
            })
            .and_then(|charge| {
                charge.checked_add(btree_structure_charge::<
                    (DurableSignalBranchIdentity, u64),
                    SignalDurableBranchDescriptor,
                >(advances)?)
            })
            .and_then(|charge| {
                charge.checked_add(btree_structure_charge::<
                    DurableSignalSnapshotIdentity,
                    RecoveredAuthoredSnapshot,
                >(advances)?)
            })
            .map_err(|_| D::MetadataCapacity)?;
        let _storage = execution
            .reserve_retained_memory(storage.bytes())
            .map_err(D::Request)?;
        let mut recovered = Self {
            original,
            definitions: Vec::with_capacity(definitions),
            definitions_by_identity: BTreeMap::new(),
            advances: BTreeMap::new(),
            branches: BTreeMap::new(),
            branch_descriptors: BTreeMap::new(),
            snapshots: BTreeMap::new(),
            frontiers: contribution,
            _storage,
        };
        recovered.read_definitions(execution)?;
        recovered.read_advances(execution)?;
        recovered.frontiers.check_issuable()?;
        Ok(recovered)
    }
    fn read_definitions(&mut self, execution: &ExecutionRequest<'_, '_>) -> Result<(), D> {
        let end = self
            .original
            .frontier(SignalDurableJournal::Definitions, execution)
            .map_err(D::Medium)?;
        for position in 1..=end {
            let bytes = self
                .original
                .read(SignalDurableJournal::Definitions, position, execution)
                .map_err(D::Medium)?;
            let artifact =
                SignalDefinitionTransitionArtifact::readmit_owned(bytes).map_err(D::Frame)?;
            self.frontiers.observe_transition(&artifact)?;
            if self
                .definitions_by_identity
                .contains_key(&artifact.identity())
            {
                return Err(D::DuplicateDefinition(artifact.identity()));
            }
            let previous = artifact
                .predecessor()
                .map(|previous| self.location_by_reference(previous))
                .transpose()?;
            let topology = if artifact.inherits_topology() {
                let previous = previous
                    .filter(|previous| previous.branch() != artifact.branch())
                    .ok_or(D::MissingDefinition(artifact.reference()))?;
                Some(previous.topology())
            } else {
                None
            };
            self.definitions_by_identity
                .insert(artifact.identity(), self.definitions.len());
            let fork_projection =
                crate::durability::SignalForkProjection::capture(&artifact, execution)
                    .map_err(D::Frame)?;
            self.definitions.push(RecordedDefinitionLocation::original(
                position,
                &artifact,
                topology,
                fork_projection,
            ));
        }
        Ok(())
    }
    pub(crate) fn inherited_node_issuance(
        &self,
        location: &RecordedDefinitionLocation,
    ) -> Result<Option<worth_execution::ExecutionOrderedMap<u32, u32>>, D> {
        location
            .inherited_topology()
            .map(|topology| {
                self.location_by_reference(topology.reference)
                    .map(|original| original.node_issuance.clone())
            })
            .transpose()
    }

    fn location_by_reference(
        &self,
        reference: SignalDefinitionTransitionReference,
    ) -> Result<&RecordedDefinitionLocation, D> {
        self.definitions_by_identity
            .get(&reference.identity())
            .and_then(|index| self.definitions.get(*index))
            .filter(|row| row.reference == reference)
            .ok_or(D::MissingDefinition(reference))
    }
    fn definition_location(
        &self,
        reference: SignalDefinitionTransitionReference,
        branch: DurableSignalBranchIdentity,
    ) -> Result<&RecordedDefinitionLocation, D> {
        let location = self.location_by_reference(reference)?;
        if location.branch != branch {
            return Err(D::MissingDefinition(reference));
        }
        Ok(location)
    }
    pub(crate) fn select_definition<'s>(
        &'s self,
        descriptor: &SignalDurableBranchDescriptor,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalColdDefinition<'s>, D> {
        let location = self.definition_location(descriptor.definition(), descriptor.branch())?;
        let source = self.original.as_ref();
        Ok(SignalColdDefinition {
            location,
            source,
            transition: location.read_transition(source, execution)?,
        })
    }
    pub(crate) fn read_location(
        &self,
        location: &RecordedDefinitionLocation,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<crate::durability::SignalReadmittedDefinition, D> {
        location.read(self.original.as_ref(), execution)
    }
}

/// Reopening an inherited branch needs its exact metadata, then its original
/// body only on a topology cache miss.
pub(crate) struct SignalColdDefinition<'a> {
    location: &'a RecordedDefinitionLocation,
    source: &'a dyn crate::durability::SignalDurableReadSource,
    pub(crate) transition: SignalDefinitionTransitionArtifact,
}

impl SignalColdDefinition<'_> {
    pub(crate) fn topology_reference(&self) -> SignalDefinitionTransitionReference {
        self.location.topology().reference
    }

    pub(crate) fn read_topology(
        &self,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<crate::durability::SignalDefinitionTopology, D> {
        self.location
            .read_topology(self.source, execution, &self.transition)
    }
}
