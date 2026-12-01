//! The fold of the recorded custody. Records are facts already durable.
use super::record::CustodyRecord;
use super::vocabulary::{
    HomeBranchAudit, HomeCommitProvenance, HomeCommitProvenanceKind as Kind, HomePromotionEntry,
    HomePromotionFate as Fate, HomePromotionKey, HomeReviewEntry, HomeReviewId,
    HomeReviewPhase as Phase, HomeReviewSettlement,
};
use super::HomeBranchCustodyDenial as Denial;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Where one merge into a branch stands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HomeMergeOccurrence {
    Active,
    /// A revert of the merge stands on the branch.
    Undone {
        undo_commit: u64,
    },
    /// The undo was applied again under new identities.
    Reapplied {
        reapply_commit: u64,
    },
}

#[derive(Default)]
pub(super) struct CustodyLedger {
    position: u64,
    digest: [u8; 32],
    reviews: HashMap<HomeReviewId, HomeReviewEntry>,
    requests: HashMap<[u8; 32], HomeReviewId>,
    promotions: HashMap<HomePromotionKey, HomePromotionEntry>,
    promotion_keys: HashMap<u64, HomePromotionKey>,
    provenance: HashMap<(u64, u64), HomeCommitProvenance>,
    /// Each undone merge of a branch, by merge commit, and the commit undoing it.
    undone: BTreeMap<(u64, u64), u64>,
    undoing: HashMap<(u64, u64), u64>,
    reapplied: HashMap<(u64, u64), u64>,
    audit: Vec<HomeBranchAudit>,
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
        self.provenance.get(&(branch, commit)).copied()
    }

    pub(super) fn occurrence(&self, branch: u64, merge: u64) -> Option<HomeMergeOccurrence> {
        let made = self.provenance.get(&(branch, merge))?;
        if !matches!(made.kind, Kind::Merge | Kind::Promote) {
            return None;
        }
        Some(match self.undone.get(&(branch, merge)) {
            Some(&undo_commit) => HomeMergeOccurrence::Undone { undo_commit },
            None => match self.reapplied.get(&(branch, merge)) {
                Some(&reapply_commit) => HomeMergeOccurrence::Reapplied { reapply_commit },
                None => HomeMergeOccurrence::Active,
            },
        })
    }

    /// Every merge of `branch` that stands undone: its provenance and its undo.
    pub(super) fn undone_merges(&self, branch: u64) -> Vec<(HomeCommitProvenance, u64)> {
        (self.undone.range((branch, 0)..=(branch, u64::MAX)))
            .filter_map(|(key, undo)| Some((*self.provenance.get(key)?, *undo)))
            .collect()
    }

    pub(super) fn audit(&self) -> &[HomeBranchAudit] {
        &self.audit
    }

    /// Refuse a record before it is written. `apply` then cannot refuse it.
    pub(super) fn check(&self, record: &CustodyRecord) -> Result<(), Denial> {
        match record {
            CustodyRecord::ReviewOpened(opening) => {
                let sealed = opening.sealed.is_some();
                if !opening.proposer.fits() || sealed != (opening.conflicts == 0) {
                    return Err(Denial::Malformed);
                }
                match self.requests.contains_key(&opening.request_key) {
                    true => Err(Denial::RequestKeyInUse),
                    false => Ok(()),
                }
            }
            CustodyRecord::ReviewResolved {
                review,
                revision,
                conflict,
                ..
            } => {
                let entry = self.at(*review, *revision, &[Phase::Open])?;
                match *conflict < entry.opening.conflicts {
                    true => Ok(()),
                    false => Err(Denial::ConflictUnknown),
                }
            }
            CustodyRecord::ReviewSealed {
                review, revision, ..
            } => {
                let entry = self.at(*review, *revision, &[Phase::Open])?;
                match entry.resolutions.len() == entry.opening.conflicts as usize {
                    true => Ok(()),
                    false => Err(Denial::ConflictsRemain),
                }
            }
            CustodyRecord::ReviewSubmitted { review, revision } => {
                self.at(*review, *revision, &[Phase::Sealed]).map(drop)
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
            CustodyRecord::SettlementLanded { review, .. }
            | CustodyRecord::SettlementVoided { review } => {
                match self.review(*review)?.phase == Phase::Settling {
                    true => Ok(()),
                    false => Err(Denial::Malformed),
                }
            }
            CustodyRecord::PromotionAllocated(intent) => match intent.principal.fits() {
                true => Ok(()),
                false => Err(Denial::Malformed),
            },
            CustodyRecord::PromotionBegun { promotion } => {
                self.promoted(*promotion, &[Fate::Allocated])
            }
            CustodyRecord::PromotionLanded { promotion, .. } => {
                self.promoted(*promotion, &[Fate::Settling])
            }
            CustodyRecord::PromotionVoided { promotion } => {
                self.promoted(*promotion, &[Fate::Allocated, Fate::Settling])
            }
            CustodyRecord::Provenance(made) => {
                match self.provenance.contains_key(&(made.branch, made.commit)) {
                    true => Err(Denial::Malformed),
                    false => Ok(()),
                }
            }
            CustodyRecord::Audit(audit) => match audit.fits() {
                true => Ok(()),
                false => Err(Denial::Malformed),
            },
        }
    }

    /// The review, while it is in one of `phases` at `revision`.
    fn at(
        &self,
        review: HomeReviewId,
        revision: u64,
        phases: &[Phase],
    ) -> Result<&HomeReviewEntry, Denial> {
        let entry = self.review(review)?;
        if entry.revision != revision {
            return Err(Denial::ReviewRevisionMoved {
                current: entry.revision,
            });
        }
        match phases.contains(&entry.phase) {
            true => Ok(entry),
            false => Err(Denial::ReviewPhase(entry.phase)),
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
            CustodyRecord::ReviewOpened(opening) => {
                let id = HomeReviewId(position);
                self.requests.insert(opening.request_key, id);
                let phase = match opening.sealed {
                    Some(_) => Phase::Proposed,
                    None => Phase::Open,
                };
                let entry = HomeReviewEntry {
                    id,
                    phase,
                    revision: 0,
                    resolutions: BTreeMap::new(),
                    digest: opening.sealed,
                    settlement: None,
                    opening: Arc::new(opening),
                };
                self.reviews.insert(id, entry);
            }
            CustodyRecord::ReviewResolved {
                review,
                conflict,
                choice,
                ..
            } => {
                self.advance(review, None)?
                    .resolutions
                    .insert(conflict, choice);
            }
            CustodyRecord::ReviewSealed { review, digest, .. } => {
                self.advance(review, Some(Phase::Sealed))?.digest = Some(digest);
            }
            CustodyRecord::ReviewSubmitted { review, .. } => {
                self.advance(review, Some(Phase::Proposed))?;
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
                    });
            }
            CustodyRecord::SettlementLanded {
                review,
                revision,
                commit,
            } => {
                let entry = self.advance(review, Some(Phase::Settled))?;
                if let Some(settlement) = entry.settlement.as_mut() {
                    settlement.landed = Some((revision, commit));
                }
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
                };
                self.promotions.insert(key, entry);
            }
            CustodyRecord::PromotionBegun { promotion } => {
                self.settle_promotion(promotion, Fate::Settling)?;
            }
            CustodyRecord::PromotionLanded {
                promotion,
                revision,
                commit,
            } => self.settle_promotion(promotion, Fate::Settled { revision, commit })?,
            CustodyRecord::PromotionVoided { promotion } => {
                self.settle_promotion(promotion, Fate::NotCommitted)?;
            }
            CustodyRecord::Provenance(made) => self.note_provenance(made),
            CustodyRecord::Audit(audit) => self.audit.push(audit),
        }
        self.position = position;
        self.digest = digest;
        Ok(())
    }

    fn advance(
        &mut self,
        review: HomeReviewId,
        phase: Option<Phase>,
    ) -> Result<&mut HomeReviewEntry, Denial> {
        let entry = self.reviews.get_mut(&review).ok_or(Denial::ReviewUnknown)?;
        entry.revision = entry.revision.checked_add(1).ok_or(Denial::Malformed)?;
        if let Some(phase) = phase {
            entry.phase = phase;
        }
        Ok(entry)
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

    /// A revert of a standing merge undoes it, and a revert of that undo, or a
    /// reapplication of it, restores it.
    fn note_provenance(&mut self, made: HomeCommitProvenance) {
        let branch = made.branch;
        let origin = (branch, made.origin);
        match made.kind {
            Kind::Revert => match self.undoing.remove(&origin) {
                Some(merge) => {
                    self.undone.remove(&(branch, merge));
                }
                None if self.occurrence(branch, made.origin).is_some()
                    && !self.undone.contains_key(&origin) =>
                {
                    self.undone.insert(origin, made.commit);
                    self.undoing.insert((branch, made.commit), made.origin);
                }
                None => {}
            },
            Kind::Reapply => {
                if let Some(merge) = self.undoing.remove(&origin) {
                    self.undone.remove(&(branch, merge));
                    self.reapplied.insert((branch, merge), made.commit);
                }
            }
            Kind::Merge | Kind::CherryPick | Kind::Promote => {}
        }
        self.provenance.insert((branch, made.commit), made);
    }
}
