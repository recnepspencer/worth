//! The bounded max-heap retains only the first page-width keys after the cursor.
pub mod read_order;
pub mod stable_read_order;
use read_order::ReadOrder;

use super::{funding::Funding, Cause, CollectionRead, PredicateState, QueryPlanDenial};
use std::cmp::Ordering;
use worth_execution::ExecutionMemoryReservation;
use worth_foundational::facade::AspectValue;
use worth_relational_contracts::internal_port::{
    identity::data::{EntityId, KindId},
    query::data::collection_plan::*,
};

pub(super) struct OrderedRows {
    rows: Vec<HeldKey>,
    _slots: Option<ExecutionMemoryReservation>,
    pub(super) has_more: bool,
    width: Option<usize>,
}

pub(super) struct HeldKey {
    pub(super) key: KeysetCursor,
    position: usize,
    _memory: Option<ExecutionMemoryReservation>,
}

impl OrderedRows {
    pub(super) fn new(
        plan: &RelationalQueryPlan<'_>,
        funding: &Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<Self, QueryPlanDenial> {
        let width = plan.window.as_ref().map(|window| window.page_width);
        if width == Some(0) {
            return Err(QueryPlanDenial::InvalidCursor);
        }
        let count = width.map_or(plan.scope.candidates.len(), |width| {
            width.min(plan.scope.candidates.len())
        });
        let slots = funding.reserve((count * size_of::<HeldKey>()) as u64)?;
        let mut rows = Vec::new();
        rows.try_reserve_exact(count)
            .map_err(|_| Cause::AllocationFailed)?;
        Ok(Self {
            rows,
            _slots: slots,
            has_more: false,
            width,
        })
    }

    pub(super) fn positions(&self) -> impl ExactSizeIterator<Item = usize> + '_ {
        self.rows.iter().map(|row| row.position)
    }

    pub(super) fn iter(&self) -> impl ExactSizeIterator<Item = &KeysetCursor> {
        self.rows.iter().map(|row| &row.key)
    }
}

