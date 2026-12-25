//! Directional reads and the exact interval that justified each answer.
use super::{IndexProbe, IndexQuery, IndexSet, IndexSlot, KeyRange};
use crate::schema::{IndexDecl, Schema};
use crate::Error;
use worth_authz::Audience;
use worth_id::{EntityId, SchemaAspectId};

type Entry = (Vec<u8>, EntityId);

pub(super) fn search(query: &IndexQuery) -> Result<(KeyRange, bool), Error> {
    let IndexQuery::Neighbor {
        key,
        end,
        predecessor,
        inclusive,
    } = query
    else {
        return Err(Error::Schema("expected ordered neighbor"));
    };
    let range = KeyRange::gap(key.clone(), end.clone(), *predecessor, *inclusive);
    Ok((range, *predecessor))
}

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
            partition = self
                .partitions
                .get(&(aspect.get(), Some(owner), Vec::new()))?;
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
        let entries = range.entries(super::ordered::entity_bounds());
        index
            .0
            .visit_while(entries, reverse, |entry, ()| match visit(entry) {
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
        let (mut range, predecessor) = search(query)?;
        let mut hit = None;
        let mut ids = Vec::new();
        self.ordered_entries(schema, aspect, owner, &range, predecessor, |(key, id)| {
            if hit.as_ref().is_some_and(|found| found != key) {
                return Ok(false);
            }
            if visible(*id)? {
                hit.get_or_insert_with(|| key.clone());
                ids.push(*id);
            }
            Ok(true)
        })?;
        if predecessor {
            ids.reverse();
        }
        if let Some(key) = hit {
            range.contract(predecessor, key);
        }
        Ok((ids, range))
    }

    /// A reverse cursor finds the greatest visible ID at the winning
    /// key. Seek forward at that key to break ties by minimum ID.
    pub(super) fn nearest_first(
        &self,
        schema: &Schema,
        rows: &crate::rows::RowSpace,
        (owner, aspect): (EntityId, SchemaAspectId),
        limit: u64,
        (range, predecessor): (&KeyRange, bool),
    ) -> Result<Option<(u64, EntityId, Vec<u8>)>, Error> {
        let seek = |range: &KeyRange, reverse| {
            let mut hit = None;
            self.ordered_entries(schema, aspect, Some(owner), range, reverse, |(key, id)| {
                let rank = super::rank_of(schema, rows, *id)?;
                if rank > limit {
                    return Ok(true);
                }
                hit = Some((rank, *id, key.clone()));
                Ok(false)
            })?;
            Ok(hit)
        };
        let hit = seek(range, predecessor)?;
        if predecessor && let Some((_, _, key)) = hit {
            return seek(&KeyRange::gap(key.clone(), Some(key), false, true), false);
        }
        Ok(hit)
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
