//! Writing a group table out for a checkpoint capture.

use std::collections::BTreeMap;

use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::naming_pages::codec::NamingCodec;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::naming_pages::tables::scoped_prefix;
use crate::lineage::tiered::RowRef;

use super::group_table::{replaced_prefix, GroupTable, ReplacedKey, Written};

/// A row key and its value's bytes; `None` removes the row.
pub(super) type EncodedRow = (Vec<u8>, Option<Vec<u8>>);

impl<K, V> GroupTable<K, V>
where
    K: NamingCodec + Ord + Clone,
    V: NamingCodec + Clone,
{
    /// Materializes visible rows and removes hidden replacements for capture.
    /// A range crossing the checkpoint requires scanning the merged scheme.
    pub(super) fn settle(
        &mut self,
        id: &str,
        store: Option<&ColdNamingStore>,
        resident: bool,
    ) -> Result<(), Cause> {
        let Some(hidden) = self.current.hidden().cloned() else {
            return Ok(());
        };
        let mut restored = BTreeMap::new();
        let mut discard = Vec::new();
        let note = |(_, (row, commit)): ReplacedKey<K>, value: RowRef<'_, Written<V>>| {
            if let Some(after) = hidden.hidden_after(commit) {
                discard.push((String::new(), (row.clone(), commit)));
                if restored.get(&row).is_none_or(|(range, _)| *range != after) {
                    let prior = (!hidden.hides(value.since)).then(|| value.into_owned());
                    restored.insert(row, (after, prior));
                }
            } else {
                restored.remove(&row);
            }
            Ok(true)
        };
        let table = self.current.table();
        if resident {
            self.replaced.scan_resident(note)?;
        } else {
            self.replaced
                .scan_recorded(&replaced_prefix(table, id), store, note)?;
        }
        let born = |row, value: RowRef<'_, Written<V>>| {
            if let Some(after) = hidden.hidden_after(value.since) {
                let (range, prior) = restored.entry(row).or_insert((after, None));
                if *range < after {
                    *prior = None;
                }
            }
            Ok(true)
        };
        if resident {
            self.current.scan_resident(born)?;
        } else {
            self.current
                .scan_recorded(&scoped_prefix(table, id), store, born)?;
        }
        for key in discard {
            self.replaced.remove_blind(&key);
        }
        for (row, (_, value)) in restored {
            let current = self.current.recorded_in(&row, store)?;
            match (current.map(|at| hidden.hides(at.since)), value) {
                (Some(false), _) => {}
                (_, Some(value)) => self.current.insert(row, value),
                (_, None) => self.current.remove_blind(&row),
            }
        }
        self.current.show_every_commit();
        Ok(())
    }

    /// Once hidden ranges have been settled, each replaced row serves the
    /// half-open interval from its original write to its replacement.
    pub(super) fn reclaim_unselected(
        &mut self,
        id: &str,
        commits: &[CommitId],
    ) -> Result<(), Cause> {
        let mut obsolete = Vec::new();
        let prefix = replaced_prefix(self.current.table(), id);
        self.replaced.scan_recorded(&prefix, None, |key, value| {
            let at = commits.partition_point(|commit| *commit < value.since);
            if commits.get(at).is_none_or(|commit| *commit >= key.1 .1) {
                obsolete.push(key);
            }
            Ok(true)
        })?;
        for key in obsolete {
            self.replaced.remove_blind(&key);
        }
        Ok(())
    }

    /// Every live row of scheme `id` merged against `store`, for capture.
    pub(super) fn collect_encoded_in(
        &self,
        id: &str,
        store: Option<&ColdNamingStore>,
    ) -> Result<Vec<EncodedRow>, Cause> {
        let table = self.current.table();
        let prefix = scoped_prefix(table, id);
        let mut rows = self.current.collect_encoded_prefix_in(&prefix, store)?;
        let prefix = replaced_prefix(table, id);
        rows.extend(self.replaced.collect_encoded_prefix_in(&prefix, store)?);
        Ok(rows)
    }
}
