//! Inspect the dependency tail of a memo without fetching its output.
use super::{RowKey, RowSpace, Scope, StoredCell, SystemCluster};
use crate::Error;
use worth_value::Value;

impl RowSpace {
    pub fn visit_memos<T, E: From<Error>>(
        &self,
        snapshot: bool,
        select: impl Fn(&StoredCell) -> Option<T>,
        mut visit: impl FnMut(T, &[Value]) -> Result<(), E>,
    ) -> Result<(), E> {
        let range = RowKey::cluster_range(Scope::Home, SystemCluster::Memo.id());
        let mut result = Ok(());
        self.scan_while(&range, |_, row| {
            let cell = row.cell();
            if let Some(header) = select(cell)
                && let Some(tail) = self.memo_metadata(cell, snapshot)?
            {
                result = visit(header, &tail);
            }
            Ok(result.is_ok())
        })?;
        result
    }

    fn memo_metadata(
        &self,
        cell: &StoredCell,
        snapshot: bool,
    ) -> Result<Option<Vec<Value>>, Error> {
        let mut tail = Vec::new();
        // The first four slots are the header, slot four is the cached result.
        for i in 5..cell.len() {
            let Some(slot) = cell.slot(i) else {
                return Ok(None);
            };
            match slot.materialize(self.pages()) {
                Ok(value) => tail.push(value),
                Err(Error::Store(worth_store::Error::BlobMissing { .. })) => return Ok(None),
                Err(Error::Store(_)) if snapshot => return Ok(None),
                Err(error) => return Err(error),
            }
        }
        Ok(Some(tail))
    }
}
