//! Predicate evidence is the disclosed opening answer, even for a miss.
//! The evaluator reads the accepted prefix, which can differ on both sides.
use super::{box_of, IndexProbe, IndexQuery, IndexSet, IndexSlot};
use crate::regions::Lane;
use crate::rows::Draft;
use crate::schema::Schema;
use crate::Error;
use std::sync::Arc;
use worth_authz::Audience;
use worth_id::{EntityId, SchemaAspectId};

/// Preserve entity order and propagate disclosure failures.
pub(crate) fn selection(
    ids: Vec<EntityId>,
    mut visible: impl FnMut(EntityId) -> Result<bool, Error>,
) -> Result<Vec<EntityId>, Error> {
    ids.into_iter()
        .filter_map(|id| visible(id).map(|allowed| allowed.then_some(id)).transpose())
        .collect()
}

impl IndexSet {
    /// The same disclosure closure, lane and query apply on both sides of
    /// one tracked read. Only share answers from identical immutable roots.
    fn shared_source(&self, base: &Self, schema: &Schema, lane: Lane, query: &IndexQuery) -> bool {
        if std::ptr::eq(self, base) {
            return true;
        }
        let Lane::Global(aspect) = lane else {
            return self.partitions.shares_root(&base.partitions);
        };
        let Some(at) = schema
            .indexes()
            .iter()
            .position(|d| d.aspect() == aspect && query.uses(d))
        else {
            return false;
        };
        match (self.slots.get(at), base.slots.get(at)) {
            (Some(IndexSlot::Spatial(a)), Some(IndexSlot::Spatial(b))) => Arc::ptr_eq(a, b),
            (Some(IndexSlot::Grids(a)), Some(IndexSlot::Grids(b))) => Arc::ptr_eq(a, b),
            (Some(IndexSlot::Interval(a)), Some(IndexSlot::Interval(b))) => Arc::ptr_eq(a, b),
            (Some(IndexSlot::Multikey(a)), Some(IndexSlot::Multikey(b))) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }

    pub(crate) fn tracked(
        &self,
        schema: &Schema,
        lane: Lane,
        query: &IndexQuery,
        fence: Option<(&IndexSet, &mut Vec<IndexProbe>)>,
        audience: Option<Audience>,
        mut visible: impl FnMut(EntityId) -> Result<bool, Error>,
    ) -> Result<Vec<EntityId>, Error> {
        if matches!(query, IndexQuery::Neighbor { .. }) {
            let (found, range) = self.nearest(schema, lane, query, &mut visible)?;
            if let Some((base, log)) = fence {
                log.push(base.gap(schema, lane, range, audience, visible)?);
            }
            return Ok(found);
        }
        if let Some((base, log)) = fence {
            let seen = selection(base.answer(schema, query, lane)?, &mut visible)?;
            let shared = self
                .shared_source(base, schema, lane, query)
                .then(|| seen.clone());
            log.push(IndexProbe::Selection {
                audience,
                lane,
                query: query.clone(),
                seen,
            });
            if let Some(found) = shared {
                return Ok(found);
            }
        }
        selection(self.answer(schema, query, lane)?, visible)
    }

    pub(crate) fn refine(
        schema: &Schema,
        rows: &mut Draft,
        aspect: SchemaAspectId,
        query: &IndexQuery,
        found: Vec<EntityId>,
    ) -> Result<Vec<EntityId>, Error> {
        let IndexQuery::Overlap(_, area, _) = query else {
            return Ok(found);
        };
        let decl = schema.aspect(aspect)?;
        let [source, ..] = decl.index_sources() else {
            return Err(Error::Schema("overlap requires a box source"));
        };
        // A grid false positive is not a row read by the evaluator. Fence
        // its source at publication but invalidate within the wave only
        // against the exact old and new bounds below.
        let mut hits = Vec::new();
        for id in found {
            let cell = rows.aspect_cell(id, *source)?;
            let bounds = box_of(decl, cell.as_deref())?
                .ok_or(Error::Corrupt("spatial index row lacks a box"))?;
            if worth_id::closed_extents_meet((&area.0, &area.1), (&bounds.0, &bounds.1)) {
                hits.push(id);
            }
        }
        Ok(hits)
    }
}

impl IndexSet {
    /// The only posting keys are true (unresolved) and false (confirmed
    /// break). Clear ignores confirmed breaks. Never enumerate live rows.
    pub(crate) fn broken(
        &self,
        schema: &Schema,
        fields: &[crate::StandingField],
        owner: Option<EntityId>,
        mut fence: Option<(&IndexSet, &mut Vec<IndexProbe>)>,
    ) -> Result<Vec<(EntityId, crate::StandingField)>, Error> {
        use worth_value::Value;
        let mut failures = Vec::new();
        for &field in fields {
            if owner.is_some_and(|id| id.table() != field.owner.unwrap_or(field.table)) {
                continue;
            }
            let lane = Lane::of(field.standing, owner.filter(|_| field.owner.is_some()));
            let query = if field.clear {
                IndexQuery::Exact(Value::Bool(true))
            } else {
                IndexQuery::Any(vec![Value::Bool(true), Value::Bool(false)])
            };
            let track = fence.as_mut().map(|(base, log)| (*base, &mut **log));
            let hits = self.tracked(schema, lane, &query, track, None, |_| Ok(true))?;
            failures.extend(
                hits.into_iter()
                    .filter(|id| field.owner.is_some() || owner.is_none_or(|o| o == *id))
                    .map(|id| (id, field)),
            );
        }
        // Stable sort preserves the compiled field order for ties.
        failures.sort_by_key(|(id, field)| (field.table, *id));
        Ok(failures)
    }
}
