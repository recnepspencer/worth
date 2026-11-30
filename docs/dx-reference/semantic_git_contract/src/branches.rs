//! Branch, history and merge operations reached from a Home or Session.

use crate::{
    BranchName, Edit, Fork, ForkSpec, HistoryRefValue, IdempotencyKey, InstallableProgram,
    MergeAbility, MergeDenial, MergeProposal, ProductName, ProductRevision, Promotable,
    PromotionFate, PromotionKey, PromotionSettlement, ProposalId, ProposeOutcome, ReviewDigest,
    ReviewPacket, Session,
};
use std::convert::Infallible;
use std::marker::PhantomData;

/// Branches of an installed Home, before any principal acts.
pub struct HomeBranches<'home, P: InstallableProgram> {
    issued: Infallible,
    home: PhantomData<&'home P>,
}

/// Branch operations under one principal.
pub struct SessionBranches<'session, P: InstallableProgram> {
    issued: Infallible,
    session: PhantomData<&'session Session<'session, P>>,
}

/// A session narrowed to one branch.
pub struct BranchSession<'session, P: InstallableProgram> {
    issued: Infallible,
    session: PhantomData<&'session Session<'session, P>>,
}

/// A product or a branch of one.
pub struct ProductBranch<P: InstallableProgram> {
    _issued: Infallible,
    program: PhantomData<P>,
}

/// An observed head. Its revision is the expected-head check of later writes.
pub struct ProductHead {
    pub revision: ProductRevision,
    _issued: Infallible,
}

/// Rules checked where a protected head moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BranchProtection {
    direct_writes: bool,
    deletion: bool,
    merge_ability: bool,
}

impl BranchProtection {
    pub const fn protected() -> Self {
        Self {
            direct_writes: true,
            deletion: true,
            merge_ability: false,
        }
    }

    pub const fn forbid_direct_writes(mut self) -> Self {
        self.direct_writes = false;
        self
    }

    pub const fn forbid_delete(mut self) -> Self {
        self.deletion = false;
        self
    }

    pub fn require_merge_ability<A: MergeAbility>(mut self, _ability: A) -> Self {
        self.merge_ability = true;
        self
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MergeOptions {
    _private: (),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CherryPickOptions {
    _private: (),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RevertOptions {
    _private: (),
}

/// Which parent a commit's patch is taken against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CherryPickParent {
    Single,
    Mainline,
    Source,
}

/// What a merge would produce, without producing it.
pub struct MergePreview<Schema> {
    _issued: Infallible,
    schema: PhantomData<Schema>,
}

pub struct Diff {
    issued: Infallible,
}

pub struct DiffPage {
    _issued: Infallible,
}

/// Where a page ended.
pub struct DiffCursor {
    _issued: Infallible,
}

impl Diff {
    pub fn page(&self, _after: Option<DiffCursor>, _limit: usize) -> Result<DiffPage, MergeDenial> {
        match self.issued {}
    }
}

/// A settled cherry-pick or revert.
pub struct CommitSettlement {
    issued: Infallible,
}

impl CommitSettlement {
    pub fn settled_revision(&self) -> ProductRevision {
        match self.issued {}
    }
}

impl<P: InstallableProgram> HomeBranches<'_, P> {
    pub fn product(&self, _name: &ProductName) -> Result<ProductBranch<P>, MergeDenial> {
        match self.issued {}
    }
}

impl<P: InstallableProgram> BranchSession<'_, P> {
    pub fn mutate<E: Edit<P>>(&self, _edit: E, _key: IdempotencyKey) -> Result<(), MergeDenial> {
        match self.issued {}
    }
}

/// Observation and branch administration.
impl<P: InstallableProgram> SessionBranches<'_, P> {
    pub fn fork_environment<Posture>(
        &self,
        _spec: ForkSpec<Posture>,
    ) -> Result<Fork<P, Posture, Promotable>, MergeDenial> {
        match self.issued {}
    }

