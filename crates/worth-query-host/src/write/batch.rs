//! One flat batch: `session.batch().run(|w| ...)`. Each attempt reads the
//! branch head, checks the batch's preconditions, runs the writes in one
//! transaction, checks invariants and commits only if the head has not
//! moved (compare-and-swap); the journal then records the commit. A lost
//! race reruns the writes on the new head; the session never holds a lock
//! across the caller's closure.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_authz::FreshAuthProof;
use worth_id::{BranchId, CommitId, EntityId, Stamp};
use worth_query_decl::{Declares, EntityRef, FieldRef, FieldType, WorthAction, WorthEntity};
use worth_relational::{CommitKind, CommitOutcome, ConflictReason, Receipt};
use worth_value::Value;

use super::action::ActionRun;
use super::Write;
use crate::diagnostics::TransactionKind;
use crate::home::Core;
use crate::journal;
use crate::lifecycle::FrontDoorOp;
use crate::Error;

/// How many times a batch reruns after losing its branch head.
const ATTEMPTS: u8 = 8;

/// What a committed batch made.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Committed {
    commit: Option<CommitId>,
    branch: BranchId,
    lsn: u64,
    attempts: u8,
}

impl Committed {
    /// The commit; `None` when the batch wrote only home rows.
    pub fn commit(&self) -> Option<CommitId> {
        self.commit
    }

    pub fn branch(&self) -> BranchId {
        self.branch
    }

    /// The WAL position the commit was logged at.
    pub fn lsn(&self) -> u64 {
        self.lsn
    }

    /// How many attempts the batch took.
    pub fn attempts(&self) -> u8 {
        self.attempts
    }
}

/// A batch about to run, with its preconditions.
pub struct Batch<'s, P> {
    core: &'s Arc<Core>,
    branch: BranchId,
    principal: EntityId,
    summary: Option<String>,
    stamps: Vec<(EntityId, Option<Stamp>)>,
    fields: Vec<(EntityId, usize, Option<Value>)>,
    undo_group: Option<u64>,
    action: Option<ActionRun>,
    program: PhantomData<fn() -> P>,
}

impl<'s, P> Batch<'s, P> {
    pub(crate) fn new(core: &'s Arc<Core>, branch: BranchId, principal: EntityId) -> Self {
        Self {
            core,
            branch,
            principal,
            summary: None,
            stamps: Vec::new(),
            fields: Vec::new(),
            undo_group: None,
            action: None,
            program: PhantomData,
        }
    }

    /// The summary the commit journal carries.
    #[must_use]
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Commits only if row `id`'s newest stamp is `stamp`. Checked like
    /// [`Write::expect_stamp`]: an invisible row refuses as absent.
    #[must_use]
    pub fn expect_stamp<E: WorthEntity>(mut self, id: EntityRef<E>, stamp: Option<Stamp>) -> Self
    where
        P: Declares<E>,
    {
        self.stamps.push((id.id(), stamp));
        self
    }

    /// Commits only if `field` of row `id` holds `expected`. Checked like
    /// [`Write::expect_field`]: a withheld field refuses as withheld.
    pub fn expect_field<E: WorthEntity, T: FieldType>(
        mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T>,
        expected: Option<T>,
    ) -> Result<Self, Error>
    where
        P: Declares<E>,
    {
        self.fields.push((
            id.id(),
            field.index(),
            expected.map(T::to_value).transpose()?,
        ));
        Ok(self)
    }

    /// Runs the batch as declared action `A` on `subject`: refused on a
    /// speculative branch when the action sends an external effect, and
    /// with the fresh `proof` the action demands (issued for
    /// [`action_intent`](crate::action_intent)) spent in the batch's own
    /// commit. The batch may write only the rows the action declares.
    pub fn action<A: WorthAction>(
        mut self,
        subject: EntityId,
        proof: Option<&FreshAuthProof>,
    ) -> Result<Self, Error>
    where
        P: Declares<A>,
    {
        let declared = (A::ACTION, subject, super::action_intent::<A>(subject));
        let run = ActionRun::admit(self.core, (self.branch, self.principal), declared, proof)?;
        self.action = Some(run);
        Ok(self)
    }

    /// Commits in undo group `group`: consecutive commits of one group
    /// undo and redo as one step.
    #[must_use]
    pub fn undo_group(mut self, group: u64) -> Self {
        self.undo_group = Some(group);
        self
    }

    /// Runs `write` and commits it, rerunning it on a new head when another
    /// commit wins the branch first.
    pub fn run<R>(
        self,
        mut write: impl FnMut(&mut Write<'_, P>) -> Result<R, Error>,
    ) -> Result<(R, Committed), Error> {
        self.core.admit(FrontDoorOp::Batch)?;
        for attempts in 1..=ATTEMPTS {
            if let Some((answer, receipt)) = self.attempt(&mut write)? {
                return Ok((answer, self.committed(&receipt, attempts)?));
            }
        }
        Err(Error::Contended { attempts: ATTEMPTS })
    }

    fn attempt<R>(
        &self,
        write: &mut dyn FnMut(&mut Write<'_, P>) -> Result<R, Error>,
    ) -> Result<Option<(R, Receipt)>, Error> {
        let rel = &self.core.rel;
        let token = rel.expected_head(self.branch)?;
        let mut tx = rel.begin(self.branch, Some(self.principal))?;
        if let Some(group) = self.undo_group {
            tx.set_undo_group(group);
        }
        let target = (self.branch, self.principal, token.head());
        let (answer, summary) = super::write_in(self.core, &mut tx, target, |w| {
            w.admit_effects(self.action.as_ref().map(ActionRun::decl));
            for (entity, stamp) in &self.stamps {
                w.expect_stamp_of(*entity, *stamp)?;
            }
            for (entity, field, expected) in &self.fields {
                w.expect_cell(*entity, *field, expected.clone())?;
            }
            let answer = write(w)?;
            if let Some(action) = &self.action {
                super::confine(action.decl(), w)?;
            }
            Ok(answer)
        })?;
        if let Some(action) = &self.action {
            action.spend(&mut tx, self.principal)?;
        }
        let summary = summary.or_else(|| self.summary.clone());
        let actor = (TransactionKind::Batch, self.principal);
        journal::note(self.core, &mut tx, actor, summary.as_deref())?;
        match rel.commit(tx, Some((token, CommitKind::User))) {
            CommitOutcome::Committed(receipt) => Ok(Some((answer, receipt))),
            CommitOutcome::ProvenNoEffect(error) if lost_race(&error) => Ok(None),
            CommitOutcome::ProvenNoEffect(error) | CommitOutcome::Indeterminate(error) => {
                Err(error.into())
            }
        }
    }

    fn committed(&self, receipt: &Receipt, attempts: u8) -> Result<Committed, Error> {
        let actor = (TransactionKind::Batch, self.principal);
        journal::announce(self.core, actor, self.branch, receipt)?;
        Ok(Committed {
            commit: receipt.commit(),
            branch: self.branch,
            lsn: receipt.lsn(),
            attempts,
        })
    }
}

/// Whether a refused commit lost the branch to another commit, so the
/// batch may rerun on the new head.
fn lost_race(error: &worth_relational::Error) -> bool {
    matches!(
        error,
        worth_relational::Error::HeadMoved { .. }
            | worth_relational::Error::Conflict(
                ConflictReason::ReadSetChanged
                    | ConflictReason::WriteWrite
                    | ConflictReason::Rewound
            )
    )
}
