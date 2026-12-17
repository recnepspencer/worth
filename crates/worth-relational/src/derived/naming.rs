//! Persistent names inside a derived producer. A name reaches a producer
//! only through the gate of its subject's disclosure scope, a tracked read
//! of one exact key that stands while every entity holding the name, or
//! that last held it, is disclosed with the subject; only then is its
//! lineage record read, also tracked. A name never born and one withheld
//! from the subject both read as a gate that does not stand, so a producer
//! that catches the refusal commits its fallback alike in both, and no
//! move of the withheld name's lineage or holders wakes it. A successor a
//! visible record lists, when withheld, shows the producer only whether it
//! lives. The producer re-evaluates when one of the names it read splits,
//! merges, retires, comes back or moves into or out of its scope, and
//! never for a naming write elsewhere. A ranked producer reads a live
//! holder only in its strict predecessor order.

use worth_id::EntityId;
use worth_value::PersistentNameId;

use crate::naming::{
    gate_key, holder_key, lineage_key, live_key, resolve_raw, typed, EntityName, Hidden,
    LineageSource, NameHolder, NameKind, NameSelection, NameState, PersistentName, Record,
    ResolvedName,
};
use crate::rows::NameHolderRow;
use crate::schema::{DerivedReads, Unproduced};

struct Tracked<'a, 'r, 'g>(&'a mut DerivedReads<'r, 'g>);

impl Tracked<'_, '_, '_> {
    /// The lineage record of `name`, read whatever its gate.
    fn lineage(&mut self, name: PersistentNameId) -> Result<Option<Record>, Unproduced> {
        self.0
            .tracked(&lineage_key(name))?
            .map(|cell| Record::decode(&cell))
            .transpose()
            .map_err(|_| Unproduced::refused("a lineage record does not decode"))
    }
}

impl LineageSource for Tracked<'_, '_, '_> {
    type Fault = Unproduced;

    /// The record of `name` when its gate in the subject's scope stands;
    /// otherwise none, as for a name never born, its lineage unread.
    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Unproduced> {
        let scope = self.0.subject_scope()?;
        if self.0.tracked(&gate_key(scope, name))?.is_none() {
            return Ok(None);
        }
        self.lineage(name)
    }

    /// A record read through its gate is disclosed with the subject. A
    /// live holder is a row the producer reads, in rank order.
    fn visible(&mut self, record: &Record) -> Result<bool, Unproduced> {
        if let NameState::Live {
            holder: NameHolder::Entity(entity),
        } = record.state
        {
            self.0.read_placement(entity, None)?;
        }
        Ok(true)
    }

    /// A withheld successor: whether it lives, by its own liveness row,
    /// which no move of its holders writes. A retired one's record, which
    /// only a restore changes, carries resolution on to its successors.
    fn hidden(&mut self, successor: PersistentNameId) -> Result<Hidden, Unproduced> {
        if self.0.tracked(&live_key(successor))?.is_some() {
            return Ok(Hidden::Live);
        }
        Ok(match self.lineage(successor)? {
            Some(record) if record.state.is_live() => Hidden::Live,
            Some(record) => Hidden::Retired(record.successors),
            None => Hidden::Gone,
        })
    }
}

impl DerivedReads<'_, '_> {
    /// The live name `entity` holds, if it is a row the producer may read.
    pub fn name_of(&mut self, entity: EntityId) -> Result<Option<EntityName>, Unproduced> {
        if self.read_placement(entity, None)?.is_none() {
            return Ok(None);
        }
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