impl OrderedRows {
    pub(super) fn resolve_anchor(
        &self,
        read: &mut CollectionRead<'_>,
        plan: &RelationalQueryPlan<'_>,
        predicates: &mut PredicateState,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<Option<HeldKey>, QueryPlanDenial> {
        match plan
            .window
            .as_ref()
            .and_then(|window| window.after.as_ref())
        {
            Some(QueryPageAfter::Cursor(cursor)) => {
                if cursor.values.len() != fields(plan).len() {
                    return Err(QueryPlanDenial::InvalidCursor);
                }
                for (value, term) in cursor.values.iter().zip(fields(plan)) {
                    funding.work(1)?;
                    if value.value_family() != term.field.family {
                        return Err(QueryPlanDenial::InvalidCursor);
                    }
                }
                Ok(None)
            }
            Some(QueryPageAfter::Entity(anchor)) => {
                for &entity in plan.scope.candidates {
                    funding.work(1)?;
                    if entity == *anchor {
                        return if read.accepts(entity, plan, predicates, funding)? {
                            read.key(entity, plan.scope.kind, Some(fields(plan)), funding)
                                .map(Some)
                        } else {
                            Err(QueryPlanDenial::InvalidCursor)
                        };
                    }
                }
                Err(QueryPlanDenial::InvalidCursor)
            }
            None => Ok(None),
        }
    }

    pub(super) fn consider(
        &mut self,
        read: &mut CollectionRead<'_>,
        (position, entity): (usize, EntityId),
        plan: &RelationalQueryPlan<'_>,
        anchor: Option<&HeldKey>,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<(), QueryPlanDenial> {
        let fields = fields(plan);
        let observes_order = plan.ordering.is_some() || plan.window.is_some();
        let mut row = read.key(
            entity,
            plan.scope.kind,
            observes_order.then_some(fields),
            funding,
        )?;
        row.position = position;
        let cursor = anchor.map(|row| &row.key).or_else(|| {
            match plan
                .window
                .as_ref()
                .and_then(|window| window.after.as_ref())
            {
                Some(QueryPageAfter::Cursor(cursor)) => Some(*cursor),
                _ => None,
            }
        });
        if let Some(cursor) = cursor
            && read.compare_keys(&row.key, cursor, fields, funding)? != Ordering::Greater
        {
            return Ok(());
        }
        let mut compare = |left: &HeldKey, right: &HeldKey| {
            read.compare_keys(&left.key, &right.key, fields, funding)
                .map(|order| order.then_with(|| left.position.cmp(&right.position)))
        };
        if self.width == Some(self.rows.len()) {
            self.has_more = true;
            if compare(&row, &self.rows[0])? == Ordering::Less {
                self.rows[0] = row;
                sift_down(&mut self.rows, &mut compare)?;
            }
        } else {
            self.rows.push(row);
            if self.width.is_some() {
                let mut child = self.rows.len() - 1;
                while child > 0 {
                    let parent = (child - 1) / 2;
                    if compare(&self.rows[child], &self.rows[parent])? != Ordering::Greater {
                        break;
                    }
                    self.rows.swap(child, parent);
                    child = parent;
                }
            }
        }
        Ok(())
    }

    pub(super) fn finish(
        &mut self,
        read: &mut CollectionRead<'_>,
        plan: &RelationalQueryPlan<'_>,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<(), QueryPlanDenial> {
        if self.width.is_none() && plan.ordering.is_none() {
            return Ok(());
        }
        let fields = fields(plan);
        let mut compare = |left: &HeldKey, right: &HeldKey| {
            read.compare_keys(&left.key, &right.key, fields, funding)
                .map(|order| order.then_with(|| left.position.cmp(&right.position)))
        };
        sort_rows(&mut self.rows, self.width.is_some(), &mut compare)
    }
}

fn fields<'a>(plan: &'a RelationalQueryPlan<'_>) -> &'a [QueryOrderField] {
    plan.ordering
        .as_ref()
        .map_or(&[], |ordering| ordering.fields)
}

type Compare<'a, Row> = dyn FnMut(&Row, &Row) -> Result<Ordering, QueryPlanDenial> + 'a;

pub(super) fn sort_rows<Row>(
    rows: &mut [Row],
    heapified: bool,
    compare: &mut Compare<'_, Row>,
) -> Result<(), QueryPlanDenial> {
    read_order::order(&mut SliceOrder { rows, compare }, heapified)
}

fn sift_down<Row>(rows: &mut [Row], compare: &mut Compare<'_, Row>) -> Result<(), QueryPlanDenial> {
    let count = rows.len();
    read_order::sift(&mut SliceOrder { rows, compare }, 0, count)
}

struct SliceOrder<'slice, 'compare, Row> {
    rows: &'slice mut [Row],
    compare: &'slice mut Compare<'compare, Row>,
}

impl<Row> ReadOrder for SliceOrder<'_, '_, Row> {
    type Error = QueryPlanDenial;
    fn positions(&self) -> usize {
        self.rows.len()
    }
    fn compare(&mut self, left: usize, right: usize) -> Result<Ordering, Self::Error> {
        (self.compare)(&self.rows[left], &self.rows[right])
    }
    fn swap(&mut self, left: usize, right: usize) -> Result<(), Self::Error> {
        self.rows.swap(left, right);
        Ok(())
    }
}

impl CollectionRead<'_> {
    pub(super) fn key(
        &mut self,
        entity: EntityId,
        kind: KindId,
        fields: Option<&[QueryOrderField]>,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<HeldKey, QueryPlanDenial> {
        let mut values = Vec::new();
        let mut memory = None;
        if fields.is_some() {
            self.witness.entity(entity, kind, funding)?;
        }
        if let Some(fields) = fields.filter(|fields| !fields.is_empty()) {
            memory = funding.reserve((fields.len() * size_of::<AspectValue>()) as u64)?;
            values
                .try_reserve_exact(fields.len())
                .map_err(|_| Cause::AllocationFailed)?;
            self.with_live_entity(entity, kind, funding, |read, state, funding| {
                for term in fields {
                    let value = read
                        .field(entity, kind, state, &term.field, funding)?
                        .ok_or(QueryPlanDenial::Unavailable)?;
                    values.push(read.copy_ordering_value(value, &mut memory, funding)?);
                }
                Ok(())
            })?;
        }
        Ok(HeldKey {
            key: KeysetCursor { values, entity },
            position: 0,
            _memory: memory,
        })
    }

    pub(super) fn compare_keys(
        &mut self,
        left: &KeysetCursor,
        right: &KeysetCursor,
        fields: &[QueryOrderField],
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<Ordering, QueryPlanDenial> {
        for ((left, right), term) in left.values.iter().zip(&right.values).zip(fields) {
            self.ordering_comparisons += 1;
            let comparison = self.compare_values(left, right, funding)?;
            if comparison != Ordering::Equal {
                return Ok(match term.direction {
                    QueryOrderDirection::Ascending => comparison,
                    QueryOrderDirection::Descending => comparison.reverse(),
                });
            }
        }
        funding.work(1)?;
        self.ordering_comparisons += 1;
        Ok(left.entity.cmp(&right.entity))
    }
}
