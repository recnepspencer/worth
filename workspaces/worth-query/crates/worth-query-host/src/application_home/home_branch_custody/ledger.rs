//! The fold of the recorded custody. Records are facts already durable.
use super::import_vocabulary::HomeImportedReview;
use super::occurrences::{HomeMergeOccurrence, MergeOccurrences};
use super::record::CustodyRecord;
use super::undo_history::UndoCustody;
use super::vocabulary::{
    HomeBranchAudit, HomeCommitProvenance, HomeCommitProvenanceKind as Kind, HomePromotionEntry,
    HomePromotionFate as Fate, HomePromotionKey, HomeReviewEntry, HomeReviewId,
    HomeReviewPhase as Phase, HomeReviewSettlement,
};
use super::HomeBranchCustodyDenial as Denial;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use worth_runtime_world::facade::PinId;

mod checkpoint;
mod review;

#[path = "ledger_check.rs"]
mod check;

#[derive(Default)]
pub(super) struct CustodyLedger {
    position: u64,
    digest: [u8; 32],
    reviews: BTreeMap<HomeReviewId, HomeReviewEntry>,
    review_pins: BTreeSet<PinId>,
    requests: HashMap<[u8; 32], HomeReviewId>,
    promotions: HashMap<HomePromotionKey, HomePromotionEntry>,
    promotion_keys: BTreeMap<u64, HomePromotionKey>,
    occurrences: MergeOccurrences,
    imports: Vec<HomeImportedReview>,
    audit: Vec<HomeBranchAudit>,
    audit_prefix: usize,
    audit_cut: u64,
    navigations: BTreeMap<(u64, u64), [u8; 32]>,
    undo_history: UndoCustody,
}

impl CustodyLedger {
    pub(super) const fn position(&self) -> u64 {
        self.position
    }

    pub(super) const fn digest(&self) -> [u8; 32] {
        self.digest
    }

    pub(super) fn review(&self, id: HomeReviewId) -> Result<&HomeReviewEntry, Denial> {
        self.reviews.get(&id).ok_or(Denial::ReviewUnknown)
    }

    /// Every frontier pin a live record names: open reviews' and redo tips'.
    pub(super) fn active_frontier_pins(&self) -> BTreeSet<PinId> {
        self.review_pins
            .iter()
            .copied()
            .chain(self.undo_history.pins())
            .collect()
    }

    pub(super) const fn undo_history(&self) -> &UndoCustody {
        &self.undo_history
    }

    pub(super) fn requested(&self, key: &[u8; 32]) -> Option<&HomeReviewEntry> {
        self.reviews.get(self.requests.get(key)?)
    }

    pub(super) fn promotion(&self, key: HomePromotionKey) -> Result<&HomePromotionEntry, Denial> {
        self.promotions.get(&key).ok_or(Denial::PromotionUnknown)
    }

    /// The key of the promotion allocated at `position`.
    pub(super) fn promotion_at(&self, position: u64) -> Result<HomePromotionKey, Denial> {
        (self.promotion_keys.get(&position).copied()).ok_or(Denial::PromotionUnknown)
    }

    /// Reviews and promotions whose settlement began and whose fate is unknown.
    pub(super) fn settling(&self) -> (Vec<HomeReviewId>, Vec<HomePromotionKey>) {
        let mut reviews: Vec<_> = (self.reviews.values())
            .filter(|entry| entry.phase == Phase::Settling)
            .map(|entry| entry.id)
            .collect();
        reviews.sort_unstable();
        let promotions = (self.promotions.values())
            .filter(|entry| entry.fate == Fate::Settling)
            .map(|entry| entry.key)
            .collect();
        (reviews, promotions)
    }

    pub(super) fn provenance(&self, branch: u64, commit: u64) -> Option<HomeCommitProvenance> {
        self.occurrences.provenance(branch, commit)
    }

    pub(super) fn occurrence(&self, branch: u64, merge: u64) -> Option<HomeMergeOccurrence> {
        self.occurrences.occurrence(branch, merge)
    }

    /// Every merge of `branch` that stands undone: its provenance and its undo.
    pub(super) fn undone_merges(&self, branch: u64) -> Vec<(HomeCommitProvenance, u64)> {
        self.occurrences.undone_merges(branch)
    }

    /// The revision through which `branch`'s history has been read for what
    /// made its commits.
    pub(super) fn reconciled_through(&self, branch: u64) -> u64 {
        self.occurrences.reconciled_through(branch)
    }

    pub(super) fn audit_count(&self) -> usize {
        self.audit_prefix + self.audit.len()
    }

    pub(super) fn audit_tail(&self) -> (usize, u64, &[HomeBranchAudit]) {
        (self.audit_prefix, self.audit_cut, &self.audit)
    }

    #[cfg(test)]
    pub(super) fn audit(&self) -> &[HomeBranchAudit] {
        &self.audit
    }

    /// Every review imported here, in the order they were.
    pub(super) fn imports(&self) -> &[HomeImportedReview] {
        &self.imports
    }

