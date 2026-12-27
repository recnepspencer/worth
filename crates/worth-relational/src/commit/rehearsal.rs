//! The settlement of a draft that did not commit, kept for the next draft
//! over the same head: a merge is previewed, inspected and then landed. It
//! decides nothing. The later draft settles, is checked and is fenced as if
//! this one never ran, and only skips a producer whose reads all hold.
use std::sync::Arc;

use super::settle::Settlement;
use super::Tx;
use crate::derived::Rehearsed;
use crate::git::BranchRef;
use crate::rows::{ReadSet, RowSpace};
use crate::Error;

#[derive(Clone)]
pub struct Rehearsal {
    /// The head it settled on. Another head, or the same one after a rewind,
    /// shares nothing with it.
    pub(super) reference: BranchRef,
    /// Rows it gave birth to take their identities from this, and a reader
    /// of such a row is found by them.
    pub(super) nonce: u64,
    /// What terminal producers read of the opening head, outside the graph.
    pub(super) terminal: Vec<ReadSet>,
    settled: Arc<Rehearsed>,
}

impl Rehearsal {
    pub(super) fn of((reference, nonce): (BranchRef, u64), settlement: Settlement) -> Self {
        let Settlement {
            state,
            materialized: (_, rows, _),
            terminal,
            ..
        } = settlement;
        Self {
            reference,
            nonce,
            terminal,
            settled: Arc::new(Rehearsed::new(state, rows)),
        }
    }

    pub fn branch(&self) -> worth_id::BranchId {
        self.reference.id
    }

    /// Whether it was settled on the head `reference` still names.
    pub fn stands_on(&self, reference: &BranchRef) -> bool {
        self.reference == *reference
    }

    /// Offers its answers to `state`, and fences what they rest on beside
    /// their graph reads.
    pub(super) fn offer(
        &self,
        tx: &mut Tx,
        state: &mut crate::derived::DerivedState,
        now: &RowSpace,
    ) -> Result<Vec<ReadSet>, Error> {
        for reads in &self.terminal {
            tx.rows.adopt(reads.clone());
        }
        state.offer(self.settled.clone(), now)?;
        Ok(self.terminal.clone())
    }
}
