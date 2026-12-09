//! Checking a commit's row snapshots against the changes it names, before
//! anything is applied. Each named key is looked up in the old and the new
//! snapshot, so a commit learns whether the row appeared or vanished and
//! refuses a snapshot that contradicts its changes. A failed lookup refuses
//! the commit with nothing applied.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, NodeStore, Stamped};

use crate::graph::aspect::AspectMask;
use crate::graph::batch::{RowChange, Snapshot};
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::Error;

/// One changed row, checked: which aspects the readers must see as
/// written, and whether the row appeared or vanished.
pub(crate) struct Staged<K> {
    pub(crate) source: usize,
    pub(crate) key: K,
    pub(crate) written: AspectMask,
    pub(crate) presence_changed: bool,
}

/// A key's changes within one commit, folded in order.
struct Fate {
    aspects: AspectMask,
    removed: bool,
    present: bool,
}

impl<K, V, R, N> Graph<K, V, R, N>
where
    K: Ord + Clone + Send + Sync,
    V: Clone + PartialEq + Send + Sync,
    R: Stamped + Clone + PartialEq + Send + Sync,
    N: NodeStore<K, R, CountAndMaxStamp, Handle: Send + Sync, Error: Send> + Clone + Send + Sync,
{
    /// The changed rows of `snapshots`, checked against the snapshot each
    /// source ends the commit with.
    pub(crate) fn stage_rows(
        &self,
        stamp: Stamp,
        snapshots: &[Snapshot<K, R, N>],
    ) -> Result<Vec<Staged<K>>, Error<N::Error>> {
        let mut sources: BTreeMap<usize, (&Snapshot<K, R, N>, BTreeMap<K, Fate>)> = BTreeMap::new();
        for snapshot in snapshots {
            let source = snapshot.source;
            if source.index() >= self.branch.sources.len() {
                return Err(Error::UnknownSource { source });
            }
            let (last, fates) = sources
                .entry(source.index())
                .or_insert_with(|| (snapshot, BTreeMap::new()));
            *last = snapshot;
            for change in &snapshot.changes {
                fold(fates, change);
            }
        }
        let mut staged = Vec::new();
        for (source, (last, fates)) in sources {
            self.stage_source(stamp, source, last, fates, &mut staged)?;
        }
        Ok(staged)
    }

    fn stage_source(
        &self,
        stamp: Stamp,
        source: usize,
        snapshot: &Snapshot<K, R, N>,
        fates: BTreeMap<K, Fate>,
        staged: &mut Vec<Staged<K>>,
    ) -> Result<(), Error<N::Error>> {
        let mismatch = Error::SnapshotMismatch {
            source: SourceId::new(source),
        };
        let (old, new) = (&self.source_state(source)?.rows, &snapshot.rows);
        let newest = new.summary().max_stamp();
        if newest.is_some_and(|newest| newest > stamp) {
            return Err(mismatch);
        }
        let any_written = fates.values().any(|fate| fate.present);
        if (fates.is_empty() && new.summary() != old.summary())
            || (!any_written && newest == Some(stamp))
        {
            return Err(mismatch);
        }
        for (key, fate) in fates {
            let now = new.get(&key).map_err(Error::SourceRead)?;
            let consistent = match &now {
                Some(row) => fate.present && row.stamp() == stamp,
                None => !fate.present,
            };
            if !consistent {
                return Err(mismatch);
            }
            let present = now.is_some();
            let before = old.get(&key).map_err(Error::SourceRead)?.is_some();
            if !before && !present {
                continue;
            }
            let presence_changed = before != present;
            let written = if fate.removed || presence_changed {
                AspectMask::ALL
            } else {
                fate.aspects
            };
            staged.push(Staged {
                source,
                key,
                written,
                presence_changed,
            });
        }
        Ok(())
    }
}

fn fold<K: Ord + Clone>(fates: &mut BTreeMap<K, Fate>, change: &RowChange<K>) {
    let key = match change {
        RowChange::Written { key, .. } | RowChange::Removed { key } => key,
    };
    let fate = fates.entry(key.clone()).or_insert(Fate {
        aspects: AspectMask::EMPTY,
        removed: false,
        present: false,
    });
    match change {
        RowChange::Written { aspects, .. } => {
            let aspects = if aspects.is_empty() {
                AspectMask::ALL
            } else {
                *aspects
            };
            fate.aspects = fate.aspects.union(aspects);
            fate.present = true;
        }
        RowChange::Removed { .. } => {
            fate.removed = true;
            fate.present = false;
        }
    }
}
