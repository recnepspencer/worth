//! Disclosed queries: selection with filter, order and paging, aggregates,
//! BM25 ranking, spatial and ordered index probes and arenas. Hidden
//! rows never reach a filter, a page boundary, an aggregate or a score.
//!
//! An index probe narrows to the index's candidate rows only when every
//! indexed field is [`FieldPolicy::Open`], decided from the schema before
//! any candidate is read. Otherwise it falls back to evaluating the
//! predicate on every disclosed row of the aspect. Either way the predicate
//! reads only disclosed values, so both paths answer the same. On the
//! narrowed path the number of rows projected follows the index's answer
//! over open values; which path runs never depends on stored data.

use std::collections::BTreeSet;
use std::ops::{Range, RangeBounds};
use std::sync::Arc;

use worth_authz::{
    Aggregate, AggregateValue, DisclosedField, DisclosedRow, Disclosure, FieldAccess, FieldPolicy,
    Page, PageCursor, RankedRow, RowFilter, RowOrder, RowShape,
};
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_value::Value;

use super::lookup::DisclosedLookup;
use super::{DisclosedFields, ReadView};
use crate::indexes::{aabb_of, corpus_error, Arena, KeyRange};
use crate::rows::{aspect_key, directory_range, Cell, DirectoryRow, RowKey, Scope, NO_ITEM};
use crate::Error;

/// Which rows of one aspect a selection reads, and how it pages them.
#[derive(Clone, Copy)]
pub struct Select<'a> {
    aspect: SchemaAspectId,
    cluster: Option<u64>,
    filter: Option<&'a RowFilter>,
    order: Option<&'a RowOrder>,
    limit: usize,
    after: Option<&'a PageCursor>,
}

impl<'a> Select<'a> {
    pub fn new(aspect: SchemaAspectId) -> Self {
        Self {
            aspect,
            cluster: None,
            filter: None,
            order: None,
            limit: usize::MAX,
            after: None,
        }
    }

    #[must_use]
    pub fn in_cluster(mut self, cluster: u64) -> Self {
        self.cluster = Some(cluster);
        self
    }

    #[must_use]
    pub fn filter(mut self, filter: &'a RowFilter) -> Self {
        self.filter = Some(filter);
        self
    }

    #[must_use]
    pub fn order(mut self, order: &'a RowOrder) -> Self {
        self.order = Some(order);
        self
    }

    #[must_use]
    pub fn page(mut self, limit: usize, after: Option<&'a PageCursor>) -> Self {
        (self.limit, self.after) = (limit, after);
        self
    }
}

impl ReadView {
    /// Every row of `aspect` in `cluster` (or every cluster), with its
    /// stored values. Only the aspect's own table is read: in one cluster
    /// its contiguous key range there, across clusters each of its entities
    /// through the directory, so the cost follows the table, never the
    /// branch.
    pub(super) fn aspect_rows(
        &self,
        aspect: SchemaAspectId,
        cluster: Option<u64>,
    ) -> Result<Vec<(EntityId, Cell)>, Error> {
        let table = self.schema.aspect(aspect)?.table();
        let mut found = Vec::new();
        let Some(cluster) = cluster else {
            let mut placed = Vec::new();
            (self.rows()).scan(&directory_range(table), |key, row| {
                placed.push((key.entity(), row.cell().clone()));
            })?;
            for (entity, placement) in placed {
                let at = aspect_key(DirectoryRow::decode(&placement)?, entity, aspect);
                if let Some(row) = self.rows().get(&at)? {
                    found.push((entity, row.cell().clone()));
                }
            }
            return Ok(found);
        };
        let range = RowKey::tables_range(Scope::Branch, cluster, [table, table]);
        self.rows().scan(&range, |key, row| {
            if key.aspect() == aspect && key.item() == NO_ITEM {
                found.push((key.entity(), row.cell().clone()));
            }
        })?;
        Ok(found)
    }

