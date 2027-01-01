//! Composed publications. All permissions, tag comparisons, names and
//! allocations are decided together on the root receiving the WAL frame.
mod compose;

use super::proposal::{Edits, Publication, Route};
use crate::{CommitNote, Error, Home, MergeOptions, Receipt};
use worth_authz::{BranchProtection, PublicationEdit, RefOrigin};
use worth_exec::Work;
use worth_id::{BranchId, BranchMergePair, CommitId, EntityId, Stamp};
use worth_relational::{admit, Reader, RootDelta, Sharing, WriteRecordsOp};

/// Edits to publish with a merge or on the current branch head.
#[must_use]
pub struct RefTransaction<'a> {
    pub(crate) home: &'a Home,
    pub(crate) branch: BranchId,
    pub(crate) asked: Edits,
}

impl Home {
    /// Bind every edit, including any merge, to the same principal.
    pub fn ref_transaction(&self, branch: BranchId, reader: Reader) -> RefTransaction<'_> {
        RefTransaction {
            home: self,
            branch,
            asked: Edits {
                reader,
                edits: Vec::new(),
                expected: Vec::new(),
                effects: Vec::new(),
                commit_writes: Vec::new(),
            },
        }
    }
}

/// The publication edits of a review, bound to its original target and open home.
/// Keeping a review alive must not extend the lifetime of that home.
pub struct ReviewedRefs {
    home: std::sync::Weak<crate::Shared>,
    branch: BranchId,
    asked: Edits,
}

impl ReviewedRefs {
    pub fn on<'a>(&self, home: &'a Home) -> Result<RefTransaction<'a>, Error> {
        if !self.home.ptr_eq(&std::sync::Arc::downgrade(&home.shared)) {
            return Err(Error::MergePlanChanged);
        }
        Ok(RefTransaction {
            home,
            branch: self.branch,
            asked: self.asked.clone(),
        })
    }
}

