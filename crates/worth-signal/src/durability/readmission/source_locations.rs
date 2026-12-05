//! Exact original membership survives after the startup protected cut is released.
use super::source_catalog::{
    DefinitionTopologyLocation, RecordedAdvanceLocation, RecordedDefinitionLocation,
};
use super::source_custody::{
    PreparedSignalDefinitionLocation, SignalAdvanceLocationReservation,
    SignalDefinitionLocationReservation, SignalFundedAdvanceLocation,
};
use super::{SignalOwnerReadmissionDenial as D, SignalRecordedIdentityContribution};
use crate::durability::publication_binding::SignalCommittedDefinition;
use crate::durability::{
    SignalDefinitionTransitionArtifact, SignalDurableBranchDescriptor, SignalDurableMedium,
    SignalDurableReadSource, SignalReadmittedDefinition,
};
use std::{collections::BTreeMap, sync::Arc};
use worth_execution::ExecutionRequest;
use worth_foundational::facade::{
    SignalBranchAdvanceIdentity, SignalDefinitionTransitionIdentity,
    SignalDefinitionTransitionReference, SignalDurableJournal,
};
use worth_proof::DurablyCommitted;

pub(crate) struct SignalRecoveredSourceLocations {
    pub(crate) frontiers: SignalRecordedIdentityContribution,
    definitions: BTreeMap<SignalDefinitionTransitionIdentity, Arc<SignalDefinitionSourceRecord>>,
    advances: BTreeMap<SignalBranchAdvanceIdentity, SignalFundedAdvanceLocation>,
}
/// An original source membership entry, created only by protected replay or a
/// consumed committed body proof. Sharing this live catalog record is O(1).
pub(crate) struct SignalDefinitionSourceRecord {
    location: RecordedDefinitionLocation,
    _custody: SignalDefinitionLocationReservation,
}
pub(crate) struct SignalAdvanceSourceRecord {
    original: SignalBranchAdvanceIdentity,
    location: RecordedAdvanceLocation,
}
impl SignalDefinitionSourceRecord {
    pub(crate) fn from_committed(
        proof: DurablyCommitted<SignalCommittedDefinition>,
        location: PreparedSignalDefinitionLocation,
    ) -> Arc<Self> {
        proof.consume(|subject| {
            let (artifact, position) = subject.into_original();
            assert!(
                !artifact.inherits_topology(),
                "an initial definition owns its topology"
            );
            Self::install(position.get(), &artifact, None, location)
        })
    }

    fn install(
        position: u64,
        artifact: &SignalDefinitionTransitionArtifact,
        topology: Option<DefinitionTopologyLocation>,
        location: PreparedSignalDefinitionLocation,
    ) -> Arc<Self> {
        let mut recorded = RecordedDefinitionLocation::original(
            position,
            artifact,
            topology,
            location.fork_projection,
        );
        recorded.node_issuance = location.node_issuance;
        Arc::new(Self {
            location: recorded,
            _custody: location.custody,
        })
    }

    pub(crate) fn node_issuance(&self) -> &worth_execution::ExecutionOrderedMap<u32, u32> {
        &self.location.node_issuance
    }

    pub(crate) fn fork_projection(&self) -> &crate::durability::SignalForkProjection {
        &self.location.fork_projection
    }

    pub(crate) fn reference(&self) -> SignalDefinitionTransitionReference {
        self.location.reference
    }
    pub(crate) fn matches(&self, descriptor: &SignalDurableBranchDescriptor) -> bool {
        self.location
            .matches(descriptor.definition(), descriptor.branch())
    }
    pub(crate) fn branch(&self) -> worth_foundational::facade::DurableSignalBranchIdentity {
        self.location.branch()
    }
}
impl SignalRecoveredSourceLocations {
    pub(crate) fn published_advance_count(&self) -> usize {
        // Entries are admitted committed originals; no entry is removed during this owner.
        self.advances.len()
    }