    /// The visible rows of `rows` as the audience observes them.
    fn project(
        &self,
        disclosure: &Disclosure<'_>,
        shape: &RowShape,
        rows: &[(EntityId, Cell)],
    ) -> Result<Vec<DisclosedRow>, Error> {
        let mut disclosed = Vec::with_capacity(rows.len());
        for (entity, cell) in rows {
            if let DisclosedLookup::Visible(at) = self.locate_in(*entity, disclosure)? {
                disclosed.extend(disclosure.project(at.row(), shape, cell)?);
            }
        }
        // Only rows the audience observes count as disclosed: a row whose
        // every field it may not read tells nothing, set or not.
        let observed = disclosed.iter().filter(|row| row.observed()).count();
        self.note_projected(rows.len(), observed);
        Ok(disclosed)
    }

    /// Every visible row the selection reads, filtered, before paging.
    fn disclosed(&self, select: &Select<'_>) -> Result<Vec<DisclosedRow>, Error> {
        let found = self.aspect_rows(select.aspect, select.cluster)?;
        let shape = self.shape(select.aspect)?;
        let rows = self.disclose(|disclosure| self.project(disclosure, &shape, &found))?;
        Ok(match select.filter {
            Some(filter) => filter.retain(rows)?,
            None => rows,
        })
    }

    /// One page of the selection, in its order.
    pub fn select(&self, select: &Select<'_>) -> Result<Page, Error> {
        let order = select.order.cloned().unwrap_or_default();
        Ok(order.page(self.disclosed(select)?, select.limit.max(1), select.after)?)
    }

    pub fn aggregate(
        &self,
        select: &Select<'_>,
        aggregate: Aggregate,
    ) -> Result<AggregateValue, Error> {
        Ok(aggregate.over(&self.disclosed(select)?)?)
    }

    /// The `limit` best visible rows of the text index on `aspect`. The
    /// corpus is partitioned by scope and ranks under the disclosure, so a
    /// withheld field contributes no term and no statistic.
    pub fn rank(
        &self,
        aspect: SchemaAspectId,
        query: &[&str],
        limit: usize,
    ) -> Result<Vec<RankedRow>, Error> {
        let Some(corpus) = self
            .selected
            .snapshot
            .indexes
            .corpus(&self.schema, aspect)?
        else {
            return Ok(Vec::new());
        };
        self.disclose(|disclosure| corpus.rank(query, disclosure, limit).map_err(corpus_error))
    }

    /// Whether an index's candidates may stand in for every row of an
    /// aspect whose indexed `fields` have `shape`'s policies: only when every
    /// indexed field is [`FieldPolicy::Open`], so which rows are candidates
    /// cannot depend on a field any audience may have withheld. Decided from
    /// the schema alone, never from the candidates themselves.
    pub(super) fn narrows(shape: &RowShape, fields: &Range<usize>) -> bool {
        fields
            .clone()
            .all(|field| shape.policy(field) == Some(FieldPolicy::Open))
    }

    /// Project the probed aspect once per candidate and read the requested
    /// fields of each match from the same bundle under the same disclosure.
    pub(super) fn probe<K: Ord>(
        &self,
        aspect: SchemaAspectId,
        fields: Range<usize>,
        aspects: &[SchemaAspectId],
        candidates: impl FnOnce() -> Result<Option<Vec<EntityId>>, Error>,
        matches: impl Fn(&[Option<&Value>]) -> Result<Option<K>, Error>,
    ) -> Result<Vec<DisclosedFields>, Error> {
        let shape = self.shape(aspect)?;
        let selection = self.selection(aspects)?;
        let candidates = match Self::narrows(&shape, &fields) {
            true => candidates()?,
            false => None,
        };
        let ids = match candidates {
            Some(ids) => ids,
            None => self.table_candidates(self.schema.aspect(aspect)?.table(), None)?,
        };
        self.disclose(|disclosure| {
            let mut found = Vec::new();
            self.visit_projected(ids, aspect, &shape, disclosure, |row, bundle| {
                let values: Vec<_> = fields
                    .clone()
                    .map(|field| row.field(field).and_then(DisclosedField::value))
                    .collect();
                if let Some(key) = matches(&values)? {
                    let projected =
                        selection.read(disclosure, row.row(), Some(bundle), Some((aspect, row)))?;
                    found.push((key, projected));
                }
                Ok(())
            })?;
            self.note_fields(found.len(), aspects.len());
            found.sort_unstable_by(|(a, left), (b, right)| {
                (a, left.0.entity()).cmp(&(b, right.0.entity()))
            });
            Ok(found.into_iter().map(|(_, row)| row).collect())
        })
    }

