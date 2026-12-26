//! Checking a commit's row snapshots against the changes it names, before
//! anything is applied. Each named key is looked up in the old and the new
//! snapshot, so a commit refuses a snapshot that contradicts its changes
//! and skips a key that was absent before and after. A failed lookup
//! refuses the commit with nothing applied.

use std::collections::BTreeMap;

use worth_id::Stamp;
use worth_ptree::{CountAndMaxStamp, PTree, RegionLaw};

use crate::graph::batch::{RowChange, Snapshot};
use crate::graph::bounds::{GraphKey, GraphRow, GraphStore, GraphValue};
use crate::graph::source::SourceId;
use crate::graph::Graph;
use crate::{Error, StoreFault};

/// One changed row, checked.
pub(super) struct Staged<K> {
    pub(crate) source: usize,
    pub(crate) key: K,
}

/// Whether a key's changes within one commit, folded in order, leave its
/// row present.
struct Fate {
    present: bool,
}

impl<K: GraphKey, V: GraphValue, R: GraphRow, N: GraphStore<K, R>, G: RegionLaw>
    Graph<K, V, R, N, G>
{
    /// The changed rows of `snapshots`, checked against the snapshot each
    /// source ends the commit with.
    pub(super) fn stage_rows(
        &self,
        stamp: Stamp,
        snapshots: &[Snapshot<K, R, N>],
    ) -> Result<Vec<Staged<K>>, StoreFault<N::Error>> {
        let mut sources: BTreeMap<usize, (&Snapshot<K, R, N>, BTreeMap<K, Fate>)> = BTreeMap::new();
        for snapshot in snapshots {
            let source = snapshot.source;
            if source.index() >= self.branch.sources.len() {
                return Err(Error::UnknownSource { source }.into());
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
    ) -> Result<(), StoreFault<N::Error>> {
        let mismatch = StoreFault::Domain(Error::SnapshotMismatch {
            source: SourceId::new(source),
        });
        let state = self.source_state(source)?;
        let (old, new) = (&state.rows, &snapshot.rows);
        let newest = new.summary().max_stamp();
        if newest.is_some_and(|newest| newest > stamp) {
            return Err(mismatch);
        }
        let layout = state.layout;
        let entry_of = |rows: &PTree<K, R, CountAndMaxStamp, N>, key: &K| {
            let entry = rows.get(&layout.entry(key)).map_err(StoreFault::Storage)?;
            Ok::<_, StoreFault<N::Error>>(entry.map(|row| (row.stamp(), layout.part(&row, key))))
        };
        // A write stamps its entry; so does removing a part of an entry that
        // stays.
        let (named, mut stamped) = (!fates.is_empty(), false);
        for (key, fate) in fates {
            let now = entry_of(new, &key)?;
            let part = now.and_then(|(_, part)| part);
            let consistent = match part {
                Some(written) => fate.present && written == stamp,
                None => !fate.present,
            };
            if !consistent {
                return Err(mismatch);
            }
            stamped |= now.is_some_and(|(entry, _)| entry == stamp);
            if part.is_none() && entry_of(old, &key)?.and_then(|(_, part)| part).is_none() {
                continue;
            }
            staged.push(Staged { source, key });
        }
        if (!named && new.summary() != old.summary()) || (!stamped && newest == Some(stamp)) {
            return Err(mismatch);
        }
        Ok(())
    }
}

fn fold<K: Ord + Clone>(fates: &mut BTreeMap<K, Fate>, change: &RowChange<K>) {
    let (key, present) = match change {
        RowChange::Written { key } => (key, true),
        RowChange::Removed { key } => (key, false),
    };
    fates.insert(key.clone(), Fate { present });
}