    pub(in crate::durability::readmission) fn from_original(
        definitions: Vec<RecordedDefinitionLocation>,
        advances: BTreeMap<SignalBranchAdvanceIdentity, RecordedAdvanceLocation>,
        frontiers: SignalRecordedIdentityContribution,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Self, D> {
        let mut recorded_definitions = BTreeMap::new();
        for location in definitions {
            let _custody = SignalDefinitionLocationReservation::reserve(execution)?;
            recorded_definitions.insert(
                location.reference.identity(),
                Arc::new(SignalDefinitionSourceRecord { location, _custody }),
            );
        }
        let mut recorded_advances = BTreeMap::new();
        for (identity, location) in advances {
            let _custody = SignalAdvanceLocationReservation::reserve(execution)?;
            recorded_advances.insert(identity, SignalFundedAdvanceLocation { location, _custody });
        }
        Ok(Self {
            definitions: recorded_definitions,
            advances: recorded_advances,
            frontiers,
        })
    }
    pub(crate) fn record_committed_advance(
        &mut self,
        record: crate::durability::publication_binding::SignalCommittedAdvanceRecord,
        _custody: SignalAdvanceLocationReservation,
    ) -> crate::durability::SignalCommittedAdvanceEvidence {
        let artifact = record.artifact();
        let position = record.position();
        self.advances.insert(
            artifact.identity(),
            SignalFundedAdvanceLocation {
                location: RecordedAdvanceLocation {
                    position: position.get(),
                    digest: artifact.digest(),
                },
                _custody,
            },
        );
        crate::durability::SignalCommittedAdvanceEvidence::from_committed(record)
    }
    pub(crate) fn advance_record(
        &self,
        original: SignalBranchAdvanceIdentity,
    ) -> Result<SignalAdvanceSourceRecord, D> {
        let location = self
            .advances
            .get(&original)
            .ok_or(D::MissingAdvance(original))?
            .location;
        Ok(SignalAdvanceSourceRecord { original, location })
    }
    pub(crate) fn record_committed_definition(
        &mut self,
        proof: DurablyCommitted<SignalCommittedDefinition>,
        location: PreparedSignalDefinitionLocation,
    ) -> Arc<SignalDefinitionSourceRecord> {
        proof.consume(|subject| {
            let (artifact, position) = subject.into_original();
            let topology = artifact.inherits_topology().then(|| {
                let previous = artifact
                    .predecessor()
                    .expect("fork definition records its source");
                self.definition_record_by_reference(previous)
                    .expect("the original fork was prepared from its indexed source")
                    .location
                    .topology()
            });
            let record = SignalDefinitionSourceRecord::install(
                position.get(),
                &artifact,
                topology,
                location,
            );
            self.definitions
                .insert(artifact.identity(), Arc::clone(&record));
            record
        })
    }
    pub(crate) fn definition_record(
        &self,
        descriptor: &SignalDurableBranchDescriptor,
    ) -> Result<Arc<SignalDefinitionSourceRecord>, D> {
        self.definitions
            .get(&descriptor.definition().identity())
            .filter(|record| {
                record
                    .location
                    .matches(descriptor.definition(), descriptor.branch())
            })
            .cloned()
            .ok_or(D::MissingDefinition(descriptor.definition()))
    }
    pub(crate) fn definition_record_by_reference(
        &self,
        reference: SignalDefinitionTransitionReference,
    ) -> Result<Arc<SignalDefinitionSourceRecord>, D> {
        self.definitions
            .get(&reference.identity())
            .filter(|record| record.location.reference == reference)
            .cloned()
            .ok_or(D::MissingDefinition(reference))
    }
}
impl SignalAdvanceSourceRecord {
    pub(crate) fn matches_point(
        &self,
        point: &crate::durability::SignalRecordedSourcePoint,
    ) -> bool {
        self.original == point.reference().identity()
            && self.location.position == point.position()
            && self.location.digest == point.reference().digest()
    }
    pub(crate) fn read(
        &self,
        medium: &dyn SignalDurableMedium,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<crate::durability::SignalBranchAdvanceArtifact, D> {
        if self.original.owner() != medium.binding().owner() {
            return Err(D::ForeignOwner);
        }
        let source = medium
            .capture_recovery_source(execution)
            .map_err(D::Medium)?;
        if source.owner() != medium.binding().owner() {
            return Err(D::ForeignOwner);
        }
        let bytes = source
            .read(
                SignalDurableJournal::Advances,
                self.location.position,
                execution,
            )
            .map_err(D::Medium)?;
        let artifact =
            crate::durability::SignalBranchAdvanceArtifact::readmit_bytes(execution, bytes.bytes())
                .map_err(D::Frame)?;
        if artifact.identity() != self.original || artifact.digest() != self.location.digest {
            return Err(D::MissingAdvance(self.original));
        }
        Ok(artifact)
    }
}
impl SignalDefinitionSourceRecord {
    pub(crate) fn read_with_topology(
        &self,
        medium: &dyn SignalDurableMedium,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalReadmittedDefinition, D> {
        let source = medium
            .capture_recovery_source(execution)
            .map_err(D::Medium)?;
        if self.branch().owner() != medium.binding().owner()
            || source.owner() != self.branch().owner()
        {
            return Err(D::ForeignOwner);
        }
        self.location.read(source.as_ref(), execution)
    }

    pub(crate) fn read(
        &self,
        medium: &dyn SignalDurableMedium,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalDefinitionTransitionArtifact, D> {
        if self.branch().owner() != medium.binding().owner() {
            return Err(D::ForeignOwner);
        }
        let source = medium
            .capture_recovery_source(execution)
            .map_err(D::Medium)?;
        if source.owner() != medium.binding().owner() {
            return Err(D::ForeignOwner);
        }
        self.location.read_transition(source.as_ref(), execution)
    }
}

impl RecordedDefinitionLocation {
    pub(super) fn read_transition(
        &self,
        source: &dyn SignalDurableReadSource,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalDefinitionTransitionArtifact, D> {
        DefinitionTopologyLocation {
            position: self.position,
            reference: self.reference,
            branch: self.branch(),
        }
        .read(source, execution)
    }

    pub(crate) fn read(
        &self,
        source: &dyn SignalDurableReadSource,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalReadmittedDefinition, D> {
        let transition = self.read_transition(source, execution)?;
        let topology = self.read_topology(source, execution, &transition)?;
        Ok(SignalReadmittedDefinition::new(
            transition,
            self.topology().reference,
            topology,
        ))
    }
    pub(super) fn read_topology(
        &self,
        source: &dyn SignalDurableReadSource,
        execution: &ExecutionRequest<'_, '_>,
        transition: &SignalDefinitionTransitionArtifact,
    ) -> Result<crate::durability::SignalDefinitionTopology, D> {
        match self.inherited_topology() {
            Some(original) => original.read(source, execution)?.materialized_topology(),
            None => transition.materialized_topology(),
        }
        .ok_or(D::MissingDefinition(self.topology().reference))
    }
}

impl DefinitionTopologyLocation {
    fn read(
        self,
        source: &dyn SignalDurableReadSource,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<SignalDefinitionTransitionArtifact, D> {
        let bytes = source
            .read(SignalDurableJournal::Definitions, self.position, execution)
            .map_err(D::Medium)?;
        let artifact =
            SignalDefinitionTransitionArtifact::readmit_owned(bytes).map_err(D::Frame)?;
        if artifact.reference() != self.reference || artifact.branch() != self.branch {
            return Err(D::MissingDefinition(self.reference));
        }
        Ok(artifact)
    }
}
