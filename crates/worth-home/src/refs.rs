//! Composed publications. All permissions, tag comparisons, names and
//! allocations are decided together on the root receiving the WAL frame.
use super::proposal::Edit;
use super::publish::group::Edits;
use crate::{CommitNote, Error, ForkNote, Home, MergeOptions, Receipt};
use worth_authz::{Ability, BranchProtection};
use worth_id::{BranchId, CommitId};
use worth_relational::{
    admit, branch_slot, require_branch_right, visible_tag, DbRoot, DurabilityPolicy,
    ForkGrantCeiling, ForkOp, Reader, RefOp, RefOrigin, RootDelta, SetSharingOp, Sharing,
    TagFrontierOp, Validity, WriteRecordsOp,
};

/// Edits to publish with a merge or on the current branch head.
#[must_use]
pub struct RefTransaction<'a> {
    home: &'a Home,
    branch: BranchId,
    reader: Reader,
    edits: Vec<Edit>,
}

impl Home {
    /// Bind every edit, including any merge, to the same principal.
    pub fn ref_transaction(&self, branch: BranchId, reader: Reader) -> RefTransaction<'_> {
        RefTransaction {
            home: self,
            branch,
            reader,
            edits: Vec::new(),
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
        let (target, source, _) = proposal.merge_source()?;
        let super::proposal::Operation::Branch(_, issued) = &proposal.operation else {
            return Err(Error::MergePlanChanged);
        };
        let current = super::proposal::Publication::new(intent, &self.edits, false);
        let pair = (target, source);
        let digest = if intent.source_pinned {
            // The disclosed contribution and common frontier also enter the seal.
            let (landing, _) = self.home.review_merge(
                pair,
                issued,
                (self.reader, self.reader.principal()),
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
        let publication = super::proposal::Publication::new(intent, &self.edits, false);
        self.home.review_merge(
            (self.branch, source),
            choices,
            (self.reader, lander),
            &publication,
        )
    }

    /// Open a durable immutable named ref under its declared policy.
    pub fn pin(mut self, name: &str, origin: RefOrigin, protection: BranchProtection) -> Self {
        self.edits
            .push(Edit::Pin(name.to_owned(), origin, protection));
        self
    }

    /// Compare a branch-local slot with its visible value, then point it
    /// at the opening or landed head. None expects an empty slot.
    pub fn tag(mut self, slot: u32, expected: Option<CommitId>, origin: RefOrigin) -> Self {
        self.edits.push(Edit::Tag(slot, expected, origin));
        self
    }

    pub fn set_sharing(mut self, branch: BranchId, sharing: Sharing) -> Self {
        self.edits.push(Edit::Share(branch, sharing));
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
        if options.actor != Some(self.reader.principal()) {
            return Err(Error::Schema("ref transaction actor"));
        }
        let edits = Edits {
            reader: self.reader,
            edits: self.edits,
        };
        self.home.merge_with(
            self.branch,
            source,
            options,
            note,
            (!edits.edits.is_empty()).then_some(edits),
        )
    }

    /// Publish without moving the head. Use BranchHead for pins and tags.
    pub fn preview_publication(
        &self,
        intent: &crate::BranchIntent,
    ) -> Result<(crate::ApprovalProposal, crate::ApprovalReadiness), Error> {
        let publication = super::proposal::Publication::new(intent, &self.edits, true);
        let (landing, readiness) = self.home.review_merge(
            (self.branch, self.branch),
            &Default::default(),
            (self.reader, self.reader.principal()),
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
        if self.edits.is_empty() {
            return Err(Error::Schema("empty ref transaction"));
        }
        if self.edits.iter().any(|edit| {
            matches!(
                edit,
                Edit::Tag(_, _, RefOrigin::LandedCommit) | Edit::Pin(_, RefOrigin::LandedCommit, _)
            )
        }) {
            return Err(Error::Schema("no landed commit"));
        }
        let edits = Edits {
            reader: self.reader,
            edits: self.edits,
        };
        let publication = super::proposal::Publication::new(intent, &edits.edits, true);
        let pass = admit::<WriteRecordsOp>(&self.home.shared.admission)?;
        let lanes = edits.lanes(vec![self.branch]);
        self.home.moved(&pass, &lanes, |root, limits| {
            let branch = self.branch;
            let head = root.reference(branch)?.head;
            let proposal = publication.proposal(
                root.home,
                (branch, branch),
                (head, head),
                &Default::default(),
                None,
            )?;
            let options = MergeOptions {
                actor: Some(self.reader.principal()),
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
                (branch, branch),
                (rows, &Default::default()),
                (&options, None, &proposal),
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
            if let Edit::Pin(_, origin, _) | Edit::Tag(_, _, origin) = edit {
                *origin = RefOrigin::BranchHead;
            }
        }
    }

    pub(crate) fn lanes(&self, mut branches: Vec<BranchId>) -> Vec<BranchId> {
        for edit in &self.edits {
            if let Edit::Share(branch, _) = edit {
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
        let principal = self.reader.principal();
        let mut next = root.next_branch;
        let mut names = std::collections::BTreeSet::new();
        let mut slots = std::collections::BTreeSet::new();
        let mut policies = std::collections::BTreeSet::new();
        let mut landed = None;
        for edit in &self.edits {
            match *edit {
                Edit::Pin(ref name, origin, protection) => {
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
                        (target, branch),
                        Some(protection),
                        (ForkNote::Name(name.clone()), false),
                        Vec::new(),
                    )?;
                    writes.extend(rows);
                    ops.push(RefOp::OpenRef {
                        branch,
                        from: target,
                        origin,
                        durability: DurabilityPolicy::PowerLossDurable,
                        pinned: true,
                        gesture_of: None,
                        ceiling: ForkGrantCeiling::inherit_all(),
                    });
                }
                Edit::Tag(slot, expected, origin) => {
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
                Edit::Share(branch, sharing) => {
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
