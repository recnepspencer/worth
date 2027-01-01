//! One page's rows. When an index lists them in the query's order, the page
//! reads only as far as its last row needs; otherwise it reads every
//! candidate and keeps the first of them.

use worth_authz::{PageCursor, SortKey};
use worth_exec::Work;
use worth_id::EntityId;
use worth_relational::OrderedScan;
use worth_value::KeyRange;

use super::access::{ListedKeys, RowSource};
use super::matcher::Matcher;
use super::{Paging, QueryPlan};
use crate::disclose::{decode, Slots};
use crate::Error;

/// An admitted row by its position in the query's order.
type Positioned = (SortKey, (EntityId, Slots));

/// What a page was drawn from.
pub(super) struct Found {
    pub(super) rows: Vec<Positioned>,
    pub(super) plan: QueryPlan,
    pub(super) source: RowSource,
    pub(super) ranges: Option<Vec<KeyRange>>,
}

impl Matcher<'_> {
    /// Admitted rows that hold the page following `after`, and one more
    /// when the query admits one.
    pub(super) fn page_rows(
        &self,
        paging: &Paging,
        after: Option<&PageCursor>,
        work: &Work,
    ) -> Result<Found, Error> {
        let source = self.source()?;
        if let RowSource::Listed { keys, .. } = &source
            && keys.order().is_some()
            && paging.limit() != usize::MAX
            && let Some((rows, read)) = self.listed(paging, after, keys, work)?
        {
            return Ok(Found {
                rows,
                plan: source.plan(),
                source,
                ranges: Some(read),
            });
        }
        let (candidates, plan) = self.candidates(work)?;
        let mut rows = Vec::with_capacity(candidates.len().min(paging.limit()));
        for (row, slots) in candidates {
            if self.admits(&slots)? {
                rows.push((paging.key(row.entity(), &slots), (row.entity(), slots)));
            }
        }
        let ranges = match &source {
            RowSource::Listed { keys, .. } if plan != QueryPlan::Scan => keys.ranges(None),
            RowSource::Listed { .. } | RowSource::Spatial { .. } | RowSource::Table => None,
        };
        Ok(Found {
            rows,
            plan,
            source,
            ranges,
        })
    }

    /// Reads the index in batches until the page is decided, and answers
    /// with the key ranges that decided it. `None` when no key of the
    /// index can hold a bound of the call.
    fn listed(
        &self,
        paging: &Paging,
        after: Option<&PageCursor>,
        keys: &ListedKeys,
        work: &Work,
    ) -> Result<Option<(Vec<Positioned>, Vec<KeyRange>)>, Error> {
        let position = after.map(PageCursor::position);
        let (Some(ranges), Some(order)) = (keys.ranges(position), keys.order()) else {
            return Ok(None);
        };
        let aspects = self.aspects()?;
        let growth_limit = self.core.query_policy().batch_growth_limit.get();
        let wanted = paging.limit().saturating_add(1);
        let mut found: Vec<Positioned> = Vec::new();
        let mut scan = OrderedScan {
            index: keys.aspect,
            ranges: &ranges,
            reverse: keys.reversed(),
            after: position.and_then(|at| keys.entry(at)),
            limit: Some(wanted),
            aspects: &aspects,
            bytes: self.projection_bytes(1),
        };
        loop {
            let Some(listed) = self.view.scan_ordered(&scan, work)? else {
                return Ok(None);
            };
            let read = listed.read().to_vec();
            let next = listed.next().cloned();
            let mut last = None;
            for (row, slots) in decode(self.selection(), listed.into_rows())? {
                let key = paging.key(row.entity(), &slots);
                if position.is_none_or(|at| paging.precedes(at, &key)) && self.admits(&slots)? {
                    found.push((key.clone(), (row.entity(), slots)));
                }
                last = Some(key);
            }
            // Rows alike under the listed keys may still sort among each
            // other, so a page ends only past the last such run it needs.
            let decided = (found.get(wanted - 1).zip(last.as_ref())).is_some_and(|(end, last)| {
                order.is_exact()
                    || order
                        .keys()
                        .iter()
                        .any(|&at| end.0.value(at) != last.value(at))
            });
            if decided || next.is_none() {
                return Ok(Some((found, read)));
            }
            scan.after = next;
            scan.limit = scan
                .limit
                .map(|rows| rows.max(rows.saturating_mul(2).min(growth_limit)));
        }
    }
}
