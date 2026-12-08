//! Refusing a record before it is written, and knowing one already folded.
//!
//! A record whose fate its request did not learn is written again first by the
//! next request. A caller that then retries it finds it folded already: that is
//! the record's success, never a contradiction.
use super::super::record::CustodyRecord;
use super::super::vocabulary::{
    HomeCommitProvenance, HomePromotionFate as Fate, HomeReviewEntry, HomeReviewId,
    HomeReviewPhase as Phase,
};
use super::super::HomeBranchCustodyDenial as Denial;
use super::CustodyLedger;

#[path = "archive_readmit/bind_audit.rs"]
mod archive_readmit;

impl CustodyLedger {
    /// Refuse a record before it is written. `apply` then cannot refuse it.
    pub(in super::super) fn check(&self, record: &CustodyRecord) -> Result<(), Denial> {
        match record {
            CustodyRecord::ReviewOpened {
                opening,
                frontier_pin,
            } => self.check_opening(opening, frontier_pin),
            CustodyRecord::ReviewImported {
                opening,
                frontier_pin,
                import,
                audit,
            } => {
                let sealed = opening.sealed.is_none_or(|digest| digest == import.digest);
                if !archive_readmit::bind_audit_emission(
                    audit.fits() && audit.refusal.is_none() && !audit.branch.is_empty(),
                    audit.principal == opening.proposer,
                    audit.revision == Some(opening.target_revision),
                ) || !import.resolves(opening.conflicts)
                    || !sealed
                {
                    return Err(Denial::Malformed);
                }
                self.check_opening(opening, frontier_pin)
            }
            CustodyRecord::ReviewResolved {
                review,
                revision,
                conflict,
                author,
                ..
            } => {
                let entry = self.at(*review, *revision, &[Phase::Open])?;
                match (author.fits(), *conflict < entry.opening.conflicts) {
                    (false, _) => Err(Denial::Malformed),
                    (true, true) => Ok(()),
                    (true, false) => Err(Denial::ConflictUnknown),
                }
            }
            CustodyRecord::ReviewSealed {
                review,
                revision,
                author,
                ..
            } => {
                let entry = self.at(*review, *revision, &[Phase::Open])?;
                let resolved = entry.resolutions.len() == entry.opening.conflicts as usize;
                match (author.fits(), resolved) {
                    (false, _) => Err(Denial::Malformed),
                    (true, true) => Ok(()),
                    (true, false) => Err(Denial::ConflictsRemain),
                }
            }
            CustodyRecord::ReviewSubmitted {
                review,
                revision,
                author,
            } => match author.fits() {
                true => self.at(*review, *revision, &[Phase::Sealed]).map(drop),
                false => Err(Denial::Malformed),
            },
            CustodyRecord::ReviewMaterialized {
                review,
                revision,
                candidate,
                ..
            } => {
                let entry = self.at(*review, *revision, &[Phase::Proposed])?;
                if entry.candidate.is_some()
                    || !candidate.fits(&entry.opening)
                    || self
                        .active_frontier_pins()
                        .contains(&candidate.frontier_pin)
                {
                    return Err(Denial::Malformed);
                }
                Ok(())
            }
            CustodyRecord::ReviewCancelled { review, revision } => self
                .at(
                    *review,
                    *revision,
                    &[Phase::Open, Phase::Sealed, Phase::Proposed],
                )
                .map(drop),
            CustodyRecord::SettlementBegun {
                review,
                revision,
                approver,
                ..
            } => match approver.fits() {
                true => self.at(*review, *revision, &[Phase::Proposed]).map(drop),
                false => Err(Denial::Malformed),
            },
            CustodyRecord::SettlementLanded {
                review,
                revision,
                commit,
                audit,
            } => {
                self.settling_review(*review)?;
                let settlement = self
                    .review(*review)?
                    .settlement
                    .as_ref()
                    .ok_or(Denial::Malformed)?;
                if !archive_readmit::bind_audit_emission(
                    audit.fits() && audit.refusal.is_none(),
                    audit.principal == settlement.approver,
                    audit.revision == Some(*revision),
                ) {
                    return Err(Denial::Malformed);
                }
                if self
                    .review(*review)?
                    .candidate
                    .is_some_and(|candidate| candidate.review_branch_head != *commit)
                {
                    return Err(Denial::Malformed);
                }
                let made = self.landed_review(*review, *revision, *commit)?;
                self.consistent(&made)
            }
            CustodyRecord::SettlementVoided { review } => self.settling_review(*review),
            CustodyRecord::PromotionAllocated(intent) => match intent.principal.fits() {
                true => Ok(()),
                false => Err(Denial::Malformed),
            },
            CustodyRecord::PromotionBegun {
                promotion,
                promoter,
            } => match promoter.fits() {
                true => self.promoted(*promotion, &[Fate::Allocated]),
                false => Err(Denial::Malformed),
            },
            CustodyRecord::PromotionLanded {
                promotion,
                revision,
                commit,
            } => {
                self.promoted(*promotion, &[Fate::Settling])?;
                match self.landed_promotion(*promotion, *revision, *commit)? {
                    Some(made) => self.consistent(&made),
                    None => Ok(()),
                }
            }
            CustodyRecord::PromotionReleased { promotion } => {
                self.promoted(*promotion, &[Fate::Settling])
            }
            CustodyRecord::PromotionVoided { promotion } => {
                self.promoted(*promotion, &[Fate::Allocated, Fate::Settling])
            }
            CustodyRecord::Provenance(made) => self.consistent(made),
            CustodyRecord::ProvenanceReconciled { .. } => Ok(()),
            CustodyRecord::Audit(audit) => match audit.fits() {
                true => Ok(()),
                false => Err(Denial::Malformed),
            },
            CustodyRecord::NavigationAudit {
                incarnation,
                revision,
                audit,
            } => {
                if audit.fits()
                    && audit.revision == Some(*revision)
                    && audit.refusal.is_none()
                    && !self.navigations.contains_key(&(*incarnation, *revision))
                {
                    Ok(())
                } else {
                    Err(Denial::Malformed)
                }
            }
            CustodyRecord::RedoTipPinned { tip, .. }
                if self.active_frontier_pins().contains(&tip.frontier_pin) =>
            {
                Err(Denial::Malformed)
            }
            CustodyRecord::UndoStepRecorded(_)
            | CustodyRecord::RedoTipPinned { .. }
            | CustodyRecord::RedoTipReleased { .. } => self.undo_history.check(record),
        }
    }

