//! Composed publications. All permissions, tag comparisons, names and
//! allocations are decided together on the root receiving the WAL frame.
use super::proposal::{Edits, Publication, Route};
use crate::{CommitNote, Error, ForkNote, Home, MergeOptions, Receipt};
use std::sync::Arc;
use worth_authz::{Ability, BranchProtection, PublicationEdit, RefOrigin};
use worth_id::{BranchId, BranchMergePair, CommitId, EntityId, Stamp};
use worth_relational::{
    admit, branch_slot, require_branch_right, visible_tag, DbRoot, DurabilityPolicy,
    ForkGrantCeiling, ForkOp, ReadView, Reader, RefOp, RootDelta, SetSharingOp, Sharing,
    TagFrontierOp, Validity, WriteRecordsOp,
};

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
            },
        }
    }
}
impl RefTransaction<'_> {
    /// Re-seal the issuing proposal with this builder's terms and edits.
    /// Its original choices precede any new answers from this review.
    pub fn check_review(
        &self,
        proposal: &crate::ApprovalProposal,
        intent: &crate::BranchIntent,
        heads: (CommitId, CommitId),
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
    /// Fence the target’s newest disclosed stamp at publication. None expects
    /// absence. Preview binds the expectation without deciding it.
    pub fn expect_stamp(mut self, entity: EntityId, stamp: Option<Stamp>) -> Self {
        self.asked.expected.push((entity, stamp));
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
                }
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
            edits.compose(self.home, root, self.branch, limits, &mut delta)?;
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
impl Edits {
    /// An up-to-date merge lands on the existing target, without a move.
    pub(crate) fn at_current_head(&mut self) {
        for edit in &mut self.edits {
            if let PublicationEdit::Pin { origin, .. } | PublicationEdit::Tag { origin, .. } = edit
            {
                *origin = RefOrigin::BranchHead;
            }
        }
    }
    pub(crate) fn lanes(&self, mut branches: Vec<BranchId>) -> Vec<BranchId> {
        for edit in &self.edits {
            if let PublicationEdit::Share { branch, .. } = edit {
                branches.push(*branch);
            }
        }
        branches
    }

    // The host masks inaccessible branches before planning. Recheck entry
    // against the publication root in case grants changed in the meantime.
    fn enter(
        &self,
        home: &Home,
        root: &DbRoot,
        branch: BranchId,
        limits: &mut Validity,
    ) -> Result<(), Error> {
        let actor = self.reader.on(branch, home.now()?);
        require_branch_right(root, &home.shared.schema, Some(actor), Ability::Enter)?;
        limits.grant(root, actor)
    }
    /// Judge every stated stamp on `root`, which the caller publishes onto
    /// or answers from, so no write lands between the two.
    pub(crate) fn expected_stand(
        &self,
        home: &Home,
        root: &DbRoot,
        target: BranchId,
        limits: &mut Validity,
    ) -> Result<(), Error> {
        if self.expected.is_empty() {
            return Ok(());
        }
        let actor = self.reader.on(target, home.now()?);
        limits.grant(root, actor)?;
        let root = Arc::new(root.clone());
        let view = ReadView::at(home.shared.schema.clone(), root, actor, None)?;
        for &(entity, stamp) in &self.expected {
            if view.stamp(entity)? != stamp {
                return Err(Error::ExpectationFailed { entity });
            }
        }
        Ok(())
    }
    pub(crate) fn compose(
        &self,
        home: &Home,
        root: &DbRoot,
        target: BranchId,
        limits: &mut Validity,
        delta: &mut RootDelta,
    ) -> Result<(), Error> {
        let RootDelta::Transaction { ops, writes, .. } = delta else {
            return Err(Error::Corrupt("incarnation in ref transaction"));
        };
        self.enter(home, root, target, limits)?;
        self.expected_stand(home, root, target, limits)?;
        let principal = self.reader.principal();
        let mut next = root.next_branch;
        let mut names = std::collections::BTreeSet::new();
        let mut slots = std::collections::BTreeSet::new();
        let mut policies = std::collections::BTreeSet::new();
        let mut landed = None;
        for edit in &self.edits {
            match *edit {
                PublicationEdit::Pin {
                    ref name,
                    origin,
                    protection,
                } => {
                    let pass = admit::<ForkOp>(&home.shared.admission)?;
                    pass.clear(target, root.protection(target)?)?;
                    home.require_right(root, (target, Some(principal)), Ability::Fork, limits)?;
                    if let Some((actor, _)) = limits.branch.take() {
                        limits.grant(root, actor)?;
                    }
                    if !names.insert(name) {
                        return Err(Error::NameTaken);
                    }
                    home.admit_protection(protection)?;
                    let branch = BranchId::new(next);
                    next = next
                        .checked_add(1)
                        .ok_or(Error::Corrupt("branch ids exhausted"))?;
                    let rows = super::noted::opening_rows(
                        root,
                        worth_id::BranchTransition {
                            from: target,
                            branch,
                        },
                        Some(protection),
                        (ForkNote::Name(name.clone()), false),
                        Vec::new(),
                    )?;
                    writes.extend(rows);
                    ops.push(RefOp::OpenRef {
                        feature: false,
                        branch,
                        from: target,
                        origin,
                        durability: DurabilityPolicy::PowerLossDurable,
                        pinned: true,
                        gesture_of: None,
                        ceiling: ForkGrantCeiling::inherit_all(),
                    });
                }
                PublicationEdit::Tag {
                    slot,
                    expected,
                    origin,
                } => {
                    admit::<TagFrontierOp>(&home.shared.admission)?;
                    home.admit_tag(root, target, self.reader, origin, limits)?;
                    let tag = branch_slot(target, slot);
                    if !slots.insert(slot) {
                        return Err(Error::TagMoved);
                    }
                    let current = visible_tag(root, target, tag)?;
                    let commit = match origin {
                        RefOrigin::BranchHead => root.reference(target)?.head,
                        RefOrigin::LandedCommit => match landed {
                            Some(id) => id,
                            None => *landed.insert(landing(root, ops)?),
                        },
                    };
                    writes.push(super::tags::tag_write(
                        tag,
                        current,
                        expected,
                        Some(commit),
                    )?);
                }
                PublicationEdit::Share { branch, protection } => {
                    let sharing = protection.map_or(Sharing::Private, Sharing::Shared);
                    admit::<SetSharingOp>(&home.shared.admission)?;
                    if !policies.insert(branch) {
                        return Err(Error::Schema("duplicate sharing update"));
                    }
                    if branch != target {
                        self.enter(home, root, branch, limits)?;
                    }
                    let row = home.sharing_write(root, branch, sharing, Some(principal), limits)?;
                    if let Some((actor, _)) = limits.branch.take() {
                        limits.grant(root, actor)?;
                    }
                    writes.push(row);
                    ops.push(RefOp::SetSharing { branch, sharing });
                }
            }
        }
        Ok(())
    }
}

fn landing(root: &DbRoot, ops: &[RefOp]) -> Result<CommitId, Error> {
    match ops.first() {
        Some(RefOp::PublishCommit(commit)) => commit.landed_id(root),
        Some(RefOp::MoveRef {
            movement: worth_relational::Move::FastForward { to, .. },
            ..
        }) => Ok(*to),
        _ => Err(Error::Schema("no landed commit")),
    }
}
