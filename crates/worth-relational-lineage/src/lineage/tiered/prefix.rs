//! Ordered seeks over resident naming rows and their cold prefix pages.
use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;

use super::{CommitKeyedRow, NamingBaseLink, NamingReadScope, RowRef, TieredMap};
use crate::lineage::naming_pages::codec::NamingCodec;

impl NamingBaseLink {
    fn scan_funded(
        &self,
        prefix: &[u8],
        scope: &NamingReadScope<'_>,
        visit: impl FnMut(&[u8], &[u8]) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        let store = self.source.store().ok_or(Cause::SourceUnavailable)?;
        match self.root_in(&store) {
            Some(root) => store.scan_root_with(
                root,
                prefix,
                |work, bytes| scope.admit_fault(work, bytes),
                visit,
            ),
            None => Ok(()),
        }
    }
}

impl<K, V> TieredMap<K, V>
where
    K: NamingCodec + Ord + Clone,
    V: NamingCodec + CommitKeyedRow,
{
    /// Visits every live row whose row key starts with `prefix`, ascending,
    /// seeking the delta from `lower` (the least key whose row key carries
    /// `prefix`) rather than walking it; `visit` returns `false` to stop.
    /// Keys sharing `prefix` must order exactly as their row keys do.
    ///
    /// Complexity: O(log N + visited rows), faulting only the base pages the
    /// visited range spans.
    pub fn scan_prefix_from(
        &self,
        lower: &K,
        prefix: &[u8],
        visit: impl FnMut(K, RowRef<'_, V>) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        self.scan_prefix_funded(lower, prefix, &NamingReadScope::new(), visit)
    }

    pub(crate) fn scan_prefix_funded(
        &self,
        lower: &K,
        prefix: &[u8],
        scope: &NamingReadScope<'_>,
        mut visit: impl FnMut(K, RowRef<'_, V>) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        let mut visit = |key: K, row: RowRef<'_, V>| match self.visible(row) {
            Some(row) => visit(key, row),
            None => Ok(true),
        };
        let maximum_key = crate::lineage::naming_pages::logical_key_limit(Some(self.table()));
        let mut pending = self
            .resident_slots_from(lower)
            .map(|(key, value)| {
                scope.admit_fault(1, 2 * maximum_key as u64)?;
                Ok((self.row_key(key), key, value))
            })
            .take_while(|row| match row {
                Ok((row, _, _)) => row.starts_with(prefix),
                Err(_) => true,
            })
            .peekable();
        let mut stopped = false;
        if let Some(base) = self.base() {
            base.scan_funded(prefix, scope, |row, bytes| {
                while let Some(entry) = pending.peek() {
                    let (key_bytes, key, value) = entry.as_ref().map_err(|cause| *cause)?;
                    if key_bytes.as_slice() > row {
                        break;
                    }
                    let shadows = key_bytes.as_slice() == row;
                    if let Some(value) = value.as_ref()
                        && !visit((*key).clone(), RowRef::Borrowed(value))?
                    {
                        stopped = true;
                        return Ok(false);
                    }
                    pending.next();
                    if shadows {
                        return Ok(true);
                    }
                }
                let key = K::from_bytes(row.get(1..).ok_or(Cause::Damaged)?)?;
                let keep = visit(key, RowRef::Owned(V::from_bytes(bytes)?))?;
                stopped = !keep;
                Ok(keep)
            })?;
        }
        if stopped {
            return Ok(());
        }
        for entry in pending {
            let (_, key, value) = entry?;
            if let Some(value) = value.as_ref()
                && !visit(key.clone(), RowRef::Borrowed(value))?
            {
                break;
            }
        }
        Ok(())
    }
}
