//! Predicate evidence is the disclosed opening answer, even for a miss.
//! The evaluator reads the accepted prefix, which can differ on both sides.
use super::{box_of, IndexProbe, IndexQuery, IndexSet};
use crate::rows::Draft;
use crate::schema::Schema;
use crate::Error;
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
    pub(crate) fn tracked(
        &self,
        schema: &Schema,
        (aspect, owner): (SchemaAspectId, Option<EntityId>),
        query: &IndexQuery,
        fence: Option<(&IndexSet, &mut Vec<IndexProbe>)>,
        audience: Option<Audience>,
        mut visible: impl FnMut(EntityId) -> Result<bool, Error>,
    ) -> Result<Vec<EntityId>, Error> {
        if matches!(query, IndexQuery::Neighbor { .. }) {
            let (found, range) = self.nearest(schema, aspect, owner, query, &mut visible)?;
            if let Some((base, log)) = fence {
                log.push(base.gap(schema, aspect, owner, range, audience, visible)?);
            }
            return Ok(found);
        }
        if let Some((base, log)) = fence {
            let seen = selection(base.answer(schema, query, aspect, owner)?, &mut visible)?;
            log.push(IndexProbe::Selection {
                audience,
                owner,
                aspect,
                query: query.clone(),
                seen,
            });
        }
        selection(self.answer(schema, query, aspect, owner)?, visible)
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
