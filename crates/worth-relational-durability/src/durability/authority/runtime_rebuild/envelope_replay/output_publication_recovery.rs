//! Tail replay re-admits a commit's recorded output publication.
//!
//! A live required-output publication is admitted under application authority
//! that recovery does not hold. What tail replay must reproduce from it
//! follows from what the durable envelope records: the canonical output
//! publication, and the source scopes its current ownership was selected by.
//! Replay installs the recorded publication into the replayed candidate in
//! place of the live installation, so ownership completion derives (and
//! consumes) exactly the recorded record allocations. Envelope parity then
//! binds every replayed ownership row to the durable one, so a recorded
//! publication grants nothing its durable commit did not already publish.
use std::sync::Arc;
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::required_output_origin::{
    CanonicalAuthoredRestoration, CanonicalAuthoredRetirement, CanonicalCoupledAuthoredPublication,
    CanonicalCoupledAuthoredSources, CanonicalProducerRetirement, CanonicalRequiredOutputOrigin,
};
use worth_relational_branch::internal_port::history::data::canonical_commit_envelope::{
    CanonicalCommitEnvelopeBody, CanonicalCommitEnvelopeBodyFieldsPort as _,
};
use worth_relational_branch::internal_port::history::data::required_output_positions::RequiredOutputPublicationPositions;
use worth_relational_contracts::internal_port::identity::data::record_ids::EntityId;
use worth_relational_contracts::internal_port::transactions::data::primitives::RecordRef;

/// The output publication one durable commit recorded, for its replay only.
#[derive(Debug)]
pub struct RecordedOutputPublication {
    origin: Option<Arc<CanonicalRequiredOutputOrigin>>,
    coupled: Option<Arc<CanonicalCoupledAuthoredPublication>>,
    authored_retirement: Option<Arc<CanonicalAuthoredRetirement>>,
    authored_restoration: Option<Arc<CanonicalAuthoredRestoration>>,
    producer_retirement: Option<Arc<CanonicalProducerRetirement>>,
}

impl RecordedOutputPublication {
    /// The publication `durable` records, or `None` when it published none.
    pub fn recorded_by(durable: &CanonicalCommitEnvelopeBody) -> Option<Self> {
        let recorded = Self {
            origin: durable.owner_required_output_origin().clone(),
            coupled: durable.owner_coupled_authored_publication().clone(),
            authored_retirement: durable.owner_authored_cascade_retirement().clone(),
            authored_restoration: durable.owner_authored_cascade_restoration().clone(),
            producer_retirement: durable.owner_producer_cascade_retirement().clone(),
        };
        (recorded.origin.is_some()
            || recorded.coupled.is_some()
            || recorded.authored_retirement.is_some()
            || recorded.authored_restoration.is_some())
        .then_some(recorded)
    }

    /// A coupled publication admits sources only when they predate it.
    pub fn is_coupled(&self) -> bool {
        self.coupled.is_some()
    }

    /// The source scopes the live admission selected current ownership by.
    /// Each recorded shape has exactly one admitted publication form.
    pub fn ownership_seeds(&self, into: &mut Vec<RecordRef>) {
        let mut seed = |scope: EntityId| into.push(RecordRef::Entity(scope));
        if let Some(coupled) = &self.coupled {
            // A decoded coupled header always names its authored prefix source;
            // a corrupt one selects less and fails replay's allocation parity.
            if let Some(subject) = coupled_subject(&coupled.sources) {
                seed(subject);
            }
            // Every participant is an owned Birth or Preserve part.
            for part in &coupled.participants {
                seed(part.origin.meaning.source_scope);
            }
        } else if let Some(restoration) = &self.authored_restoration {
            // Restoration selects the retired publications' original scopes.
            for restored in &restoration.publications {
                let scope = restored.meaning.source_scope;
                seed(
                    restoration
                        .entities
                        .iter()
                        .find(|(_, target)| *target == scope)
                        .map_or(scope, |(original, _)| *original),
                );
            }
        } else if let Some(retirement) = &self.authored_retirement {
            seed(retirement.anchor);
            for (anchor, _) in &retirement.co_anchors {
                seed(*anchor);
            }
        } else if let Some(origin) = &self.origin {
            seed(origin.meaning.source_scope);
        }
    }

    /// Install the recorded publication into the replayed candidate, which
    /// replay never admits one into itself. Like any root readmitted from its
    /// original envelope, the replayed root resolves its route positions from
    /// canonical history rather than from a warm selector.
    pub fn install(
        &self,
        candidate: &mut CanonicalCommitEnvelopeBody,
    ) -> RequiredOutputPublicationPositions {
        *candidate.owner_required_output_origin_mut() = self.origin.clone();
        *candidate.owner_coupled_authored_publication_mut() = self.coupled.clone();
        *candidate.owner_authored_cascade_retirement_mut() = self.authored_retirement.clone();
        *candidate.owner_authored_cascade_restoration_mut() = self.authored_restoration.clone();
        *candidate.owner_producer_cascade_retirement_mut() = self.producer_retirement.clone();
        RequiredOutputPublicationPositions::unresolved_at(candidate.commit.commit_id)
    }
}

/// The authored prefix source a coupled group was admitted under.
fn coupled_subject(sources: &CanonicalCoupledAuthoredSources) -> Option<EntityId> {
    match sources {
        CanonicalCoupledAuthoredSources::Edit { sources }
        | CanonicalCoupledAuthoredSources::MemberEditRetirement { sources, .. }
        | CanonicalCoupledAuthoredSources::MemberEditRestoration { sources, .. } => {
            sources.first().copied()
        }
        CanonicalCoupledAuthoredSources::Retirement { prefix, .. } => Some(prefix.anchor),
        CanonicalCoupledAuthoredSources::Restoration { prefix, .. } => Some(prefix.original_anchor),
    }
}