    fn check_opening(
        &self,
        opening: &super::super::vocabulary::HomeReviewOpening,
        frontier_pin: &worth_runtime_world::facade::PinId,
    ) -> Result<(), Denial> {
        if !opening.proposer.fits()
            || opening.sealed.is_some() != (opening.conflicts == 0)
            || self.active_frontier_pins().contains(frontier_pin)
        {
            return Err(Denial::Malformed);
        }
        match self.requests.contains_key(&opening.request_key) {
            true => Err(Denial::RequestKeyInUse),
            false => Ok(()),
        }
    }

    /// The review, while it is in one of `phases` at `revision`. A settled or
    /// cancelled review is in none.
    pub(super) fn at(
        &self,
        review: HomeReviewId,
        revision: u64,
        phases: &[Phase],
    ) -> Result<&HomeReviewEntry, Denial> {
        let entry = self.review(review)?;
        match admit_at(entry.revision, revision, entry.phase, phases) {
            Ok(()) => Ok(entry),
            Err(Refusal::RevisionMoved { current }) => Err(Denial::ReviewRevisionMoved { current }),
            Err(Refusal::Phase(phase)) => Err(Denial::ReviewPhase(phase)),
        }
    }

    fn promoted(&self, promotion: u64, fates: &[Fate]) -> Result<(), Denial> {
        let key = self
            .promotion_keys
            .get(&promotion)
            .ok_or(Denial::PromotionUnknown)?;
        match fates.contains(&self.promotion(*key)?.fate) {
            true => Ok(()),
            false => Err(Denial::PromotionSettled),
        }
    }

    /// Whether `record` is already folded, exactly as it would fold now.
    pub(in super::super) fn holds(&self, record: &CustodyRecord) -> bool {
        match record {
            CustodyRecord::NavigationAudit {
                incarnation,
                revision,
                audit,
            } => {
                self.navigations.get(&(*incarnation, *revision))
                    == Some(&super::super::record::audit_digest(audit))
            }

            CustodyRecord::ReviewCancelled { review, revision } => {
                self.review(*review).is_ok_and(|entry| {
                    entry.phase == Phase::Cancelled
                        && revision.checked_add(1) == Some(entry.revision)
                })
            }
            CustodyRecord::SettlementLanded {
                review,
                revision,
                commit,
                audit,
            } => self.review(*review).is_ok_and(|entry| {
                entry.phase == Phase::Settled
                    && entry.settlement.as_ref().is_some_and(|settled| {
                        settled.landed == Some((*revision, *commit))
                            && settled.audit_digest
                                == Some(super::super::record::audit_digest(audit))
                    })
            }),
            CustodyRecord::SettlementVoided { review } => self
                .review(*review)
                .is_ok_and(|entry| entry.phase == Phase::Proposed && entry.settlement.is_none()),
            CustodyRecord::PromotionLanded {
                promotion,
                revision,
                commit,
            } => self.fate_is(
                *promotion,
                Fate::Settled {
                    revision: *revision,
                    commit: *commit,
                },
            ),
            CustodyRecord::PromotionReleased { promotion } => {
                self.fate_is(*promotion, Fate::Allocated)
            }
            CustodyRecord::PromotionVoided { promotion } => {
                self.fate_is(*promotion, Fate::NotCommitted)
            }
            CustodyRecord::Provenance(made) => self.occurrences.holds(made),
            CustodyRecord::ProvenanceReconciled { branch, revision } => {
                self.occurrences.reconciled_through(*branch) >= *revision
            }
            CustodyRecord::UndoStepRecorded(_) | CustodyRecord::RedoTipPinned { .. } => {
                self.undo_history.holds(record)
            }
            _ => false,
        }
    }

    fn fate_is(&self, promotion: u64, fate: Fate) -> bool {
        let key = self.promotion_at(promotion);
        key.is_ok_and(|key| self.promotion(key).is_ok_and(|entry| entry.fate == fate))
    }

    fn settling_review(&self, review: HomeReviewId) -> Result<(), Denial> {
        match self.review(review)?.phase == Phase::Settling {
            true => Ok(()),
            false => Err(Denial::Malformed),
        }
    }

    /// A commit is made once: what a record says made it must agree with what
    /// is recorded of it already.
    fn consistent(&self, made: &HomeCommitProvenance) -> Result<(), Denial> {
        match self.occurrences.contradicts(made) {
            true => Err(Denial::Malformed),
            false => Ok(()),
        }
    }
}

use super::super::session_state::{admit_at, ReviewStepRefusal as Refusal};
