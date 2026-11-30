//! A single owner-admitted occurrence correlates meaning and its source location.
use super::AdmittedWorldOpenAttempt;
use crate::durability::artifact::WorldOccurrenceStamp;
use crate::durability::{WorldOpenAttemptRecord, WorldRelationalEvidence};
use worth_foundational::facade::{
    DurableCompositeCommitIdentity, DurableCompositePublicationAttemptIdentity,
    DurableWorldOwnerIdentity, HomeIncarnation,
};

#[derive(Clone, Debug)]
pub(crate) struct AdmittedWorldOccurrenceLocation {
    owner: DurableWorldOwnerIdentity,
    attempt: DurableCompositePublicationAttemptIdentity,
    commit: DurableCompositeCommitIdentity,
    position: u64,
    digest: [u8; 32],
}
impl AdmittedWorldOccurrenceLocation {
    pub(crate) fn owner(&self) -> DurableWorldOwnerIdentity {
        self.owner
    }
    pub(crate) fn attempt(&self) -> DurableCompositePublicationAttemptIdentity {
        self.attempt
    }
    pub(crate) fn commit(&self) -> DurableCompositeCommitIdentity {
        self.commit
    }
    pub(crate) fn position(&self) -> u64 {
        self.position
    }
    pub(crate) fn digest(&self) -> &[u8; 32] {
        &self.digest
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AdmittedWorldOccurrence {
    open: AdmittedWorldOpenAttempt,
    owners: super::super::artifact::WorldOccurrenceOwnerEvidence,
    stamp: WorldOccurrenceStamp,
    location: AdmittedWorldOccurrenceLocation,
}
impl AdmittedWorldOccurrence {
    /// Only the parent journal admission calls this after validating its exact
    /// source SHA, frame, contiguous position, owner and complete graph edge.
    pub(super) fn from_validated_source(
        open: AdmittedWorldOpenAttempt,
        owners: super::super::artifact::WorldOccurrenceOwnerEvidence,
        stamp: WorldOccurrenceStamp,
        position: u64,
        digest: [u8; 32],
    ) -> Self {
        let location = AdmittedWorldOccurrenceLocation {
            owner: open.association.attempt().owner(),
            attempt: open.association.attempt(),
            commit: open.commit,
            position,
            digest,
        };
        Self {
            open,
            owners,
            stamp,
            location,
        }
    }
    pub(crate) fn from_committed(
        open: &AdmittedWorldOpenAttempt,
        committed: &crate::durability::WorldCommittedPublication,
    ) -> Result<Self, super::WorldReadmissionDenial> {
        let crate::durability::WorldRecord::Occurrence {
            open: actual,
            owners,
            stamp,
        } = committed.subject().record()
        else {
            return Err(super::WorldReadmissionDenial::OccurrenceEvidenceMismatch);
        };
        if actual != open.open() || owners.component_intent() != open.component_intent {
            return Err(super::WorldReadmissionDenial::OccurrenceEvidenceMismatch);
        }
        Ok(Self::from_validated_source(
            open.clone(),
            owners.clone(),
            *stamp,
            committed.position(),
            *committed.digest().bytes(),
        ))
    }
    pub(crate) fn open(&self) -> &WorldOpenAttemptRecord {
        self.open.open()
    }
    pub(crate) fn relational(&self) -> Option<&WorldRelationalEvidence> {
        self.owners.relational()
    }
    pub(crate) fn owners(&self) -> &super::super::artifact::WorldOccurrenceOwnerEvidence {
        &self.owners
    }
    pub(crate) fn publishing_incarnation(&self) -> HomeIncarnation {
        self.stamp.incarnation
    }
    pub(crate) fn stamp(&self) -> WorldOccurrenceStamp {
        self.stamp
    }
    pub(crate) fn location(&self) -> &AdmittedWorldOccurrenceLocation {
        &self.location
    }
}
