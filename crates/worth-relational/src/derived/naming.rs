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
//! holder only in its strict predecessor order, and learns of a retired
//! one only when its table may precede it. A caller confining the tables
//! a producer names admits the holder table a standing gate names, a
//! retired holder's included, before the lineage record or any row of the
//! holder is read: a caught refusal depends on the gate alone.

use worth_id::{EntityId, TableId};
use worth_value::PersistentNameId;

use crate::naming::{
    gate_key, gate_table, holder_key, lineage_key, live_key, resolve_raw, typed, EntityName,
    Hidden, LineageSource, NameHolder, NameKind, NameSelection, NameState, PersistentName, Record,
    ResolvedName,
};
use crate::rows::NameHolderRow;
use crate::schema::{DerivedReads, Unproduced};

/// Admits the table of a holder a resolution reaches, or refuses it.
type AdmitTable<'a> = &'a dyn Fn(TableId) -> Result<(), Unproduced>;

struct Tracked<'a, 'r, 'g>(&'a mut DerivedReads<'r, 'g>, AdmitTable<'a>);

/// Every table is one a producer of no declared reads may name.
fn any_table(_: TableId) -> Result<(), Unproduced> {
    Ok(())
}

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

    /// The record of `name` when its gate in the subject's scope stands
    /// and admits the holder table it names; otherwise none, as for a name
    /// never born, its lineage unread.
    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Unproduced> {
        let scope = self.0.subject_scope()?;
        let Some(gate) = self.0.tracked(&gate_key(scope, name))? else {
            return Ok(None);
        };
        let held =
            gate_table(&gate).map_err(|_| Unproduced::refused("a gate row does not decode"))?;
        if let Some(table) = held {
            (self.1)(table)?;
        }
        self.lineage(name)
    }

    /// A record read through its gate is disclosed with the subject, and
    /// its holder's table admitted. A live holder is then a row the
    /// producer reads, in rank order, and a retired one's table must be
    /// one that may precede the producer.
    fn visible(&mut self, record: &Record) -> Result<bool, Unproduced> {
        let NameHolder::Entity(entity) = record.state.holder() else {
            return Ok(true);
        };
        match record.state {
            NameState::Live { .. } => self.0.read_placement(entity, None).map(|_| ()),
            NameState::Retired { .. } => self.0.admit_table_order(entity.table()),
        }?;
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
        let record = Tracked(self, &any_table).record(name)?;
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
        self.resolve_admitting(held, selection, &any_table)
    }

    /// [`resolve`](Self::resolve), refusing with `admit` a holder whose
    /// table it does not admit, before any row of that holder is read.
    pub fn resolve_admitting<K: NameKind>(
        &mut self,
        held: PersistentName<K>,
        selection: NameSelection<'_>,
        admit: AdmitTable<'_>,
    ) -> Result<ResolvedName<K::Target>, Unproduced> {
        let raw = resolve_raw(&mut Tracked(self, admit), K::TAG, held.id(), selection)?
            .ok_or_else(|| Unproduced::refused("the name was never born on this branch"))?;
        typed::<K>(raw).map_err(|_| Unproduced::refused("a lineage holder has the wrong kind"))
    }
}
