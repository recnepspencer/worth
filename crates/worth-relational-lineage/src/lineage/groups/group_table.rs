//! One table of a group scheme: its current rows, and beside them the values
//! later commits replaced, keyed by row and then by the commit that did.
//!
//! Every value carries the commit that wrote it. A head reads current rows only.
//! A fork behind its source's head shares both sides copy-on-write and hides the
//! commits after its fork point: a current row no hidden commit wrote stands,
//! and any other reads as the value the first hidden commit replaced, found by
//! one ordered seek. Checkpoints page both sides, so neither the fork nor its
//! reads replay group lineage or walk the commits between.
//!
//! Replaced values share their table's tag under the empty scheme id, which
//! names no scheme, so they never interleave with a scheme's current rows.
use std::sync::Arc;

use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::naming_pages::codec::{NamingCodec, Reader, Writer};
use crate::lineage::naming_pages::tables::scoped_prefix;
use crate::lineage::tiered::{
    CommitKeyedRow, HiddenCommits, NamingBaseLink, NamingReadScope, RowRef, RowView, TieredMap,
};

use super::scheme_groups::SchemeKey;

/// A value and the commit that wrote it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Written<V> {
    pub(super) since: CommitId,
    pub(super) value: V,
}

impl<V> std::ops::Deref for Written<V> {
    type Target = V;

    fn deref(&self) -> &V {
        &self.value
    }
}

impl<V: NamingCodec> NamingCodec for Written<V> {
    fn write(&self, out: &mut Writer) {
        self.since.write(out);
        self.value.write(out);
    }
    fn read(input: &mut Reader<'_>) -> Result<Self, Cause> {
        Ok(Self {
            since: NamingCodec::read(input)?,
            value: NamingCodec::read(input)?,
        })
    }
}

/// The table picks among a row's values itself, so each side shows every row.
impl<V> CommitKeyedRow for Written<V> {
    fn view(&self, _: &HiddenCommits) -> RowView<Self> {
        RowView::Whole
    }
}

/// A row and the commit that replaced its value.
pub(super) type ReplacedKey<K> = SchemeKey<(SchemeKey<K>, CommitId)>;

#[derive(Debug, Eq, PartialEq)]
pub(super) struct GroupTable<K: Ord, V> {
    pub(super) current: TieredMap<SchemeKey<K>, Written<V>>,
    pub(super) replaced: TieredMap<ReplacedKey<K>, Written<V>>,
    /// The newest commit whose replaced values the base holds, when this table
    /// began hiding commits.
    paged_through: Option<CommitId>,
}

/// The page prefix of scheme `id`'s replaced rows in `table`.
pub(super) fn replaced_prefix(table: u8, id: &str) -> Vec<u8> {
    replaced_under(&scoped_prefix(table, id))
}

/// The replaced rows' prefix for the current rows under `prefix`.
fn replaced_under(prefix: &[u8]) -> Vec<u8> {
    let mut replaced = scoped_prefix(prefix[0], "");
    replaced.extend_from_slice(&prefix[1..]);
    replaced
}

