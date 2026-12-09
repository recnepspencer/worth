//! One flat batch: `session.batch().run(|w| ...)`. Each attempt reads the
//! branch head, runs the writes in one transaction, checks invariants,
//! writes the commit record and commits only if the head has not moved
//! (compare-and-swap). A lost race reruns the writes on the new head; the
//! session never holds a lock across the caller's closure.

use std::marker::PhantomData;
use std::sync::Arc;

use worth_id::{BranchId, CommitId, EntityId, SchemaAspectId, Stamp};
use worth_query_decl::{EntityRef, FieldRef, FieldType, WorthEntity};
use worth_relational::{CommitKind, CommitOutcome, ConflictReason, Receipt};
use worth_value::Value;

use super::Write;
use crate::diagnostics::{TransactionEvent, TransactionKind};
use crate::home::Core;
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
    fields: Vec<(EntityId, SchemaAspectId, usize, Option<Value>)>,
    undo_group: Option<u64>,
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
            program: PhantomData,
        }
    }

    /// The summary the commit record carries.
    #[must_use]
    pub fn summary(mut self, summary: impl Into<String>) -> Self {
        self.summary = Some(summary.into());
        self
    }

    /// Commits only if row `id`'s newest stamp is `stamp` (`None`: absent).
    #[must_use]
    pub fn expect_stamp<E: WorthEntity>(mut self, id: EntityRef<E>, stamp: Option<Stamp>) -> Self {
        self.stamps.push((id.id(), stamp));
        self
    }

    /// Commits only if `field` of row `id` holds `expected`.
    pub fn expect_field<E: WorthEntity, T: FieldType>(
        mut self,
        id: EntityRef<E>,
        field: FieldRef<E, T>,
        expected: Option<T>,
    ) -> Result<Self, Error> {
        let (aspect, position) = self.core.lowered.field_cell(E::NAME, field.index())?;
        self.fields.push((
            id.id(),
            aspect,
            position,
            expected.map(T::to_value).transpose()?,
        ));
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
        self.core.admit()?;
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
        let mut tx = rel.begin_as(self.branch, self.principal)?;
        if let Some(group) = self.undo_group {
            tx.set_undo_group(group);
        }
        for (entity, stamp) in &self.stamps {
            tx.expect_stamp(*entity, *stamp);
        }
        for (entity, aspect, field, expected) in &self.fields {
            tx.expect_field(*entity, *aspect, *field, expected.clone());
        }
        let target = (self.branch, self.principal, token.head());
        let answer = super::write_in(self.core, &mut tx, target, self.summary.as_deref(), |w| {
            write(w)
        })?;
        match rel.commit_expected(tx, token, CommitKind::User) {
            CommitOutcome::Committed(receipt) => Ok(Some((answer, receipt))),
            CommitOutcome::ProvenNoEffect(error) if lost_race(&error) => Ok(None),
            CommitOutcome::ProvenNoEffect(error) | CommitOutcome::Indeterminate(error) => {
                Err(error.into())
            }
        }
    }

    fn committed(&self, receipt: &Receipt, attempts: u8) -> Result<Committed, Error> {
        let event = TransactionEvent {
            kind: TransactionKind::Batch,
            branch: self.branch,
            commit: receipt.commit(),
            actor: Some(self.principal),
            lsn: receipt.lsn(),
        };
        self.core.transactions.lock()?.publish(event);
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
