//! Disclosed queries: selection with filter, order and paging, aggregates,
//! BM25 ranking, spatial and ordered index probes, orbits and arenas. Hidden
//! rows never reach a filter, a page boundary, an aggregate or a score.
//!
//! An index probe narrows to the index's candidate rows only when that
//! cannot depend on a withheld field: every indexed field is
//! [`FieldPolicy::Open`], or every candidate lies in a partition the
//! audience reads [`PartitionAccess::Whole`]. Otherwise it falls back to
//! evaluating the predicate on every disclosed row of the aspect. Either
//! way the predicate reads only disclosed values, so both paths answer the
//! same.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use worth_authz::{
    Ability, Aggregate, AggregateValue, DisclosedField, DisclosedRow, Disclosure, FieldPolicy,
    Page, PageCursor, PartitionAccess, RankedRow, Rights, RowFilter, RowOrder, RowRef, RowShape,
};
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_value::Value;

use super::ReadView;
use crate::constraints::{aspect_key, in_range, out_range, Placement};
use crate::indexes::{aabb_of, component_of, ordered_bytes, Arena};
use crate::rows::{Cell, RowKey, Scope, NO_ITEM, RESERVED_CLUSTERS};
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
    /// stored values.
    fn aspect_rows(
        &self,
        aspect: SchemaAspectId,
        cluster: Option<u64>,
    ) -> Result<Vec<(EntityId, Cell)>, Error> {
        let (low, high) = cluster.map_or((0, RESERVED_CLUSTERS - 1), |cluster| (cluster, cluster));
        let first = RowKey::new(Scope::Branch, low, NO_ITEM, SchemaAspectId::new(0));
        let last = RowKey::new(
            Scope::Branch,
            high,
            EntityId::new(worth_id::TableId::new(u32::MAX), u64::MAX, u32::MAX),
            SchemaAspectId::new(u32::MAX),
        );
        let mut found = Vec::new();
        self.rows().scan(&(first..=last), |key, row| {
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
            let Some(placement) = self.placement(*entity)? else {
                continue;
            };
            disclosed.extend(disclosure.project(
                RowRef::new(*entity, placement.scope),
                shape,
                cell,
            )?);
        }
        self.note_projected(rows.len());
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
        self.disclose(|disclosure| Ok(corpus.rank(query, disclosure, limit)?))
    }

    /// Whether an index's `candidates` may stand in for every row of an
    /// aspect whose indexed `fields` have `shape`'s policies: only when
    /// which rows are candidates cannot depend on a withheld field.
    fn narrows(
        disclosure: &Disclosure<'_>,
        shape: &RowShape,
        fields: &Range<usize>,
        candidates: &[(EntityId, Placement)],
    ) -> bool {
        let policies = || fields.clone().map(|field| shape.policy(field));
        if policies().all(|policy| policy == Some(FieldPolicy::Open)) {
            return true;
        }
        if !policies()
            .all(|policy| matches!(policy, Some(FieldPolicy::Open | FieldPolicy::Sensitive)))
        {
            return false;
        }
        let needs = Rights::of(&[Ability::Read, Ability::ReadSensitive]);
        candidates.iter().all(|(_, placement)| {
            disclosure.partition_access(placement.scope, needs) == PartitionAccess::Whole
        })
    }

    /// The visible entities of `aspect` whose disclosed `fields` satisfy
    /// `matches`, which gives each match's sort key. `candidates` are an
    /// index's answer, or `None` without an index.
    fn probe<K: Ord>(
        &self,
        aspect: SchemaAspectId,
        fields: Range<usize>,
        candidates: Option<Vec<EntityId>>,
        matches: impl Fn(&[&Value]) -> Result<Option<K>, Error>,
    ) -> Result<Vec<EntityId>, Error> {
        let shape = self.shape(aspect)?;
        let placed = match candidates {
            Some(candidates) => {
                let mut placed = Vec::with_capacity(candidates.len());
                for entity in candidates {
                    if let Some(placement) = self.placement(entity)? {
                        placed.push((entity, placement));
                    }
                }
                Some(placed)
            }
            None => None,
        };
        self.disclose(|disclosure| {
            let rows = match placed {
                Some(placed) if Self::narrows(disclosure, &shape, &fields, &placed) => {
                    let mut rows = Vec::with_capacity(placed.len());
                    for (entity, placement) in placed {
                        if let Some(row) =
                            self.rows().get(&aspect_key(placement, entity, aspect))?
                        {
                            rows.push((entity, row.cell().clone()));
                        }
                    }
                    rows
                }
                _ => self.aspect_rows(aspect, None)?,
            };
            let mut found = Vec::new();
            for row in self.project(disclosure, &shape, &rows)? {
                let values: Option<Vec<&Value>> = fields
                    .clone()
                    .map(|field| row.field(field).and_then(DisclosedField::value))
                    .collect();
                if let Some(key) = values.map(|values| matches(&values)).transpose()?.flatten() {
                    found.push((key, row.row().entity()));
                }
            }
            found.sort_unstable();
            Ok(found.into_iter().map(|(_, entity)| entity).collect())
        })
    }

    fn visible(&self, entities: Vec<EntityId>) -> Result<Vec<EntityId>, Error> {
        let shape = RowShape::new([]);
        self.disclose(|disclosure| {
            let mut kept = Vec::with_capacity(entities.len());
            for entity in entities {
                let Some(placement) = self.placement(entity)? else {
                    continue;
                };
                if disclosure
                    .row(RowRef::new(entity, placement.scope), &shape)?
                    .is_visible()
                {
                    kept.push(entity);
                }
            }
            Ok(kept)
        })
    }

    /// Visible entities whose disclosed `aspect` box meets `query`, in
    /// entity order.
    pub fn spatial(&self, aspect: SchemaAspectId, query: &Aabb) -> Result<Vec<EntityId>, Error> {
        let candidates = self
            .selected
            .snapshot
            .indexes
            .spatial(&self.schema, aspect, query)?;
        self.probe(aspect, 0..6, candidates, |corners| {
            let corners: Vec<Value> = corners.iter().map(|&value| value.clone()).collect();
            Ok(aabb_of(&corners)?.intersects(query).then_some(()))
        })
    }

    /// Visible entities whose disclosed `field` of `aspect` lies in
    /// `low..=high`, in value order.
    pub fn ordered(
        &self,
        aspect: SchemaAspectId,
        field: usize,
        low: &Value,
        high: &Value,
    ) -> Result<Vec<EntityId>, Error> {
        let (Some(first), Some(last)) = (ordered_bytes(low), ordered_bytes(high)) else {
            return Ok(Vec::new());
        };
        let candidates =
            self.selected
                .snapshot
                .indexes
                .ordered_range(&self.schema, aspect, field, low, high)?;
        self.probe(aspect, field..field + 1, candidates, |value| {
            Ok(ordered_bytes(value[0]).filter(|key| (&first..=&last).contains(&key)))
        })
    }

    /// The visible entities connected to `start` through `relation` in
    /// either direction, or `None` once the component exceeds `limit`.
    pub fn orbit(
        &self,
        start: EntityId,
        relation: u32,
        limit: u64,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        let rows = self.rows();
        let component = component_of(start, limit, |entity, next| {
            rows.scan(&out_range(entity, relation), |key, _| next.push(key.item()))?;
            rows.scan(&in_range(entity, relation), |key, _| next.push(key.item()))
        })?;
        component
            .map(|members| self.visible(members.into_iter().collect()))
            .transpose()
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
                let Some(placement) = self.placement(entity)? else {
                    continue;
                };
                let row = disclosure.row(RowRef::new(entity, placement.scope), &shape)?;
                let discloses = row.is_visible()
                    && fields.clone().all(|field| {
                        shape.policy(field) != Some(FieldPolicy::Secret)
                            && row.field_mask().influence_bit(field)
                    });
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
