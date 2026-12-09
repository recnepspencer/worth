//! Disclosed queries: selection with filter, order and paging, aggregates,
//! BM25 ranking, spatial and ordered index probes, orbits and arenas. Hidden
//! rows never reach a filter, a page boundary, an aggregate or a score.

use std::sync::Arc;

use worth_authz::{
    Aggregate, AggregateValue, DisclosedRow, Page, PageCursor, RankedRow, RowFilter, RowOrder,
    RowRef,
};
use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_value::Value;

use super::ReadView;
use crate::constraints::{in_range, out_range};
use crate::indexes::{component_of, Arena};
use crate::rows::{RowKey, Scope, NO_ITEM, RESERVED_CLUSTERS};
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
    /// Every visible row the selection reads, filtered, before paging.
    fn disclosed(&self, select: &Select<'_>) -> Result<Vec<DisclosedRow>, Error> {
        let (low, high) = select
            .cluster
            .map_or((0, RESERVED_CLUSTERS - 1), |cluster| (cluster, cluster));
        let first = RowKey::new(Scope::Branch, low, NO_ITEM, SchemaAspectId::new(0));
        let last = RowKey::new(
            Scope::Branch,
            high,
            EntityId::new(worth_id::TableId::new(u32::MAX), u64::MAX, u32::MAX),
            SchemaAspectId::new(u32::MAX),
        );
        let mut found = Vec::new();
        self.rows().scan(&(first..=last), |key, row| {
            if key.aspect() == select.aspect && key.item() == NO_ITEM {
                found.push((key.entity(), row.cell().clone()));
            }
        });
        let shape = self.shape(select.aspect)?;
        let mut rows = Vec::with_capacity(found.len());
        self.disclose(|disclosure| {
            for (entity, cell) in &found {
                let Some(placement) = self.placement(*entity)? else {
                    continue;
                };
                rows.extend(disclosure.project(
                    RowRef::new(*entity, placement.scope),
                    &shape,
                    cell,
                )?);
            }
            Ok(())
        })?;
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

    /// The `limit` best visible rows of the text index on `aspect`.
    pub fn rank(
        &self,
        aspect: SchemaAspectId,
        query: &[&str],
        limit: usize,
    ) -> Result<Vec<RankedRow>, Error> {
        let Some(corpus) = self.selected.snapshot.indexes.corpus(&self.schema, aspect) else {
            return Ok(Vec::new());
        };
        self.disclose(|disclosure| Ok(corpus.rank(query, disclosure, limit)?))
    }

    fn visible(&self, entities: Vec<EntityId>) -> Result<Vec<EntityId>, Error> {
        let shape = worth_authz::RowShape::new([]);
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

    /// Visible entities whose `aspect` box meets `query`.
    pub fn spatial(&self, aspect: SchemaAspectId, query: &Aabb) -> Result<Vec<EntityId>, Error> {
        self.visible(
            self.selected
                .snapshot
                .indexes
                .spatial(&self.schema, aspect, query),
        )
    }

    /// Visible entities whose `field` of `aspect` lies in `low..=high`.
    pub fn ordered(
        &self,
        aspect: SchemaAspectId,
        field: usize,
        low: &Value,
        high: &Value,
    ) -> Result<Vec<EntityId>, Error> {
        self.visible(self.selected.snapshot.indexes.ordered_range(
            &self.schema,
            aspect,
            field,
            low,
            high,
        ))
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
            rows.scan(&out_range(entity, relation), |key, _| next.push(key.item()));
            rows.scan(&in_range(entity, relation), |key, _| next.push(key.item()));
        });
        component
            .map(|members| self.visible(members.into_iter().collect()))
            .transpose()
    }

    /// The dense arena of `aspect` in `cluster`, holding only visible
    /// entities.
    pub fn arena(&self, aspect: SchemaAspectId, cluster: u64) -> Result<Option<Arc<Arena>>, Error> {
        let Some(part) = self
            .selected
            .snapshot
            .indexes
            .arena(&self.schema, aspect, cluster)
        else {
            return Ok(None);
        };
        let visible = self.visible(part.entities().to_vec())?;
        if visible.len() == part.entities().len() {
            return Ok(Some(part));
        }
        let keep: std::collections::BTreeSet<EntityId> = visible.into_iter().collect();
        Ok(Some(Arc::new(part.retain(|entity| keep.contains(&entity)))))
    }
}