    /// Fold one durable record at the next position.
    pub(super) fn apply(
        &mut self,
        position: u64,
        digest: [u8; 32],
        record: CustodyRecord,
    ) -> Result<(), Denial> {
        if self.position.checked_add(1) != Some(position) {
            return Err(Denial::Malformed);
        }
        self.check(&record)?;
        match record {
            CustodyRecord::ReviewOpened {
                opening,
                frontier_pin,
            } => {
                self.open_review(HomeReviewId(position), opening, frontier_pin);
            }
            CustodyRecord::ReviewImported {
                opening,
                frontier_pin,
                import,
                audit,
            } => {
                let id = HomeReviewId(position);
                self.import_review(id, (opening, frontier_pin), import);
                self.audit.push(audit);
            }
            CustodyRecord::ReviewResolved {
                review,
                conflict,
                choice,
                author,
                ..
            } => {
                let entry = self.advance(review, None)?;
                entry.resolutions.insert(conflict, choice);
                entry.authors.insert(author);
            }
            CustodyRecord::ReviewSealed {
                review,
                digest,
                author,
                ..
            } => {
                let entry = self.advance(review, Some(Phase::Sealed))?;
                entry.digest = Some(digest);
                entry.authors.insert(author);
            }
            CustodyRecord::ReviewSubmitted { review, author, .. } => {
                self.advance(review, Some(Phase::Proposed))?
                    .authors
                    .insert(author);
            }
            CustodyRecord::ReviewMaterialized {
                review,
                candidate,
                digest,
                ..
            } => {
                let entry = self.advance(review, None)?;
                entry.candidate = Some(candidate);
                entry.digest = Some(digest);
                self.review_pins.insert(candidate.frontier_pin);
            }
            CustodyRecord::ReviewCancelled { review, .. } => {
                self.advance(review, Some(Phase::Cancelled))?;
            }
            CustodyRecord::SettlementBegun {
                review,
                key,
                expected_revision,
                approver,
                ..
            } => {
                self.advance(review, Some(Phase::Settling))?.settlement =
                    Some(HomeReviewSettlement {
                        key,
                        approver,
                        expected_revision,
                        landed: None,
                        audit_digest: None,
                    });
            }
            CustodyRecord::SettlementLanded {
                review,
                revision,
                commit,
                audit,
            } => {
                let made = self.landed_review(review, revision, commit)?;
                let audit_digest = Some(super::record::audit_digest(&audit));
                let entry = self.advance(review, Some(Phase::Settled))?;
                if let Some(settlement) = entry.settlement.as_mut() {
                    settlement.landed = Some((revision, commit));
                    settlement.audit_digest = audit_digest;
                }
                self.occurrences.note(made);
                self.audit.push(audit);
            }
            CustodyRecord::SettlementVoided { review } => {
                self.advance(review, Some(Phase::Proposed))?.settlement = None;
            }
            CustodyRecord::PromotionAllocated(intent) => {
                let key = HomePromotionKey(digest);
                self.promotion_keys.insert(position, key);
                let intent = Arc::new(intent);
                let fate = Fate::Allocated;
                let entry = HomePromotionEntry {
                    ordinal: position,
                    key,
                    intent,
                    fate,
                    promoter: None,
                };
                self.promotions.insert(key, entry);
            }
            CustodyRecord::PromotionBegun {
                promotion,
                promoter,
            } => {
                self.settle_promotion(promotion, Fate::Settling)?;
                let key = self.promotion_at(promotion)?;
                if let Some(entry) = self.promotions.get_mut(&key) {
                    entry.promoter = Some(promoter);
                }
            }
            CustodyRecord::PromotionLanded {
                promotion,
                revision,
                commit,
            } => {
                let made = self.landed_promotion(promotion, revision, commit)?;
                self.settle_promotion(promotion, Fate::Settled { revision, commit })?;
                made.into_iter()
                    .for_each(|made| self.occurrences.note(made));
            }
            CustodyRecord::PromotionReleased { promotion } => {
                self.settle_promotion(promotion, Fate::Allocated)?;
            }
            CustodyRecord::PromotionVoided { promotion } => {
                self.settle_promotion(promotion, Fate::NotCommitted)?;
            }
            CustodyRecord::Provenance(made) => self.occurrences.note(made),
            CustodyRecord::ProvenanceReconciled { branch, revision } => {
                self.occurrences.reconcile(branch, revision);
            }
            CustodyRecord::Audit(audit) => self.audit.push(audit),
            CustodyRecord::NavigationAudit {
                incarnation,
                revision,
                audit,
            } => {
                self.navigations
                    .insert((incarnation, revision), super::record::audit_digest(&audit));
                self.audit.push(audit);
            }
            record @ (CustodyRecord::UndoStepRecorded(_)
            | CustodyRecord::RedoTipPinned { .. }
            | CustodyRecord::RedoTipReleased { .. }) => {
                self.undo_history.apply(record);
            }
        }
        self.position = position;
        self.digest = digest;
        Ok(())
    }

    fn settle_promotion(&mut self, promotion: u64, fate: Fate) -> Result<(), Denial> {
        let key = self
            .promotion_keys
            .get(&promotion)
            .ok_or(Denial::PromotionUnknown)?;
        let entry = self
            .promotions
            .get_mut(key)
            .ok_or(Denial::PromotionUnknown)?;
        entry.fate = fate;
        Ok(())
    }

    /// What a landed review's merge commit is: the reviewed source merged into
    /// the target. It is recorded with the landing, in one record.
    fn landed_review(
        &self,
        review: HomeReviewId,
        revision: u64,
        commit: u64,
    ) -> Result<HomeCommitProvenance, Denial> {
        let opening = &self.review(review)?.opening;
        Ok(HomeCommitProvenance {
            branch: opening.target_branch,
            revision,
            commit,
            kind: Kind::Merge,
            origin: opening.source_commit,
        })
    }

    /// What a landed promotion's commit is, where it made one: a target that
    /// already held the fork settles where it was, on a commit not its own.
    fn landed_promotion(
        &self,
        promotion: u64,
        revision: u64,
        commit: u64,
    ) -> Result<Option<HomeCommitProvenance>, Denial> {
        let key = self.promotion_at(promotion)?;
        let intent = &self.promotion(key)?.intent;
        Ok(
            (revision > intent.expected_revision).then_some(HomeCommitProvenance {
                branch: intent.target_branch,
                revision,
                commit,
                kind: Kind::Promote,
                origin: intent.fork_commit,
            }),
        )
    }
}
