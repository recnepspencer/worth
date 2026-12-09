//! Persistent names inside a derived producer: every holder-index row and
//! lineage record a lookup or resolution reads is a tracked read of its
//! exact key, so the producer re-evaluates when one of those names splits,
//! merges, retires or comes back, and never for a naming write elsewhere.

use worth_id::EntityId;
use worth_value::PersistentNameId;

use crate::naming::{
    holder_key, lineage_key, resolve_raw, typed, EntityName, LineageSource, NameHolder, NameKind,
    NameSelection, NameState, PersistentName, Record, ResolvedName,
};
use crate::rows::NameHolderRow;
use crate::schema::{DerivedReads, Unproduced};

struct Tracked<'a, 'r, 'g>(&'a mut DerivedReads<'r, 'g>);

impl LineageSource for Tracked<'_, '_, '_> {
    type Fault = Unproduced;

    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Unproduced> {
        self.0
            .tracked(&lineage_key(name))?
            .map(|cell| Record::decode(&cell))
            .transpose()
            .map_err(|_| Unproduced::refused("a lineage record does not decode"))
    }

    /// A producer reads the branch unscoped: every holder is visible.
    fn visible(&mut self, _: &Record) -> Result<bool, Unproduced> {
        Ok(true)
    }
}

impl DerivedReads<'_, '_> {
    /// The live name `entity` holds, if any.
    pub fn name_of(&mut self, entity: EntityId) -> Result<Option<EntityName>, Unproduced> {
        let holder = NameHolder::Entity(entity);
        let Some(key) = holder_key(holder) else {
            return Ok(None);
        };
        let Some(cell) = self.tracked(&key)? else {
            return Ok(None);
        };
        let name = NameHolderRow::decode(&cell)
            .map(|row| row.name)
            .map_err(|_| Unproduced::refused("a holder row does not decode"))?;
        let record = Tracked(self).record(name)?;
        Ok(record
            .filter(|record| record.state == NameState::Live { holder })
            .map(|_| PersistentName::minted(name)))
    }

    /// What `held` names now; a name never born on the branch refuses.
    pub fn resolve<K: NameKind>(
        &mut self,
        held: PersistentName<K>,
        selection: NameSelection<'_>,
    ) -> Result<ResolvedName<K::Target>, Unproduced> {
        let raw = resolve_raw(&mut Tracked(self), K::TAG, held.id(), selection)?
            .ok_or_else(|| Unproduced::refused("the name was never born on this branch"))?;
        typed::<K>(raw).map_err(|_| Unproduced::refused("a lineage holder has the wrong kind"))
    }
}
