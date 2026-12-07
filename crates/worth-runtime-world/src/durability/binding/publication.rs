//! One original subject submitted to the attached medium: published, or
//! staged to ride in the Home's next WAL member.
use super::*;
use worth_foundational::facade::DurablePublicationFate;

/// A submission's non-refused answer.
#[derive(Debug)]
pub(crate) enum Submitted {
    Committed(WorldCommittedPublication),
    /// Staged; nothing is durable yet. The same subject stays registered.
    Staged,
}

impl WorldDurableMediumBinding {
    pub(crate) fn publish(
        self: &Arc<Self>,
        subject: &WorldDurableArtifact,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<WorldCommittedPublication, WorldDurablePublicationStop> {
        match self.submit(subject, execution, false)? {
            Submitted::Committed(committed) => Ok(committed),
            Submitted::Staged => Err(WorldDurablePublicationStop::Pending),
        }
    }

    /// Stages `subject` when the medium coalesces it into the Home's next WAL
    /// member; a medium that does not publishes it as `publish` would.
    pub(crate) fn stage(
        self: &Arc<Self>,
        subject: &WorldDurableArtifact,
        execution: &ExecutionRequest<'_, '_>,
    ) -> Result<Submitted, WorldDurablePublicationStop> {
        self.submit(subject, execution, true)
    }

    /// Withdraws a staged `subject` before any publication. `false` leaves
    /// it staged. The journal's flight is claimed, not locked, across the
    /// medium call.
    pub(crate) fn withdraw_staged(&self, subject: &WorldDurableArtifact) -> bool {
        {
            let mut gates = self.gates.lock().unwrap_or_else(|e| e.into_inner());
            let flight = gates.journal(subject.journal());
            if flight.in_caller || flight.barrier.is_some() {
                return false;
            }
            flight.in_caller = true;
        }
        let _claim = FlightCaller {
            binding: self,
            journal: subject.journal(),
        };
        self.medium.withdraw_staged_publication(subject)
    }

    /// Claims `subject`'s journal flight for an occurrence riding in another
    /// owner's WAL member, under the same gates an ordinary submission
    /// passes. The claim lasts until that member's fate settles it. A
    /// checkpoint capture reservation is waited out rather than refused.
    pub(crate) fn claim_follower_flight(
        self: &Arc<Self>,
        subject: &WorldDurableArtifact,
    ) -> Result<FollowerFlightClaim, WorldDurableMediumDenial> {
        let mut gates = self.await_capture_release();
        if gates.capture_reserved || gates.home_binding_reserved {
            return Err(WorldDurableMediumDenial::PublicationBusy);
        }
        let flight = gates.journal(subject.journal());
        if flight.barrier.is_some() {
            return Err(WorldDurableMediumDenial::PublicationUnresolved);
        }
        if flight.in_caller
            || flight.follower_receipt_pending
            || flight
                .subject
                .as_ref()
                .is_some_and(|original| !original.same_subject(subject))
        {
            return Err(WorldDurableMediumDenial::PublicationBusy);
        }
        flight.subject = Some(subject.clone());
        flight.in_caller = true;
        Ok(FollowerFlightClaim {
            binding: self.clone(),
            subject: subject.clone(),
            settled: false,
        })
    }

    pub(crate) fn scope_occurrence_follower(
        &self,
        follower: Arc<dyn crate::durability::WorldOccurrenceFollower>,
    ) -> Option<crate::durability::WorldOccurrenceFollowerScope> {
        self.medium.scope_occurrence_follower(follower)
    }

    pub(crate) fn scope_head_move_follower(
        &self,
        journal: worth_foundational::facade::WorldDurableJournal,
        follower: Arc<dyn crate::head_move::WorldHeadMoveFollower>,
    ) -> Option<crate::head_move::HeadMoveFollowerScope> {
        self.medium.scope_head_move_follower(journal, follower)
    }

    pub(crate) fn requires_occurrence_follower(&self) -> bool {
        self.medium.requires_occurrence_follower()
    }

    pub(super) fn submit(
        self: &Arc<Self>,
        subject: &WorldDurableArtifact,
        execution: &ExecutionRequest<'_, '_>,
        stage: bool,
    ) -> Result<Submitted, WorldDurablePublicationStop> {
        {
            let mut gates = self.gates.lock().unwrap_or_else(|e| e.into_inner());
            if gates.capture_reserved || gates.home_binding_reserved {
                return Err(WorldDurablePublicationStop::Busy);
            }
            let flight = gates.journal(subject.journal());
            if let Some(barrier) = flight.barrier {
                let evidence_required = matches!(barrier, PublicationBarrier::EvidenceRequired);
                let same_subject = flight
                    .subject
                    .as_ref()
                    .is_some_and(|original| original.same_subject(subject));
                if !same_subject {
                    return Err(WorldDurablePublicationStop::BlockedByPriorBarrier {
                        evidence_required,
                    });
                }
                return Err(if evidence_required {
                    WorldDurablePublicationStop::EvidenceRequired
                } else {
                    WorldDurablePublicationStop::Unresolved
                });
            }
            if flight.in_caller {
                return Err(WorldDurablePublicationStop::Busy);
            }
            match &flight.subject {
                Some(original) if !original.same_subject(subject) => {
                    return Err(WorldDurablePublicationStop::Busy)
                }
                Some(_) => {}
                None => flight.subject = Some(subject.clone()),
            }
            flight.in_caller = true;
        }
        let mut guard = PublicationUnwind {
            binding: self.clone(),
            subject: subject.clone(),
            armed: true,
        };
        // No gate or product-reference lock is held over the adapter call.
        let observation = if stage {
            self.medium.stage_publication(subject, execution)
        } else {
            self.medium.advance_publication(subject, execution)
        };
        let result = {
            let mut gates = self.gates.lock().unwrap_or_else(|e| e.into_inner());
            let flight = gates.journal(subject.journal());
            flight.in_caller = false;
            match observation {
                WorldPublicationObservation::Pending => Err(WorldDurablePublicationStop::Pending),
                // The medium holds the staged subject itself; observing it
                // again answers its real fate. The journal flight is free for
                // the next subject, which the medium orders after it.
                WorldPublicationObservation::Staged if stage => {
                    flight.follower_receipt_pending = false;
                    flight.subject = None;
                    Ok(Submitted::Staged)
                }
                WorldPublicationObservation::Staged => Err(WorldDurablePublicationStop::Pending),
                WorldPublicationObservation::EvidenceRequired => {
                    flight.barrier = Some(PublicationBarrier::EvidenceRequired);
                    Err(WorldDurablePublicationStop::EvidenceRequired)
                }
                WorldPublicationObservation::Finished(completion) => {
                    flight.follower_receipt_pending = false;
                    let (fate, location) = completion.into_parts();
                    match fate {
                        DurablePublicationFate::Committed => {
                            let (journal, position, digest) = location
                                .expect("committed constructor retains its actual location");
                            let position = position.get();
                            if journal != subject.journal() {
                                flight.barrier = Some(PublicationBarrier::PhysicalIndeterminate);
                                Err(WorldDurablePublicationStop::Unresolved)
                            } else {
                                match committed::matches_digest(subject, digest, execution) {
                                    Ok(true) => {
                                        let original = flight
                                            .subject
                                            .take()
                                            .expect("registered original publication");
                                        self.record_frontier(&original, position, &digest);
                                        Ok(Submitted::Committed(WorldCommittedPublication::new(
                                            original, position, digest,
                                        )))
                                    }
                                    Ok(false) => {
                                        flight.barrier =
                                            Some(PublicationBarrier::PhysicalIndeterminate);
                                        Err(WorldDurablePublicationStop::Unresolved)
                                    }
                                    Err(_) => {
                                        flight.barrier = Some(PublicationBarrier::EvidenceRequired);
                                        Err(WorldDurablePublicationStop::EvidenceRequired)
                                    }
                                }
                            }
                        }
                        DurablePublicationFate::ProvenNoEffect { detail } => {
                            flight.subject = None;
                            Err(WorldDurablePublicationStop::Refused(
                                WorldPublicationRefusal::new(subject.clone(), detail),
                            ))
                        }
                        DurablePublicationFate::Indeterminate { detail: _ } => {
                            flight.barrier = Some(PublicationBarrier::PhysicalIndeterminate);
                            Err(WorldDurablePublicationStop::Unresolved)
                        }
                    }
                }
            }
        };
        guard.armed = false;
        result
    }
}
/// Clears a journal flight's caller claim when dropped.
struct FlightCaller<'binding> {
    binding: &'binding WorldDurableMediumBinding,
    journal: worth_foundational::facade::WorldDurableJournal,
}
impl Drop for FlightCaller<'_> {
    fn drop(&mut self) {
        let mut gates = self.binding.gates.lock().unwrap_or_else(|e| e.into_inner());
        gates.journal(self.journal).in_caller = false;
    }
}

