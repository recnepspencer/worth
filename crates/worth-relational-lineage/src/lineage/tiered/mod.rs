//! Copy-on-write tiered tables over a checkpoint's cold naming pages.
//!
//! Each table holds an optional cold base link and a structural persistent
//! [`CowMap`] delta where `None` is a tombstone over the base. Forking a
//! table shares the persistent root in `O(1)` with zero cloning, point lookups
//! and misses are strictly `O(log N)` regardless of fork/write depth, and
//! mutations copy only the `O(log N)` nodes along the touched path.
use std::sync::Arc;

use worth_relational_contracts::internal_port::history::data::coordinates::BranchId;
use worth_relational_contracts::internal_port::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;

use crate::lineage::naming_pages::codec::NamingCodec;
use crate::lineage::naming_pages::tables::row_key;

mod base_link;
mod cow_map;
mod hidden_commits;
mod merged;
mod pinned_store;
mod prefix;
mod read_scope;
mod row_ref;

pub use base_link::{ColdNamingSource, NamingBaseLink};
pub(crate) use cow_map::CowMap;
pub(crate) use hidden_commits::commitless_rows;
pub use hidden_commits::{CommitKeyedRow, HiddenCommits, RowView};
pub use pinned_store::PinnedNamingStore;
pub use read_scope::NamingReadScope;
pub use row_ref::RowRef;

/// One naming table: an optional cold base and a structural copy-on-write
/// persistent delta (`CowMap`) in which `None` is a removal over the base.
///
/// Forking shares the persistent tree root in `O(1)`; point lookups and misses
/// stay strictly `O(log N)` across arbitrarily many fork/write cycles.
#[derive(Debug)]
pub struct TieredMap<K, V> {
    table: u8,
    base: Option<NamingBaseLink>,
    delta: CowMap<K, Option<V>>,
    /// Ancestor commits a historical fork does not read; `None` hides nothing.
    hidden: Option<Arc<HiddenCommits>>,
}

impl<K: Ord + PartialEq, V: PartialEq> PartialEq for TieredMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.table == other.table
            && self.base == other.base
            && self.hidden == other.hidden
            && self.delta == other.delta
    }
}

impl<K: Ord + Eq, V: Eq> Eq for TieredMap<K, V> {}

