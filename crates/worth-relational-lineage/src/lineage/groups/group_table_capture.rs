//! Writing a group table out for a checkpoint capture.

use std::collections::BTreeMap;

use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::naming_pages::codec::NamingCodec;
use crate::lineage::naming_pages::store::ColdNamingStore;
use crate::lineage::naming_pages::tables::scoped_prefix;
use crate::lineage::tiered::RowRef;

use super::group_table::{replaced_prefix, GroupTable, ReplacedKey, Written};
use super::scheme_groups::SchemeKey;

/// A row key and its value's bytes; `None` removes the row.
pub(super) type EncodedRow = (Vec<u8>, Option<Vec<u8>>);

impl<K, V> GroupTable<K, V>
where
    K: NamingCodec + Ord + Clone,
    V: NamingCodec + Clone,
{
    /// Writes the current side as this branch sees it and shows every commit
    /// again, for a capture. Replaced values stay: none a later
    /// fork reads changes, and a branch still hiding commits reads them.
    ///
    /// Complexity: O(resident rows) when `resident` holds every hidden commit's,
    /// else O(the scheme's rows) once.
    pub(super) fn settle(
        &mut self,
        id: &str,
        store: Option<&ColdNamingStore>,
        resident: bool,
    ) -> Result<(), Cause> {
        let Some(hidden) = self.current.hidden().cloned() else {
            return Ok(());
        };
        let mut restored: BTreeMap<SchemeKey<K>, Option<Written<V>>> = BTreeMap::new();
        let note = |(_, (row, commit)): ReplacedKey<K>, value: RowRef<'_, Written<V>>| {
            if !hidden.hides(commit) {
                restored.remove(&row);
            } else if !restored.contains_key(&row) {
                let shown = !hidden.hides(value.since);
                restored.insert(row, shown.then(|| value.into_owned()));
            }
            Ok(true)
        };
        let mut born = Vec::new();
        let bear = |row, value: RowRef<'_, Written<V>>| {
            if hidden.hides(value.since) {
                born.push(row);
            }
            Ok(true)
        };
        if resident {
            self.replaced.scan_resident(note)?;
            self.current.scan_resident(bear)?;
        } else {
            let table = self.current.table();
            self.replaced
                .scan_recorded(&replaced_prefix(table, id), store, note)?;
            self.current
                .scan_recorded(&scoped_prefix(table, id), store, bear)?;
        }
        for row in born {
            restored.entry(row).or_insert(None);
        }
        for (row, value) in restored {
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
