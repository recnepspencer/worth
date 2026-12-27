//! The settlement of a draft that did not commit, kept for the next draft
//! of the same operation over the same head: a merge is previewed,
//! inspected and then landed. It decides nothing. The later draft settles,
//! is checked and is fenced as if this one never ran, and only skips a
//! producer whose reads all hold.
use std::sync::Arc;

use worth_id::CommitId;

use super::settle::Settlement;
use super::{SnapshotPins, Tx};
use crate::derived::Rehearsed;
use crate::git::BranchRef;
use crate::lifecycle::Transition;
use crate::rows::{ReadSet, RowSpace};
use crate::schema::Schema;
use crate::Error;

#[derive(Clone)]
pub struct Rehearsal {
    issued: Issued,
    /// Rows it gave birth to take their identities from this, and a reader
    /// of such a row is found by them.
    pub(super) nonce: u64,
    examined: u64,
    opening_reads: usize,
    settled: Arc<Rehearsed>,
}

/// What a draft settles for. An answer rests on rows, on the producers that
/// were installed, and on what the operation wrote: only a draft of the same
/// open home, program, head and operation may take one up.
#[derive(Clone)]
struct Issued {
    /// The open home and its program, compared as instances. Another home
    /// may repeat every identifier of this one.
    home: Arc<SnapshotPins>,
    schema: Schema,
    /// Another head, or the same one after a rewind, shares nothing with it.
    reference: BranchRef,
    transition: Transition,
    source: Option<CommitId>,
}

impl Issued {
    fn covers(&self, tx: &Tx) -> bool {
        tx.held.1.belongs_to(&self.home)
            && self.schema.is(&tx.schema)
            && self.reference == tx.reference
            && self.transition == tx.transition
            && self.source == tx.advancing.merge_source
    }
}

impl Rehearsal {
    pub(super) fn of(tx: &Tx, settlement: Settlement) -> Self {
        let Settlement {
            state,
            materialized: (_, rows, _),
            opening,
            ..
        } = settlement;
        Self {
            issued: Issued {
                home: tx.held.1.registry().clone(),
                schema: tx.schema.clone(),
                reference: tx.reference,
                transition: tx.transition,
                source: tx.advancing.merge_source,
            },
            nonce: tx.nonce(),
            examined: state.examined(),
            opening_reads: opening.values().map(ReadSet::named).sum(),
            settled: Arc::new(Rehearsed::new(state, rows, opening)),
        }
    }

    /// Whether `tx` is a later draft of what this one settled.
    pub(super) fn continues(&self, tx: &Tx) -> bool {
        self.issued.covers(tx)
    }

    /// The head it was settled on.
    pub fn reference(&self) -> &BranchRef {
        &self.issued.reference
    }

    /// Times settling it went through the reads of an earlier answer.
    pub fn examined(&self) -> u64 {
        self.examined
    }

    /// Rows and ranges of the opening head kept beside the graph, for the
    /// answers that rest on them.
    pub fn opening_reads(&self) -> usize {
        self.opening_reads
    }

    /// Offers its answers to `state`.
    pub(super) fn offer(
        &self,
        state: &mut crate::derived::DerivedState,
        now: &RowSpace,
    ) -> Result<(), Error> {
        state.offer(self.settled.clone(), now)
    }
}
