//! Answering an index probe from a head's indexes: each answer is a
//! candidate set the read view narrows to and discloses, or `None` when no
//! index of that kind covers the aspect.

use worth_id::{EntityId, SchemaAspectId};
use worth_value::Value;

use super::text::Corpus;
use super::{IndexSet, IndexSlot, KeyProbe, KeyRange};
use crate::schema::{IndexDecl, Schema};
use crate::Error;

impl IndexSet {
    pub(super) fn slot(
        &self,
        schema: &Schema,
        aspect: SchemaAspectId,
        wanted: impl Fn(&IndexDecl) -> bool,
    ) -> Result<Option<&IndexSlot>, Error> {
        self.check_slots(schema)?;
        Ok(schema
            .index_slots(aspect)
            .find(|(_, decl)| wanted(decl))
            .and_then(|(at, _)| self.slots.get(at)))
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
        match self.slot(schema, aspect, |decl| {
            *decl == IndexDecl::Ordered { aspect, field }
        })? {
            Some(IndexSlot::Ordered(index)) => index.range(range).map(Some),
            _ => Ok(None),
        }
    }

    /// Check the candidate tree's count without enumerating the table.
    pub(crate) fn has_deadlines(
        &self,
        schema: &Schema,
        table: worth_id::TableId,
    ) -> Result<bool, Error> {
        let Some(&aspect) = schema.deadlines().get(&table) else {
            return Err(Error::Schema("current gate missing deadline"));
        };
        match self.slot(schema, aspect, |decl| {
            *decl == IndexDecl::Ordered { aspect, field: 0 }
        })? {
            Some(IndexSlot::Ordered(index)) => Ok(!index.0.is_empty()),
            _ => Err(Error::Schema("current gate missing ordered index")),
        }
    }

    pub(crate) fn corpus(
        &self,
        schema: &Schema,
        aspect: worth_id::SchemaAspectId,
    ) -> Result<Option<&Corpus>, Error> {
        match self.slot(schema, aspect, |decl| {
            matches!(decl, IndexDecl::Text { .. })
        })? {
            Some(IndexSlot::Text(index)) => Ok(Some(&index.corpus)),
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
        match self.slot(schema, aspect, |decl| {
            matches!(decl, IndexDecl::Interval { .. })
        })? {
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
        let Some(IndexSlot::Multikey(index)) = self.slot(schema, aspect, |decl| {
            *decl == IndexDecl::Multikey { aspect }
        })?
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