impl<K, V> TieredMap<K, V>
where
    K: NamingCodec + Ord + Clone,
    V: NamingCodec + CommitKeyedRow,
{
    pub fn resident(table: u8) -> Self {
        Self::over(table, None)
    }

    pub fn over(table: u8, base: Option<NamingBaseLink>) -> Self {
        Self {
            table,
            base,
            delta: CowMap::new(),
            hidden: None,
        }
    }

    /// This table for a fork: shares the persistent delta root in `O(1)`.
    pub fn fork(&self, base: Option<NamingBaseLink>) -> Self {
        Self {
            table: self.table,
            base,
            delta: self.delta.clone(),
            hidden: self.hidden.clone(),
        }
    }

    pub fn rebind_clean(&mut self, base: NamingBaseLink) {
        self.base = Some(base);
        self.delta.clear();
        self.hidden = None;
    }

    pub fn rebind_source(
        &mut self,
        source: &Arc<dyn ColdNamingSource>,
        checkpointed_root: Option<&BranchId>,
    ) {
        if let Some(base) = &mut self.base {
            *base = base.rebind_source(Arc::clone(source), checkpointed_root);
        }
    }

    pub fn base(&self) -> Option<&NamingBaseLink> {
        self.base.as_ref()
    }

    pub fn has_delta(&self) -> bool {
        !self.delta.is_empty()
    }

    pub fn row_key(&self, key: &K) -> Vec<u8> {
        row_key(self.table, key)
    }

    pub const fn table(&self) -> u8 {
        self.table
    }

    /// The least resident slot at or above `key`; `None` removes a base row.
    pub(crate) fn resident_at_or_above(&self, key: &K) -> Option<(&K, &Option<V>)> {
        self.delta.at_or_above(key)
    }

    /// The greatest resident slot at or below `key`; `None` removes a base row.
    pub(crate) fn resident_at_or_below(&self, key: &K) -> Option<(&K, &Option<V>)> {
        self.delta.at_or_below(key)
    }

    fn recorded_base_value(&self, key: &K) -> Result<Option<V>, Cause> {
        let Some(base) = &self.base else {
            return Ok(None);
        };
        base.get(&self.row_key(key))?
            .map(|bytes| V::from_bytes(&bytes))
            .transpose()
    }

    /// The value of `key`, borrowed for `scope`; a failed fault latches in
    /// the scope and reads as absent until the scope settles.
    pub fn get_in<'s>(&'s self, key: &K, scope: &'s NamingReadScope) -> Option<&'s V>
    where
        V: Send + Sync + 'static,
    {
        scope.hold(self.get_funded(key, scope))
    }

    /// One point read that leaves a faulted value owned by the caller.
    pub(crate) fn get_funded(
        &self,
        key: &K,
        scope: &NamingReadScope<'_>,
    ) -> Result<Option<RowRef<'_, V>>, Cause> {
        scope.admit_fault(1, 0)?;
        if let Some(slot) = self.delta.get(key) {
            return Ok(slot
                .as_ref()
                .and_then(|row| self.visible(RowRef::Borrowed(row))));
        }
        let Some(base) = &self.base else {
            return Ok(None);
        };
        let row = base.get_in(&self.row_key(key), scope)?;
        let row = row.map(|bytes| V::from_bytes(&bytes)).transpose()?;
        Ok(row.and_then(|row| self.visible(RowRef::Owned(row))))
    }

    /// The value of `key` for a writer, faulting the base on a delta miss.
    pub fn get(&self, key: &K) -> Result<Option<RowRef<'_, V>>, Cause> {
        self.get_funded(key, &NamingReadScope::new())
    }

    pub fn contains_key(&self, key: &K) -> Result<bool, Cause> {
        Ok(self.get(key)?.is_some())
    }

    /// Mutable access, faulting a base row or COW-duplicating a shared slot.
    pub fn get_mut_with(
        &mut self,
        key: &K,
        duplicate: impl FnOnce(&V) -> V,
    ) -> Result<Option<&mut V>, Cause> {
        self.get_mut_projected_with(key, duplicate, |_, _| {})
    }

    /// Gives the owner the recorded row before a write discards hidden commits.
    pub(crate) fn get_mut_projected_with(
        &mut self,
        key: &K,
        duplicate: impl FnOnce(&V) -> V,
        mut discard_hidden: impl FnMut(&V, &HiddenCommits),
    ) -> Result<Option<&mut V>, Cause> {
        let mut project = |row: &V| {
            let Some(hidden) = &self.hidden else {
                return RowView::Whole;
            };
            let visible = row.view(hidden);
            if !matches!(visible, RowView::Whole) {
                discard_hidden(row, hidden);
            }
            visible
        };
        match self.delta.get(key) {
            None => {
                let Some(row) = self.recorded_base_value(key)? else {
                    return Ok(None);
                };
                let visible = match project(&row) {
                    RowView::Whole => row,
                    RowView::Part(visible) => visible,
                    RowView::Absent => return Ok(None),
                };
                self.delta.insert(key.clone(), Some(visible));
            }
            Some(Some(row)) => match project(row) {
                RowView::Whole => {}
                RowView::Part(visible) => self.delta.insert(key.clone(), Some(visible)),
                RowView::Absent => return Ok(None),
            },
            Some(None) => return Ok(None),
        }
        Ok(self
            .delta
            .get_mut_with(key, |slot| slot.as_ref().map(duplicate))
            .and_then(Option::as_mut))
    }

    pub fn insert(&mut self, key: K, value: V) {
        self.delta.insert(key, Some(value));
    }

    pub fn remove_blind(&mut self, key: &K) {
        if self.base.is_some() {
            self.delta.insert(key.clone(), None);
        } else {
            self.delta.remove(key);
        }
    }

    /// The resident slot of `key` and whether undoing a write must restore it
    /// whole: another map shares it, or a write first drops its hidden commits.
    pub fn delta_arc_and_shared(&self, key: &K) -> Option<(&Arc<Option<V>>, bool)> {
        let (slot, shared) = self.delta.get_arc_and_shared(key)?;
        let partly_hidden = slot
            .as_ref()
            .as_ref()
            .is_some_and(|row| self.partly_hidden(row));
        Some((slot, shared || partly_hidden))
    }

    pub fn remove_delta(&mut self, key: &K) {
        self.delta.remove(key);
    }

    pub fn restore_delta_arc(&mut self, key: K, arc: Arc<Option<V>>) {
        self.delta.insert_arc(key, arc);
    }
}

impl<K, V> TieredMap<K, V>
where
    K: NamingCodec + Ord + Clone,
    V: NamingCodec + CommitKeyedRow + Clone,
{
    pub fn get_mut(&mut self, key: &K) -> Result<Option<&mut V>, Cause> {
        self.get_mut_with(key, Clone::clone)
    }

    pub fn get_or_insert_with(
        &mut self,
        key: K,
        default: impl FnOnce() -> V,
    ) -> Result<&mut V, Cause> {
        if self.get(&key)?.is_none() {
            self.insert(key.clone(), default());
        }
        self.get_mut(&key)?.ok_or(Cause::Damaged)
    }

    pub fn remove(&mut self, key: &K) -> Result<Option<V>, Cause> {
        let prior = self.get(key)?.map(RowRef::into_owned);
        self.remove_blind(key);
        Ok(prior)
    }

    pub fn slot(&self, key: &K) -> Option<Option<V>> {
        self.delta.get(key).cloned()
    }

    pub(crate) fn discard_delta(&mut self, covered: impl FnMut(&K, &Option<V>) -> bool) {
        self.delta.discard(covered);
    }

    pub fn restore_slot(&mut self, key: K, slot: Option<Option<V>>) {
        match slot {
            Some(value) => self.delta.insert(key, value),
            None => self.delta.remove(&key),
        }
    }
}
