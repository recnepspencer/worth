//! Directional reads and the exact interval that justified each answer.
use super::{IndexProbe, IndexQuery, IndexSet, IndexSlot, KeyRange};
use crate::schema::{IndexDecl, Schema};
use crate::Error;
use worth_authz::Audience;
use worth_id::{EntityId, SchemaAspectId};

type Entry = (Vec<u8>, EntityId);

impl IndexSet {
    pub(super) fn ordered_entries(
        &self,
        schema: &Schema,
        aspect: SchemaAspectId,
        owner: Option<EntityId>,
        range: &KeyRange,
        reverse: bool,
        mut visit: impl FnMut(&Entry) -> Result<bool, Error>,
    ) -> Result<(), Error> {
        let partition;
        let slot = if let Some(owner) = owner {
            if schema.index_owner(aspect).is_none() {
                return Err(Error::Schema("index has no owner"));
            }
            partition = self.partitions.get(&(aspect.get(), owner))?;
            let Some(slot) = partition.as_deref() else {
                return Ok(());
            };
            slot
        } else {
            self.slot(schema, |decl| {
                *decl == IndexDecl::Ordered { aspect, field: 0 }
            })?
            .ok_or(Error::Schema("missing ordered index"))?
        };
        let IndexSlot::Ordered(index) = slot else {
            return Err(Error::Corrupt("expected ordered index"));
        };
        let mut failure = Ok(());
        index
            .0
            .visit_while(range.entries(), reverse, |entry, ()| match visit(entry) {
                Ok(more) => more,
                Err(e) => {
                    failure = Err(e);
                    false
                }
            })?;
        failure
    }

    /// Filter before choosing the winning key. Keep all visible ties, even
    /// when they cross a leaf boundary. Hidden candidates never set the end.
    pub(crate) fn nearest(
        &self,
        schema: &Schema,
        aspect: SchemaAspectId,
        owner: Option<EntityId>,
        query: &IndexQuery,
        mut visible: impl FnMut(EntityId) -> Result<bool, Error>,
    ) -> Result<(Vec<EntityId>, KeyRange), Error> {
        let IndexQuery::Neighbor {
            key,
            end,
            predecessor,
            inclusive,
        } = query
        else {
            return Err(Error::Schema("expected ordered neighbor"));
        };
        let range = |end| KeyRange::gap(key.clone(), end, *predecessor, *inclusive);
        let mut hit = None;
        let mut ids = Vec::new();
        self.ordered_entries(
            schema,
            aspect,
            owner,
            &range(end.clone()),
            *predecessor,
            |(key, id)| {
                if hit.as_ref().is_some_and(|found| found != key) {
                    return Ok(false);
                }
                if visible(*id)? {
                    hit.get_or_insert_with(|| key.clone());
                    ids.push(*id);
                }
                Ok(true)
            },
        )?;
        if *predecessor {
            ids.reverse();
        }
        Ok((ids, range(hit.or_else(|| end.clone()))))
    }

    /// Compare the opening and receiving roots over the *candidate* gap.
    /// Earlier stages may themselves have inserted or removed the nearest
    /// row. Repeating an unrestricted seek on the opening root would fence
    /// the wrong interval. Include key bytes so a move with stable ID counts.
    pub(crate) fn gap(
        &self,
        schema: &Schema,
        aspect: SchemaAspectId,
        owner: Option<EntityId>,
        range: KeyRange,
        audience: Option<Audience>,
        mut visible: impl FnMut(EntityId) -> Result<bool, Error>,
    ) -> Result<IndexProbe, Error> {
        let mut seen = Vec::new();
        self.ordered_entries(schema, aspect, owner, &range, false, |entry| {
            if visible(entry.1)? {
                seen.push(entry.clone());
            }
            Ok(true)
        })?;
        Ok(IndexProbe::Gap {
            aspect,
            owner,
            range,
            audience,
            seen,
        })
    }
}
