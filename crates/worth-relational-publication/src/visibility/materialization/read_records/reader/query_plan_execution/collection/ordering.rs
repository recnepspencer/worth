//! The bounded max-heap retains only the first page-width keys after the cursor.
use super::{
    borrowed, funding::Funding, predicate::compare_work, Cause, CollectionRead, PredicateState,
    QueryPlanDenial,
};
use std::cmp::Ordering;
use worth_execution::ExecutionMemoryReservation;
use worth_foundational::facade::AspectValue;
use worth_relational_contracts::internal_port::{
    identity::data::{EntityId, KindId},
    query::data::collection_plan::*,
};
use worth_relational_storage::internal_port::storage::data::RecordLifecycleState;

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
        read: &mut CollectionRead,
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
                            read.key(entity, plan.scope.kind, fields(plan), funding)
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
        read: &mut CollectionRead,
        (position, entity): (usize, EntityId),
        plan: &RelationalQueryPlan<'_>,
        anchor: Option<&HeldKey>,
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<(), QueryPlanDenial> {
        let fields = fields(plan);
        let mut row = read.key(entity, plan.scope.kind, fields, funding)?;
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
        read: &mut CollectionRead,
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
        if self.width.is_none() {
            for root in (0..self.rows.len() / 2).rev() {
                sift(&mut self.rows, root, &mut compare)?;
            }
        }
        for end in (1..self.rows.len()).rev() {
            self.rows.swap(0, end);
            sift_down(&mut self.rows[..end], &mut compare)?;
        }
        Ok(())
    }
}

fn fields<'a>(plan: &'a RelationalQueryPlan<'_>) -> &'a [QueryOrderField] {
    plan.ordering
        .as_ref()
        .map_or(&[], |ordering| ordering.fields)
}

type Compare<'a> = dyn FnMut(&HeldKey, &HeldKey) -> Result<Ordering, QueryPlanDenial> + 'a;

fn sift_down(rows: &mut [HeldKey], compare: &mut Compare<'_>) -> Result<(), QueryPlanDenial> {
    sift(rows, 0, compare)
}

fn sift(
    rows: &mut [HeldKey],
    mut root: usize,
    compare: &mut Compare<'_>,
) -> Result<(), QueryPlanDenial> {
    while root < rows.len() / 2 {
        let mut child = root * 2 + 1;
        if child + 1 < rows.len() && compare(&rows[child + 1], &rows[child])? == Ordering::Greater {
            child += 1;
        }
        if compare(&rows[child], &rows[root])? != Ordering::Greater {
            break;
        }
        rows.swap(root, child);
        root = child;
    }
    Ok(())
}

impl CollectionRead {
    fn key(
        &mut self,
        entity: EntityId,
        kind: KindId,
        fields: &[QueryOrderField],
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<HeldKey, QueryPlanDenial> {
        let mut values = Vec::new();
        let mut memory = None;
        if !fields.is_empty() {
            memory = funding.reserve((fields.len() * size_of::<AspectValue>()) as u64)?;
            values
                .try_reserve_exact(fields.len())
                .map_err(|_| Cause::AllocationFailed)?;
            let projection = self.projection.clone();
            funding.work(
                projection
                    .exact_entity_state_read_work_bound()
                    .ok_or(QueryPlanDenial::Unavailable)?,
            )?;
            projection
                .read_exact_entity_state(funding.request, entity, |metadata, state| {
                    if metadata.entity_id != entity
                        || metadata.kind_id != kind
                        || metadata.lifecycle != RecordLifecycleState::Live
                    {
                        return Err(QueryPlanDenial::Unavailable);
                    }
                    for term in fields {
                        let value = self
                            .field_value(kind, state, &term.field, funding)?
                            .ok_or(QueryPlanDenial::Unavailable)?;
                        funding.work(1 + value.semantic_byte_width() as u64)?;
                        funding.grow(&mut memory, value.owned_allocation_capacity_bytes())?;
                        values.push(value.clone());
                    }
                    Ok(())
                })
                .map_err(borrowed)?
                .ok_or(QueryPlanDenial::Unavailable)??;
        }
        Ok(HeldKey {
            key: KeysetCursor { values, entity },
            position: 0,
            _memory: memory,
        })
    }

    fn compare_keys(
        &mut self,
        left: &KeysetCursor,
        right: &KeysetCursor,
        fields: &[QueryOrderField],
        funding: &mut Funding<'_, '_, '_, '_, '_, '_>,
    ) -> Result<Ordering, QueryPlanDenial> {
        for ((left, right), term) in left.values.iter().zip(&right.values).zip(fields) {
            funding.work(compare_work(left, right))?;
            self.ordering_comparisons += 1;
            let comparison = left.cmp(right);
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
