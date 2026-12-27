//! The home's global records read from one root without a transaction: a
//! read of home records needs no actor and moves nothing, so it takes the
//! pinned-snapshot door, not the write door.

use std::sync::Arc;

use worth_id::{BranchId, EntityId};
use worth_value::Value;

use super::Home;
use crate::Error;
use worth_relational::{admit, Holder, PinSnapshotOp, Role};
use worth_relational::{program_nonce_key, record_key, DbRoot, SnapshotPin};

/// Every global record as of one published root.
pub struct HomeRecords {
    pub(super) root: Arc<DbRoot>,
    _held: Holder,
    _pin: Arc<SnapshotPin>,
}

impl HomeRecords {
    /// Candidate lines and the distinct futures they can represent, current first.
    /// Fork points describe creation, never the direction of a later move.
    pub fn redo_futures(
        &self,
        current: BranchId,
    ) -> Result<Vec<(BranchId, worth_id::CommitId)>, Error> {
        let head = self.root.reference(current)?.head();
        let candidates: std::collections::BTreeSet<_> = self
            .history_lines()?
            .iter()
            .flat_map(|line| [line.line(), line.parent()])
            .collect();
        let mut futures = Vec::new();
        for branch in
            std::iter::once(current).chain(candidates.into_iter().filter(|id| *id != current))
        {
            let Some(line) = self.root.branches.get(&branch) else {
                continue;
            };
            let future = if line.head() == head {
                line.redo_tip()
            } else {
                Some(line.head())
            };
            if let Some(to) = future
                && self.root.graph.advance(head, to)?.0 == worth_merge::MergeAdvance::FastForward
            {
                futures.push((branch, to));
            }
        }
        Ok(futures)
    }

    /// Branches on this same snapshot, for joining host names to live references.
    pub fn branches(&self) -> impl Iterator<Item = BranchId> + '_ {
        self.root.branches.keys().copied()
    }

    /// The fields of global record `record`, if this root holds it.
    pub fn get(&self, record: EntityId) -> Result<Option<Vec<Value>>, Error> {
        self.root
            .home_rows
            .get(&record_key(record))?
            .map(|row| row.cell().fields().map(<[Value]>::to_vec))
            .transpose()
    }

    /// Whether `digest` is spent in program nonce `space` at this root.
    pub fn program_nonce_spent(&self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        let key = program_nonce_key(space, digest);
        Ok(self.root.home_rows.get(&key)?.is_some())
    }
}

impl Home {
    /// The home's global records as of its latest root; every read through
    /// one snapshot comes from that root, so an index and the entries it
    /// lists never tear.
    pub fn home_records(&self) -> Result<HomeRecords, Error> {
        let pass = admit::<PinSnapshotOp>(&self.shared.admission)?;
        let held = self.hold(&pass, Role::PinnedSnapshot)?;
        let root = self.shared.published.read().map_err(|_| Error::Poisoned)?;
        Ok(HomeRecords {
            root: root.clone(),
            _pin: self.shared.pins.retain(None, Some(root.clone()))?,
            _held: held,
        })
    }
}