    pub fn set_protection(
        &self,
        _branch: &ProductBranch<P>,
        _protection: BranchProtection,
    ) -> Result<(), MergeDenial> {
        match self.issued {}
    }

    pub fn observe(&self, _branch: &ProductBranch<P>) -> Result<ProductHead, MergeDenial> {
        match self.issued {}
    }

    pub fn disclose_head(
        &self,
        _branch: &ProductBranch<P>,
        _head: &ProductHead,
    ) -> Result<HistoryRefValue, MergeDenial> {
        match self.issued {}
    }

    pub fn create_branch(
        &self,
        _from: &ProductBranch<P>,
        _name: BranchName,
        _expected: ProductRevision,
    ) -> Result<ProductBranch<P>, MergeDenial> {
        match self.issued {}
    }

    pub fn diff(
        &self,
        _from: &HistoryRefValue,
        _to: &HistoryRefValue,
    ) -> Result<Diff, MergeDenial> {
        match self.issued {}
    }
}

/// Proposal, review and settlement.
impl<P: InstallableProgram> SessionBranches<'_, P> {
    pub fn preview_merge(
        &self,
        _into: &ProductBranch<P>,
        _from: &ProductBranch<P>,
    ) -> Result<MergePreview<P::Schema>, MergeDenial> {
        match self.issued {}
    }

    /// Prepare a merge. This never moves the target.
    pub fn propose_merge(
        &self,
        _into: &ProductBranch<P>,
        _expected: ProductRevision,
        _from: &ProductBranch<P>,
        _options: MergeOptions,
        _key: IdempotencyKey,
    ) -> Result<ProposeOutcome<P::Schema>, MergeDenial> {
        match self.issued {}
    }

    pub fn review_packet(&self, _proposal: ProposalId) -> Result<ReviewPacket, MergeDenial> {
        match self.issued {}
    }

    /// Settle exactly the reviewed digest onto the expected head. A refusal
    /// returns the proposal.
    pub fn approve_merge(
        &self,
        _into: &ProductBranch<P>,
        _proposal: ProposalId,
        _reviewed: ReviewDigest,
        _expected: ProductRevision,
        _key: IdempotencyKey,
    ) -> Result<ProductRevision, (MergeProposal<P::Schema>, MergeDenial)> {
        match self.issued {}
    }

    pub fn cherry_pick(
        &self,
        _onto: &ProductBranch<P>,
        _expected: ProductRevision,
        _commit: &HistoryRefValue,
        _parent: CherryPickParent,
        _options: CherryPickOptions,
        _key: IdempotencyKey,
    ) -> Result<CommitSettlement, MergeDenial> {
        match self.issued {}
    }

    /// Publish a compensating commit. History is never rewritten.
    pub fn revert_commit(
        &self,
        _on: &ProductBranch<P>,
        _expected: ProductRevision,
        _commit: &HistoryRefValue,
        _parent: CherryPickParent,
        _options: RevertOptions,
        _key: IdempotencyKey,
    ) -> Result<CommitSettlement, MergeDenial> {
        match self.issued {}
    }
}

/// Promotion of a fork's changes into this Home.
impl<P: InstallableProgram> SessionBranches<'_, P> {
    pub fn allocate_promotion_key<Posture>(
        &self,
        _fork: &Fork<P, Posture, Promotable>,
        _into: &ProductName,
        _expected: ProductRevision,
    ) -> Result<PromotionKey, MergeDenial> {
        match self.issued {}
    }

    pub fn promote_from_fork<Posture>(
        &self,
        _fork: &Fork<P, Posture, Promotable>,
        _into: &ProductName,
        _expected: ProductRevision,
        _options: MergeOptions,
        _key: PromotionKey,
    ) -> Result<PromotionSettlement, MergeDenial> {
        match self.issued {}
    }

    /// Read the recorded fate. Needs only the destination, so it still works
    /// after the fork is gone.
    pub fn recover_promotion(&self, _key: PromotionKey) -> Result<PromotionFate, MergeDenial> {
        match self.issued {}
    }
}
