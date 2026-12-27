//! Selected retirements are the shared input to holder selection and
//! lineage landing. A pick may omit earlier splits still in the source.
use super::{
    record, Absorbed, EntityId, Error, LineageOp, NameHolder, NameState, PersistentNameId, Record,
    Remap, RowSpace, SchemaAspectId,
};
use crate::naming::is_lineage_row;
use crate::rows::RowKey;
use crate::schema::Schema;
use std::collections::{BTreeMap, BTreeSet};

/// What the names of one pool led to in a draft.
#[derive(Clone, Default)]
pub(super) struct Consumed {
    /// A name that ended and, for an absorption, the keeper it joined.
    ends: BTreeMap<PersistentNameId, Option<PersistentNameId>>,
}

impl Consumed {
    pub(super) fn by_successor(&self) -> (Absorbed, Vec<PersistentNameId>) {
        let (mut absorbed, mut ended) = (Absorbed::new(), Vec::new());
        for (&name, &keeper) in &self.ends {
            match keeper {
                Some(keeper) => absorbed.entry(keeper).or_default().push(name),
                None => ended.push(name),
            }
        }
        (absorbed, ended)
    }
}

#[derive(Clone, Default)]
pub(in crate::commit::emissions) struct Drafted {
    pub(super) pools: BTreeMap<(SchemaAspectId, EntityId), Consumed>,
    /// Consumed names this commit has landed. Names settle again whenever a
    /// producer read one, and landing a name again would wake it forever.
    pub(super) landed: BTreeSet<PersistentNameId>,
}

impl Drafted {
    pub(in crate::commit::emissions) fn read(
        keys: &BTreeSet<RowKey>,
        (target, source): (&RowSpace, &RowSpace),
        schema: &Schema,
    ) -> Result<Self, Error> {
        let mut drafted = Self::default();
        for key in keys.iter().filter(|key| is_lineage_row(key)) {
            let Some(row) = source.get(key)? else {
                continue;
            };
            let gone = Record::decode(row.cell())?;
            let (Some(owner), NameState::Retired { last_holder }) = (gone.owner, &gone.state)
            else {
                continue;
            };
            let NameHolder::Entity(id) = last_holder else {
                continue;
            };
            let Some(output) = schema.emitter(id.table()) else {
                continue;
            };
            let into = match (gone.op, &*gone.successors) {
                // A birth may come and go between two uses of one key.
                // No live successor reaches it. Carry only new roots here,
                // never retire a name the target already knows.
                (_, []) if !gone.parents.is_empty() || target.get(key)?.is_some() => continue,
                (LineageOp::Merge, &[into]) => Some(into),
                _ => None,
            };
            let consumed = drafted.pools.entry((output, owner)).or_default();
            let keeper = match into {
                Some(into) if !record(source, into)?.parents.contains(&gone.name) => Some(into),
                _ => None,
            };
            consumed.ends.insert(gone.name, keeper);
        }
        Ok(drafted)
    }

    /// The pools whose names the draft consumed. A landing settles them even
    /// where it changes no row.
    pub(in crate::commit::emissions) fn pools(
        &self,
    ) -> impl Iterator<Item = (SchemaAspectId, EntityId)> + '_ {
        self.pools.keys().copied()
    }
}

impl Remap {
    pub(in crate::commit::emissions) fn retirement(
        &self,
        pool: (SchemaAspectId, EntityId),
        name: PersistentNameId,
    ) -> Result<Option<Record>, Error> {
        let Some(source) = self.source.as_ref().filter(|_| {
            self.drafted
                .pools
                .get(&pool)
                .is_some_and(|p| p.ends.contains_key(&name))
        }) else {
            return Ok(None);
        };
        record(source, name).map(Some)
    }
}
