//! Writing a row space: one descent per batch. A batch's writes to one
//! branch entity's application aspects rewrite its bundle once, at the
//! newest stamp among them, a removal's included.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::Stamp;
use worth_ptree::Edit;

use super::bundle::{AspectWrite, EntityBundle};
use super::cell::{phase_stamp, RowVersion};
use super::key::{RowKey, NO_ITEM};
use super::space::{as_bundle, RowChange, RowSpace};
use crate::pages::PagedTreeStore;
use crate::Error;

impl super::Draft {
    /// The keys written since the stage began, in key order.
    pub(crate) fn staged(&self) -> Vec<RowKey> {
        self.originals
            .iter()
            .flat_map(|o| o.entries.keys().copied())
            .collect()
    }
}

impl RowSpace {
    /// Writes `changes` in one descent, stamping every written row `stamp`.
    pub fn apply(&mut self, changes: &[RowChange], stamp: Stamp) -> Result<(), Error> {
        let has_effects = changes
            .iter()
            .any(|c| c.key.cluster() == super::SystemCluster::Effects.id());
        let has_keyed = changes.iter().any(|c| {
            c.key.cluster() == super::SystemCluster::Records.id()
                && c.key.entity().table() == super::KEYED_RECORD_TABLE
        });
        let has_memos = changes
            .iter()
            .any(|c| c.key.cluster() == super::SystemCluster::Memo.id());
        if has_effects || has_keyed || has_memos {
            let mut batch = changes.to_vec();
            if has_memos {
                Self::project_memos(&mut batch);
            }
            if has_effects {
                self.project_effects(&mut batch)?;
            }
            if has_keyed {
                self.project_record_expiries(&mut batch)?;
            }
            self.write(&batch, |_| stamp)?;
        } else {
            self.write(changes, |_| stamp)?;
        }
        self.1.apply(changes);
        Ok(())
    }

    /// Writes one commit's branch `changes` at branch clock `clock`, each
    /// row stamped with its own phase: one descent for the whole commit.
    pub fn apply_phased(&mut self, changes: &[RowChange], clock: u64) -> Result<(), Error> {
        self.write(changes, |change| phase_stamp(clock, change.phase))?;
        // Commit nodes retained by pre-checkpoint views share this root.
        self.0.evict_on_flush(PagedTreeStore::when_pinned);
        Ok(())
    }

    /// Replace only the backing of the final physical rows. The publishing
    /// delta still supplies their bytes and pins until publication succeeds.
    /// A load failure discards the draft, never the opening snapshot.
    pub(crate) fn release_spills(mut self, changes: &[RowChange]) -> Result<Self, Error> {
        let keys: std::collections::BTreeSet<_> = changes
            .iter()
            .filter_map(|change| {
                change.after.as_ref()?.unflushed().next()?;
                Some(change.key.physical())
            })
            .collect();
        if keys.is_empty() {
            return Ok(self);
        }
        let mut edits = Vec::with_capacity(keys.len());
        for key in keys {
            let Some(row) = self.0.get(&key)? else {
                continue;
            };
            let mut row = row.clone();
            match &mut row {
                RowVersion::Cell { cell, .. } => {
                    if let Some(cold) = cell.released() {
                        *cell = cold;
                    }
                }
                RowVersion::Bundle(bundle) => Arc::make_mut(bundle).release_spills(),
            }
            edits.push(Edit::Put(key, row));
        }
        self.0 = self.0.edit_owned(edits)?;
        self.0.evict_on_flush(PagedTreeStore::when_pinned);
        Ok(self)
    }

    pub(super) fn write(
        &mut self,
        changes: &[RowChange],
        stamp_of: impl Fn(&RowChange) -> Stamp,
    ) -> Result<(), Error> {
        let mut edits = Vec::with_capacity(changes.len());
        let mut bundled: BTreeMap<RowKey, Vec<AspectWrite>> = BTreeMap::new();
        for change in changes {
            let (key, stamp) = (change.key, stamp_of(change));
            if key.cluster() == super::SystemCluster::EffectPosture.id() {
                // A WAL edit or fork seed must not hide a corrupt cold row.
                if let Some(before) = &change.before {
                    super::HomePosture::validate(&key, Some(before.cell()))?;
                }
                super::HomePosture::validate(&key, change.after.as_ref())?;
            }
            if let Some(branch) = super::grants::partition(&key) {
                self.write_grant(branch, change, stamp)?;
                continue;
            }
            if !key.bundled() {
                edits.push(match &change.after {
                    Some(cell) => Edit::Put(
                        key,
                        RowVersion::Cell {
                            stamp,
                            cell: cell.clone(),
                        },
                    ),
                    None => Edit::Remove(key),
                });
                continue;
            }
            if key.item() != NO_ITEM {
                return Err(Error::Corrupt("an application row names an item"));
            }
            let writes = bundled.entry(key.physical()).or_default();
            writes.push((key.aspect(), change.after.clone(), stamp));
        }
        for (physical, mut writes) in bundled {
            // The later write of one aspect wins, as in `edit_batch`.
            writes.reverse();
            writes.sort_by_key(|(aspect, ..)| *aspect);
            writes.dedup_by_key(|(aspect, ..)| *aspect);
            let old = {
                let row = self.0.get(&physical)?;
                as_bundle(row.as_deref())?.cloned()
            };
            edits.push(match EntityBundle::rewritten(old.as_deref(), &writes)? {
                Some(bundle) => Edit::Put(physical, RowVersion::Bundle(Arc::new(bundle))),
                None => Edit::Remove(physical),
            });
        }
        self.0 = self.0.edit_batch(edits)?;
        Ok(())
    }
}
