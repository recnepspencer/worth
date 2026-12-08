//! Admission of an owned publication waits on the active physical predecessor.
use super::*;
use crate::physical_runtime::durability::PendingPublicationLease;
use crate::physical_runtime::PhysicalMutationPreSealAdmissionDetail as Detail;

/// How often a parked admission re-checks its own cancellation and deadline.
const PREDECESSOR_POLL: std::time::Duration = std::time::Duration::from_millis(20);

/// A pre-effect refusal: the no-effect cause and any admission detail.
pub(super) type AdmissionRefusal = (PhysicalMutationProvenNoEffectCause, Option<Detail>);

impl RecordPublicationDirector {
    pub(super) fn admit_publication_original(
        &self,
        attempt: &PhysicalMutationAttempt,
        ordered_behind_pending: bool,
    ) -> Result<PendingPublicationLease, AdmissionRefusal> {
        loop {
            match self
                .roots
                .root_owner
                .register_pending_publication(attempt.identity())
            {
                Ok(pending) => return Ok(pending),
                Err(PhysicalPublicationAdmissionDenial::ScopeConflict(predecessor))
                    if ordered_behind_pending || attempt.retains_publication_original() =>
                {
                    self.roots.mutations.reach_checkpoint(
                        PhysicalMutationCheckpoint::PublicationAdmissionContended,
                    );
                    self.await_predecessor(attempt, predecessor)?;
                }
                Err(denial) => return Err(refusal(denial)),
            }
        }
    }

    /// Waits for the predecessor's terminal while this original's own
    /// cancellation and deadline stay live; it refuses before any effect.
    fn await_predecessor(
        &self,
        attempt: &PhysicalMutationAttempt,
        predecessor: crate::physical_runtime::PhysicalMutationIdentity,
    ) -> Result<(), AdmissionRefusal> {
        let conflict = (PhysicalMutationProvenNoEffectCause::ScopeConflict, None);
        let Some(original) = self.roots.mutations.publication_predecessor(predecessor) else {
            return Err(conflict);
        };
        let clock = &self.roots.clock;
        loop {
            if let Some(cause) = self.pre_seal_denial(attempt) {
                return Err((cause, None));
            }
            if original.terminal_visible_by(clock, clock.now() + PREDECESSOR_POLL) {
                break;
            }
        }
        // An unresolved original cannot authorize a successor.
        match original.wait() {
            crate::physical_runtime::PhysicalMutationOutcome::Completed(_)
            | crate::physical_runtime::PhysicalMutationOutcome::ProvenNoEffect(_) => Ok(()),
            _ => Err(conflict),
        }
    }
}

fn refusal(denial: PhysicalPublicationAdmissionDenial) -> AdmissionRefusal {
    match denial {
        PhysicalPublicationAdmissionDenial::ScopeConflict(_) => {
            (PhysicalMutationProvenNoEffectCause::ScopeConflict, None)
        }
        PhysicalPublicationAdmissionDenial::Growth(_) => {
            (PhysicalMutationProvenNoEffectCause::RetentionPressure, None)
        }
        PhysicalPublicationAdmissionDenial::ReclaimFenced => (
            PhysicalMutationProvenNoEffectCause::AdmissionDeniedBeforeGroupSeal,
            Some(Detail::PublicationReclaimFenced),
        ),
    }
}