    /// Visible entities whose disclosed `aspect` box meets `query`, in
    /// entity order.
    pub fn spatial(&self, aspect: SchemaAspectId, query: &Aabb) -> Result<Vec<EntityId>, Error> {
        self.spatial_fields(aspect, query, &[]).map(entity_ids)
    }

    /// Requested fields of the rows whose disclosed box meets the query.
    pub fn spatial_fields(
        &self,
        aspect: SchemaAspectId,
        query: &Aabb,
        aspects: &[SchemaAspectId],
    ) -> Result<Vec<DisclosedFields>, Error> {
        let candidates = || {
            self.selected
                .snapshot
                .indexes
                .spatial(&self.schema, aspect, query)
        };
        self.probe(aspect, 0..6, aspects, candidates, |corners| {
            let Some(corners) = disclosed(corners) else {
                return Ok(None);
            };
            Ok(aabb_of(&corners)?.intersects(query).then_some(()))
        })
    }

    /// Visible entities whose disclosed `field` of `aspect` lies in
    /// `range`, in value order. Either end may be open: an open end reaches
    /// every value of the other end's kind, and a range whose ends are of
    /// two kinds holds nothing.
    pub fn ordered(
        &self,
        aspect: SchemaAspectId,
        field: usize,
        range: impl RangeBounds<Value>,
    ) -> Result<Vec<EntityId>, Error> {
        let Some(range) = KeyRange::of(&range) else {
            return Ok(Vec::new());
        };
        let candidates = || {
            self.selected
                .snapshot
                .indexes
                .ordered_range(&self.schema, aspect, field, &range)
        };
        self.probe(aspect, field..field + 1, &[], candidates, |value| {
            Ok(value
                .first()
                .copied()
                .flatten()
                .and_then(Value::ordered_key)
                .filter(|key| range.contains(key)))
        })
        .map(entity_ids)
    }

    /// The dense arena of `aspect` in `cluster`, holding only the visible
    /// entities that disclose every one of its fields.
    pub fn arena(&self, aspect: SchemaAspectId, cluster: u64) -> Result<Option<Arc<Arena>>, Error> {
        let Some(part) = self
            .selected
            .snapshot
            .indexes
            .arena(&self.schema, aspect, cluster)?
        else {
            return Ok(None);
        };
        let shape = self.shape(aspect)?;
        let fields = 0..part.width();
        let kept: BTreeSet<EntityId> = self.disclose(|disclosure| {
            let mut kept = BTreeSet::new();
            for &entity in part.entities() {
                let DisclosedLookup::Visible(at) = self.locate_in(entity, disclosure)? else {
                    continue;
                };
                let row = disclosure.row(at.row(), &shape)?;
                let discloses = row.is_visible()
                    && fields
                        .clone()
                        .all(|field| row.field_access(field) == FieldAccess::Observed);
                if discloses {
                    kept.insert(entity);
                }
            }
            Ok(kept)
        })?;
        if kept.len() == part.entities().len() {
            return Ok(Some(part));
        }
        Ok(Some(Arc::new(part.retain(|entity| kept.contains(&entity)))))
    }
}

/// Every value of `values`, when each was disclosed.
pub(super) fn disclosed(values: &[Option<&Value>]) -> Option<Vec<Value>> {
    values.iter().map(|value| value.cloned()).collect()
}

pub(super) fn entity_ids(rows: Vec<DisclosedFields>) -> Vec<EntityId> {
    rows.into_iter().map(|(row, _)| row.entity()).collect()
}
