//! Answering an index probe from a head's indexes: each answer is a
//! candidate set the read view narrows to and discloses, or `None` when no
//! index of that kind covers the aspect.

use std::sync::Arc;

use worth_id::{EntityId, SchemaAspectId};
use worth_ptree::Aabb;
use worth_value::Value;

use super::text::Corpus;
use super::{Arena, IndexSet, IndexSlot, KeyRange};
use crate::schema::{IndexDecl, Schema};
use crate::Error;

/// One multikey probe.
#[derive(Clone, Copy, Debug)]
pub enum KeyProbe<'a> {
    Exact(&'a Value),
    All(&'a [Value]),
    Any(&'a [Value]),
    Range(&'a Value, &'a Value),
}

impl IndexSet {
    pub(super) fn slot(
        &self,
        schema: &Schema,
        wanted: impl Fn(&IndexDecl) -> bool,
    ) -> Result<Option<&IndexSlot>, Error> {
        self.check_slots(schema)?;
        Ok(schema
            .indexes()
            .iter()
            .position(wanted)
            .and_then(|at| self.slots.get(at)))
    }

    /// Entities whose `field` of `aspect` lies in `range`; `None` when no
    /// ordered index covers it.
    pub(crate) fn ordered_range(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
        field: usize,
        range: &KeyRange,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        match self.slot(schema, |decl| *decl == IndexDecl::Ordered { aspect, field })? {
            Some(IndexSlot::Ordered(index)) => index.range(range).map(Some),
            _ => Ok(None),
        }
    }

    /// Entities whose `aspect` box meets `query`; `None` when no spatial
    /// index covers the aspect.
    pub(crate) fn spatial(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
        query: &Aabb,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        match self.slot(schema, |decl| *decl == IndexDecl::Spatial { aspect })? {
            Some(IndexSlot::Spatial(index)) => index.query(query).map(Some),
            _ => Ok(None),
        }
    }

    pub(crate) fn corpus(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
    ) -> Result<Option<&Corpus>, Error> {
        match self.slot(
            schema,
            |decl| matches!(decl, IndexDecl::Text { aspect: a, .. } if *a == aspect),
        )? {
            Some(IndexSlot::Text(index)) => Ok(Some(&index.corpus)),
            _ => Ok(None),
        }
    }

    pub(crate) fn arena(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
        cluster: u64,
    ) -> Result<Option<Arc<Arena>>, Error> {
        match self.slot(schema, |decl| *decl == IndexDecl::Arena { aspect })? {
            Some(IndexSlot::Arena(index)) => index.part(cluster),
            _ => Ok(None),
        }
    }

    /// Entities of `aspect` whose interval contains `point`.
    pub(crate) fn stab(
        &self,
        schema: &Schema,
        aspect: SchemaAspectId,
        point: &Value,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        match self.slot(
            schema,
            |decl| matches!(decl, IndexDecl::Interval { aspect: a, .. } if *a == aspect),
        )? {
            Some(IndexSlot::Interval(index)) => index.stab(point).map(Some),
            _ => Ok(None),
        }
    }

    /// Entities of `aspect` the multikey `probe` selects.
    pub(crate) fn keys(
        &self,
        schema: &Schema,
        aspect: SchemaAspectId,
        probe: KeyProbe<'_>,
    ) -> Result<Option<Vec<EntityId>>, Error> {
        let Some(IndexSlot::Multikey(index)) =
            self.slot(schema, |decl| *decl == IndexDecl::Multikey { aspect })?
        else {
            return Ok(None);
        };
        match probe {
            KeyProbe::Exact(key) => index.exact(key),
            KeyProbe::All(keys) => index.all(keys),
            KeyProbe::Any(keys) => index.any(keys),
            KeyProbe::Range(low, high) => index.range(low, high),
        }
        .map(Some)
    }
}
