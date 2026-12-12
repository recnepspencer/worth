//! Immutable identity of a one-merge rollback. The reference itself holds
//! the proposed head. Its first movement completes preparation, and only
//! the target landing can fill in the receipt.

use super::{BranchRef, CommitGraph, CommitNode, Resolutions};
use crate::Error;
use std::sync::Arc;
use worth_authz::PurposeId;
use worth_id::{BranchId, CommitId, EntityId, HomeId};
use worth_merge::MergePlanDigest;
use worth_value::{
    ColumnReader, ColumnWriter, Error as ValueError, TypeFingerprint, WorthBinaryValue,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Rollback {
    pub(crate) merged: CommitId,
    pub(crate) parent: CommitId,
    pub(crate) target: BranchId,
    pub(crate) base: CommitId,
    pub(crate) generation: u64,
    pub(crate) author: EntityId,
    pub(crate) purpose: Option<PurposeId>,
    pub(crate) state: RollbackState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RollbackState {
    Incomplete,
    Prepared,
    Consumed(CommitId, MergePlanDigest),
}

impl CommitGraph {
    /// A second-parent edge or a redo tip never establishes membership.
    pub(crate) fn on_mainline(
        &self,
        head: CommitId,
        id: CommitId,
    ) -> Result<Arc<CommitNode>, Error> {
        let wanted = self.get(id)?;
        let mut at = head;
        for _ in 0..super::history::WALK_BUDGET {
            if at == id {
                return Ok(wanted);
            }
            let node = self.get(at)?;
            if node.generation <= wanted.generation {
                return Err(Error::UnknownCommit(id));
            }
            at = *node.parents.first().ok_or(Error::UnknownCommit(id))?;
        }
        Err(worth_merge::Error::WalkBudgetExhausted.into())
    }
}

impl Rollback {
    pub(crate) fn check_base(&self, target: &BranchRef) -> Result<(), Error> {
        if self.target != target.id
            || self.base != target.head
            || self.generation != target.movement_generation
        {
            return Err(Error::MergePlanChanged);
        }
        Ok(())
    }

    pub(crate) fn ready(&self, target: &BranchRef, proposal: &BranchRef) -> Result<(), Error> {
        self.check_base(target)?;
        if self.state != RollbackState::Prepared || proposal.head == self.base {
            return Err(Error::MergePlanChanged);
        }
        Ok(())
    }

    /// The proposal has exactly one parent, the captured target. Rebuild
    /// the original plan even on a retry after the target moved on.
    pub(crate) fn digest(
        &self,
        home: HomeId,
        proposal: &BranchRef,
        choices: &Resolutions,
    ) -> Result<MergePlanDigest, Error> {
        if !choices.keeps_source() {
            return Err(Error::MergePlanChanged);
        }
        let mut plan = choices.plan(home, self.base, proposal.head, &[self.base])?;
        let binding = worth_value::encode_column(&Self {
            state: RollbackState::Prepared,
            ..*self
        })?;
        plan.resolve(b"worth.relational.undo_merge", binding.as_bytes())?;
        plan.resolve(
            b"worth.relational.proposal",
            &proposal.id.get().to_le_bytes(),
        )?;
        Ok(plan.digest())
    }
}

impl WorthBinaryValue for Rollback {
    const FINGERPRINT: TypeFingerprint = TypeFingerprint::new("worth.relational.undo_merge", 1);
    const MIN_WIRE_BYTES: usize = 1;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), ValueError> {
        out.write(&self.merged.to_bytes())?;
        out.write(&self.parent.to_bytes())?;
        out.write(&self.target.get())?;
        out.write(&self.base.to_bytes())?;
        out.write(&self.generation)?;
        out.write(&self.author)?;
        out.write(&self.purpose.map(PurposeId::get))?;
        match self.state {
            RollbackState::Incomplete => out.write(&0u8),
            RollbackState::Prepared => out.write(&1u8),
            RollbackState::Consumed(commit, digest) => {
                out.write(&2u8)?;
                out.write(&(commit.to_bytes(), digest.to_bytes()))
            }
        }
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, ValueError> {
        Ok(Self {
            merged: CommitId::from_bytes(input.read()?),
            parent: CommitId::from_bytes(input.read()?),
            target: BranchId::new(input.read()?),
            base: CommitId::from_bytes(input.read()?),
            generation: input.read()?,
            author: input.read()?,
            purpose: input.read::<Option<u32>>()?.map(PurposeId::new),
            state: match input.read::<u8>()? {
                0 => RollbackState::Incomplete,
                1 => RollbackState::Prepared,
                2 => {
                    let (commit, digest) = input.read()?;
                    RollbackState::Consumed(
                        CommitId::from_bytes(commit),
                        MergePlanDigest::from_bytes(digest),
                    )
                }
                _ => {
                    return Err(ValueError::OutOfRange {
                        what: "rollback state",
                    })
                }
            },
        })
    }
}
