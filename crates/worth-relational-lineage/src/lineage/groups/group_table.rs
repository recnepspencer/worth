//! Current group rows and the values later commits replaced, keyed by row
//! and replacing commit. Both page independently under the same table tag;
//! the empty scheme id separates replacements from current rows.
use std::sync::Arc;

use crate::contracts::history::data::coordinates::CommitId;
use crate::contracts::storage::data::storage_unavailable::RelationalStorageUnavailableCause as Cause;
use crate::lineage::naming_pages::codec::{NamingCodec, Reader, Writer};
use crate::lineage::naming_pages::tables::scoped_prefix;
use crate::lineage::tiered::{
    CommitKeyedRow, HiddenCommits, NamingBaseLink, NamingReadScope, RowRef, RowView, TieredMap,
};

use super::scheme_groups::SchemeKey;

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

pub(super) type ReplacedKey<K> = SchemeKey<(SchemeKey<K>, CommitId)>;

#[derive(Debug, Eq, PartialEq)]
pub(super) struct GroupTable<K: Ord, V> {
    pub(super) current: TieredMap<SchemeKey<K>, Written<V>>,
    pub(super) replaced: TieredMap<ReplacedKey<K>, Written<V>>,
    /// The cold base's group head while this table hides commits.
    paged_through: Option<CommitId>,
}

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

    /// Seeks the first replacement under `prefix` in O(log N) and at most
    /// one page fault per delta layer.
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

    fn resident_deletion(
        replaced: &TieredMap<ReplacedKey<K>, Written<V>>,
        row: &SchemeKey<K>,
    ) -> Option<CommitId> {
        let at = Self::replaced_key(row.clone(), CommitId(u64::MAX));
        let ((_, (key, commit)), _) = replaced.resident_at_or_below(&at)?;
        (key == row).then_some(*commit)
    }

    /// Drop shadows of rows the selected root already settled.
    pub(super) fn adopt_settlement(&mut self, settled: &HiddenCommits, paged: Option<CommitId>) {
        if self.current.base().is_none() {
            return;
        }
        self.current.discard_delta(|row, value| {
            let commit = value
                .as_ref()
                .map(|v| v.since)
                .or_else(|| Self::resident_deletion(&self.replaced, row));
            commit.is_some_and(|c| settled.hides(c))
        });
        self.replaced
            .discard_delta(|(_, (_, commit)), _| settled.hides(*commit));
        self.paged_through = paged;
    }

    /// Undo the last write's range. A birth has no prior outside that range.
    /// Uses ordered point seeks with at most one cold seek.
    fn restored(
        &self,
        row: &SchemeKey<K>,
        since: Option<CommitId>,
        hidden: &HiddenCommits,
        scope: &NamingReadScope<'_>,
    ) -> Result<Option<Written<V>>, Cause> {
        let last = match since {
            Some(since) => Some(since),
            None if self.current.base().is_none()
                || matches!(self.current.slot(row), Some(None)) =>
            {
                scope.admit_fault(1, 0)?;
                Self::resident_deletion(&self.replaced, row).or(self.paged_through)
            }
            None => self.paged_through,
        };
        let Some((after, through)) = last.and_then(|commit| hidden.range_of(commit)) else {
            return Ok(None);
        };
        let at = Self::replaced_key(row.clone(), CommitId(after.0 + 1));
        let prior = if self.paged_through.is_some_and(|paged| after < paged) {
            let prefix = replaced_under(&self.current.row_key(row));
            let found = self.first_replaced(&at, &prefix, scope)?;
            found
                .filter(|(key, _)| key.1 .1 <= through)
                .map(|(_, prior)| prior)
        } else {
            // Only the capture copy tombstones replacement keys.
            scope.admit_fault(1, 0)?;
            self.replaced
                .resident_at_or_above(&at)
                .and_then(|((_, (key, commit)), slot)| {
                    slot.as_ref()
                        .filter(|_| key == row && *commit <= through)
                        .cloned()
                })
        };
        Ok(prior.filter(|prior| !hidden.hides(prior.since)))
    }

    pub(super) fn get_funded(
        &self,
        row: &SchemeKey<K>,
        scope: &NamingReadScope<'_>,
    ) -> Result<Option<RowRef<'_, Written<V>>>, Cause> {
        let current = self.current.get_funded(row, scope)?;
        match self.current.hidden() {
            Some(hidden) if current.as_ref().is_none_or(|at| hidden.hides(at.since)) => Ok(self
                .restored(row, current.as_ref().map(|at| at.since), hidden, scope)?
                .map(RowRef::Owned)),
            _ => Ok(current),
        }
    }

    pub(super) fn get(&self, row: &SchemeKey<K>) -> Result<Option<Written<V>>, Cause> {
        let found = self.get_funded(row, &NamingReadScope::new())?;
        Ok(found.map(RowRef::into_owned))
    }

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

    /// Visits visible rows in ascending order until `visit` stops.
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
                    true => self
                        .restored(&key, Some(row.since), hidden, scope)?
                        .map(RowRef::Owned),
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