impl RefTransaction<'_> {
    pub fn reviewed_refs(&self) -> ReviewedRefs {
        ReviewedRefs {
            home: std::sync::Arc::downgrade(&self.home.shared),
            branch: self.branch,
            asked: self.asked.clone(),
        }
    }

    /// Require the dispatch question on the privately spliced candidate.
    pub fn require_effect(mut self, fence: worth_relational::EffectFence) -> Self {
        self.asked.effects.push(fence);
        self
    }

    /// Re-seal the issuing proposal with this builder's terms and edits.
    /// Its original choices precede any new answers from this review.
    pub fn check_review(
        &self,
        proposal: &crate::ApprovalProposal,
        intent: &crate::BranchIntent,
        heads: (CommitId, CommitId),
        work: &Work,
    ) -> Result<(), Error> {
        let (pair, _) = proposal.merge_source()?;
        let super::proposal::Operation::Branch(_, issued) = &proposal.operation else {
            return Err(Error::MergePlanChanged);
        };
        let current = Publication::new(intent, Some(&self.asked), Route::Merge(None));
        let digest = if intent.source_pinned {
            // The disclosed contribution and common frontier also enter the seal.
            let (landing, _) = self.home.review_merge(
                pair,
                issued,
                (self.asked.reader, self.asked.reader.principal()),
                &current,
                work,
            )?;
            landing.preview.proposal.digest()
        } else {
            current
                .proposal(self.home.home_id(), pair, heads, issued, None)?
                .digest()
        };
        if digest != proposal.digest() {
            return Err(Error::MergePlanChanged);
        }
        Ok(())
    }

    pub fn review_merge(
        &self,
        source: BranchId,
        choices: &worth_relational::Resolutions,
        lander: worth_id::EntityId,
        intent: &crate::BranchIntent,
        work: &Work,
    ) -> Result<(crate::MergeLanding, crate::ApprovalReadiness), Error> {
        let publication = Publication::new(intent, Some(&self.asked), Route::Merge(None));
        self.home.review_merge(
            BranchMergePair {
                target: self.branch,
                source,
            },
            choices,
            (self.asked.reader, lander),
            &publication,
            work,
        )
    }

    /// Open a durable immutable named ref under its declared policy.
    pub fn pin(mut self, name: &str, origin: RefOrigin, protection: BranchProtection) -> Self {
        self.asked.edits.push(PublicationEdit::Pin {
            name: name.to_owned(),
            origin,
            protection,
        });
        self
    }

    /// Compare a branch-local slot with its visible value, then point it
    /// at the opening or landed head. None expects an empty slot.
    pub fn tag(mut self, slot: u32, expected: Option<CommitId>, origin: RefOrigin) -> Self {
        self.asked.edits.push(PublicationEdit::Tag {
            slot,
            expected,
            origin,
        });
        self
    }

    pub fn set_sharing(mut self, branch: BranchId, sharing: Sharing) -> Self {
        let protection = match sharing {
            Sharing::Private => None,
            Sharing::Shared(protection) => Some(protection),
        };
        self.asked
            .edits
            .push(PublicationEdit::Share { branch, protection });
        self
    }

    /// Close `source` atomically in the same publication that merges it into
    /// this transaction's target branch, checking `Delete` authority inside
    /// the merge's governance fence.
    pub fn close_merged_source(mut self, source: BranchId) -> Self {
        self.asked.edits.push(PublicationEdit::CloseMergedSource {
            source,
            merged_into: self.branch,
        });
        self
    }

    /// Fence the target's newest disclosed stamp at publication. None expects
    /// absence. Preview binds the expectation without deciding it.
    pub fn expect_stamp(mut self, entity: EntityId, stamp: Option<Stamp>) -> Self {
        self.asked.expected.push((entity, stamp));
        self
    }

    /// Attach home-owned record writes computed on the exact publication root
    /// and landed commit, emitted in the same atomic WAL frame.
    pub fn with_commit_write(mut self, write: crate::proposal::PublicationWrite) -> Self {
        self.asked.commit_writes.push(write);
        self
    }

    /// Publish with a governed merge. Even without an expected digest a
    /// composed merge fences the source it may simultaneously freeze.
    pub fn merge(
        self,
        source: BranchId,
        options: &MergeOptions,
        note: Option<CommitNote<'_>>,
    ) -> Result<Receipt, Error> {
        if options.actor != Some(self.asked.reader.principal()) {
            return Err(Error::Schema("ref transaction actor"));
        }
        self.home
            .merge_with(self.branch, source, options, note, Some(self.asked))
    }

    /// Publish without moving the head. Use BranchHead for pins and tags.
    pub fn preview_publication(
        &self,
        intent: &crate::BranchIntent,
        work: &Work,
    ) -> Result<(crate::ApprovalProposal, crate::ApprovalReadiness), Error> {
        let publication = Publication::new(intent, Some(&self.asked), Route::Refs);
        let (landing, readiness) = self.home.review_merge(
            BranchMergePair {
                target: self.branch,
                source: self.branch,
            },
            &Default::default(),
            (self.asked.reader, self.asked.reader.principal()),
            &publication,
            work,
        )?;
        Ok((landing.preview.proposal, readiness))
    }

    pub fn publish(
        self,
        intent: &crate::BranchIntent,
        expected: Option<worth_merge::ApprovalDigest>,
        proof: Option<&worth_authz::FreshAuthProof>,
    ) -> Result<Receipt, Error> {
        let edits = self.asked;
        if edits.edits.is_empty() {
            return Err(Error::Schema("empty ref transaction"));
        }
        if edits.edits.iter().any(|edit| {
            matches!(
                edit,
                PublicationEdit::Tag {
                    origin: RefOrigin::LandedCommit,
                    ..
                } | PublicationEdit::Pin {
                    origin: RefOrigin::LandedCommit,
                    ..
                } | PublicationEdit::CloseMergedSource { .. }
            )
        }) {
            return Err(Error::Schema("no landed commit"));
        }
        let publication = Publication::new(intent, Some(&edits), Route::Refs);
        let pass = admit::<WriteRecordsOp>(&self.home.shared.admission)?;
        let lanes = edits.lanes(vec![self.branch]);
        self.home.moved(&pass, &lanes, |root, limits| {
            let branch = self.branch;
            let pair = BranchMergePair {
                target: branch,
                source: branch,
            };
            limits.publication = Some((branch, Some(edits.reader.principal())));
            let head = root.reference(branch)?.head;
            let proposal =
                publication.proposal(root.home, pair, (head, head), &Default::default(), None)?;
            let options = MergeOptions {
                actor: Some(edits.reader.principal()),
                intent: intent.clone(),
                proof,
                expected,
                ..Default::default()
            };
            let mut delta = RootDelta::transaction(Vec::new(), Vec::new());
            edits.compose(self.home, root, (self.branch, None), limits, &mut delta)?;
            if expected.is_some_and(|digest| digest != proposal.digest()) {
                return Err(Error::MergePlanChanged);
            }
            let rows = &root.head(branch)?.snapshot.rows;
            let spend = self.home.admit_on_head(
                root,
                pair,
                (rows, &Default::default(), &Default::default()),
                crate::merge_gate::HeadReview {
                    options: &options,
                    advance: None,
                    proposal: &proposal,
                },
                limits,
            )?;
            if let RootDelta::Transaction { writes, .. } = &mut delta {
                writes.extend(spend);
            }
            Ok(delta)
        })
    }
}