/// An occurrence's journal flight, claimed while it rides in another owner's
/// WAL member. Settling it records that member's fate; dropping it unsettled
/// leaves the journal behind a recovery barrier.
#[derive(Debug)]
pub(crate) struct FollowerFlightClaim {
    binding: Arc<WorldDurableMediumBinding>,
    subject: WorldDurableArtifact,
    settled: bool,
}
impl FollowerFlightClaim {
    /// A committed subject stays registered until World takes its receipt
    /// through the ordinary publication of the same subject.
    pub(crate) fn settle(mut self, fate: crate::durability::WorldOccurrenceFollowerFate) {
        use crate::durability::WorldOccurrenceFollowerFate as Fate;
        self.settled = true;
        let mut gates = self.binding.gates.lock().unwrap_or_else(|e| e.into_inner());
        let flight = gates.journal(self.subject.journal());
        flight.in_caller = false;
        match fate {
            Fate::Committed => flight.follower_receipt_pending = true,
            Fate::Declined | Fate::ProvenNoEffect => flight.subject = None,
            Fate::Unresolved => flight.barrier = Some(PublicationBarrier::PhysicalIndeterminate),
        }
    }
}
impl Drop for FollowerFlightClaim {
    fn drop(&mut self) {
        if !self.settled {
            let mut gates = self.binding.gates.lock().unwrap_or_else(|e| e.into_inner());
            let flight = gates.journal(self.subject.journal());
            flight.barrier = Some(PublicationBarrier::PhysicalIndeterminate);
            flight.in_caller = false;
        }
    }
}

struct PublicationUnwind {
    binding: Arc<WorldDurableMediumBinding>,
    subject: WorldDurableArtifact,
    armed: bool,
}
impl Drop for PublicationUnwind {
    fn drop(&mut self) {
        if self.armed {
            let mut gates = self.binding.gates.lock().unwrap_or_else(|e| e.into_inner());
            let flight = gates.journal(self.subject.journal());
            flight.barrier = Some(PublicationBarrier::PhysicalIndeterminate);
            flight.in_caller = false;
        }
    }
}