impl<K, V> GroupTable<K, V>
where
    K: NamingCodec + Ord + Clone,
    V: NamingCodec + Clone,
{
    pub(super) fn over(table: u8, base: Option<NamingBaseLink>) -> Self {
        Self {
            current: TieredMap::over(table, base.clone()),
            replaced: TieredMap::over(table, base),
            paged_through: None,
        }
    }

    /// Complexity: O(1): both sides are shared copy-on-write.
    pub(super) fn fork(&self, base: Option<NamingBaseLink>) -> Self {
        Self {
            current: self.current.fork(base.clone()),
            replaced: self.replaced.fork(base),
            paged_through: self.paged_through,
        }
    }

    pub(super) fn hide_commits(
        &mut self,
        commits: Arc<HiddenCommits>,
        paged_through: Option<CommitId>,
    ) {
        self.current.hide_commits(commits);
        self.paged_through = paged_through;
    }

    fn replaced_key(row: SchemeKey<K>, commit: CommitId) -> ReplacedKey<K> {
        (String::new(), (row, commit))
    }

    /// `row`'s replaced row key, the longest either side files it under.
    pub(super) fn longest_row_key(&self, row: SchemeKey<K>) -> Vec<u8> {
        self.replaced
            .row_key(&Self::replaced_key(row, CommitId(u64::MAX)))
    }

    /// The first replaced value at or above `from` under `prefix`.
    ///
    /// Complexity: O(log N), and at most one page fault per delta layer.
    fn first_replaced(
        &self,
        from: &ReplacedKey<K>,
        prefix: &[u8],
        scope: &NamingReadScope<'_>,
    ) -> Result<Option<(ReplacedKey<K>, Written<V>)>, Cause> {
        let mut first = None;
        self.replaced
            .scan_prefix_funded(from, prefix, scope, |key, value| {
                first = Some((key, value.into_owned()));
                Ok(false)
            })?;
        Ok(first)
    }

    /// The first value of `from`'s row a resident commit at or above it
    /// replaced, moving `from` to that commit.
    fn next_resident(
        &self,
        from: &mut ReplacedKey<K>,
        scope: &NamingReadScope<'_>,
    ) -> Result<Option<&Written<V>>, Cause> {
        loop {
            scope.admit_fault(1, 0)?;
            let Some((key, slot)) = self.replaced.resident_at_or_above(from) else {
                return Ok(None);
            };
            if key.1 .0 != from.1 .0 {
                return Ok(None);
            }
            from.1 .1 = key.1 .1;
            match slot {
                Some(value) => return Ok(Some(value)),
                None => from.1 .1 .0 += 1,
            }
        }
    }

    /// The value of a `row` whose current row does not stand: what the first
    /// hidden commit since the branch's last own write replaced. The base holds
    /// nothing a branch replaced after it began hiding commits, so it is sought
    /// once at most.
    ///
    /// Complexity: O(log N) for each hidden range that wrote the row.
    fn restored(
        &self,
        row: &SchemeKey<K>,
        hidden: &HiddenCommits,
        scope: &NamingReadScope<'_>,
    ) -> Result<Option<Written<V>>, Cause> {
        let Some(first) = hidden.next_after(CommitId(0)) else {
            return Ok(None);
        };
        let mut at = Self::replaced_key(row.clone(), CommitId(first.0.saturating_add(1)));
        let mut paged = self.paged_through.is_some_and(|paged| first < paged);
        let mut restored = None;
        loop {
            let value = if std::mem::take(&mut paged) {
                let prefix = replaced_under(&self.current.row_key(row));
                let found = self.first_replaced(&at, &prefix, scope)?;
                found.map(|(found, value)| {
                    at = found;
                    RowRef::Owned(value)
                })
            } else {
                self.next_resident(&mut at, scope)?.map(RowRef::Borrowed)
            };
            let Some(value) = value else {
                return Ok(restored.flatten());
            };
            let shown = !hidden.hides(value.since);
            at.1 .1 = match hidden.range_of(at.1 .1) {
                Some((_, through)) => {
                    restored.get_or_insert_with(|| shown.then(|| value.into_owned()));
                    through
                }
                None => {
                    restored = None;
                    let Some(after) = hidden.next_after(at.1 .1) else {
                        return Ok(None);
                    };
                    after
                }
            };
            at.1 .1 .0 = at.1 .1 .0.saturating_add(1);
        }
    }

    /// The value of `row`, owned when it was faulted or restored.
    pub(super) fn get_funded(
        &self,
        row: &SchemeKey<K>,
        scope: &NamingReadScope<'_>,
    ) -> Result<Option<RowRef<'_, Written<V>>>, Cause> {
        let current = self.current.get_funded(row, scope)?;
        match self.current.hidden() {
            Some(hidden) if current.as_ref().is_none_or(|at| hidden.hides(at.since)) => {
                Ok(self.restored(row, hidden, scope)?.map(RowRef::Owned))
            }
            _ => Ok(current),
        }
    }

    pub(super) fn get(&self, row: &SchemeKey<K>) -> Result<Option<Written<V>>, Cause> {
        let found = self.get_funded(row, &NamingReadScope::new())?;
        Ok(found.map(RowRef::into_owned))
    }

    /// As [`TieredMap::get_in`].
    pub(super) fn get_in<'s>(
        &'s self,
        row: &SchemeKey<K>,
        scope: &'s NamingReadScope,
    ) -> Option<&'s V>
    where
        V: Send + Sync + 'static,
    {
        let found = scope.hold(self.get_funded(row, scope))?;
        Some(&found.value)
    }

    /// Writes `value` at `commit` over `prior`, what `row` read before.
    pub(super) fn set(
        &mut self,
        commit: CommitId,
        row: SchemeKey<K>,
        prior: Option<Written<V>>,
        value: Option<V>,
    ) {
        if let Some(prior) = prior {
            let replaced = Self::replaced_key(row.clone(), commit);
            self.replaced.insert(replaced, prior);
        }
        match value {
            Some(value) => {
                let since = commit;
                self.current.insert(row, Written { since, value });
            }
            None => self.current.remove_blind(&row),
        }
    }

    /// Visits every row under `prefix` from `lower`, ascending, until `visit`
    /// returns `false`.
    ///
    /// Complexity: O(log N + visited rows), plus on a fork behind its source's
    /// head one seek for each row of the visited range some commit replaced.
    pub(super) fn scan(
        &self,
        lower: &SchemeKey<K>,
        prefix: &[u8],
        scope: &NamingReadScope<'_>,
        mut visit: impl FnMut(SchemeKey<K>, &V) -> Result<bool, Cause>,
    ) -> Result<(), Cause> {
        let Some(hidden) = self.current.hidden() else {
            return self
                .current
                .scan_prefix_funded(lower, prefix, scope, |key, row| visit(key, &row.value));
        };
        let under = replaced_under(prefix);
        let next_row = |row: SchemeKey<K>, commit: u64| {
            let from = Self::replaced_key(row, CommitId(commit));
            let next = self.first_replaced(&from, &under, scope)?;
            Ok::<_, Cause>(next.map(|((_, (row, _)), _)| row))
        };
        let mut replaced = next_row(lower.clone(), 0)?;
        let mut going = true;
        self.current
            .scan_prefix_funded(lower, prefix, scope, |key, row| {
                // A row without a current one may be restored before this one.
                while let Some(at) = replaced.take_if(|at| *at <= key) {
                    if at != key
                        && let Some(found) = self.get_funded(&at, scope)?
                    {
                        going = visit(at.clone(), &found.value)?;
                    }
                    if !going {
                        return Ok(false);
                    }
                    replaced = next_row(at, u64::MAX)?;
                }
                let shown = match hidden.hides(row.since) {
                    true => self.restored(&key, hidden, scope)?.map(RowRef::Owned),
                    false => Some(row),
                };
                if let Some(row) = shown {
                    going = visit(key, &row.value)?;
                }
                Ok(going)
            })?;
        while going && let Some(at) = replaced.take() {
            if let Some(found) = self.get_funded(&at, scope)? {
                going = visit(at.clone(), &found.value)?;
            }
            replaced = next_row(at, u64::MAX)?;
        }
        Ok(())
    }
}
