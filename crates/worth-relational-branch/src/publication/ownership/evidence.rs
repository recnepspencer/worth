//! A current fact is not a fabricated historical envelope.
use crate::history::data::canonical_commit_envelope::shared::SharedCanonicalCommitEnvelopeOwnerPort as _;
use crate::history::data::{CanonicalCommitEnvelope, SharedCanonicalCommitEnvelope};
use crate::publication::ownership::read::roster::CurrentPublicationRoster;
use std::sync::Arc;
use worth_relational_contracts::internal_port::ThreadSafeArc;

#[derive(Clone, Debug)]
pub enum PublicationEvidence {
    Canonical(SharedCanonicalCommitEnvelope),
    Current(ThreadSafeArc<CurrentPublicationRoster>),
}

impl PublicationEvidence {
    pub fn canonical(envelope: Arc<CanonicalCommitEnvelope>) -> Self {
        Self::Canonical(SharedCanonicalCommitEnvelope::from_arc(envelope))
    }
}
