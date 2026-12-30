//! Name reads start at the subject's tracked disclosure gate. Admit the
//! holder table before reading lineage, including for retired holders.
//! Withheld successors expose only liveness, preserving split ambiguity.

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

    /// No standing gate means no lineage read.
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

    /// Only a live holder has a position to check.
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

    /// Even a withheld successor can keep a split ambiguous.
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
    /// The live holder under this exact name in a predecessor's output set.
    pub fn predecessor_named(
        &mut self,
        kind: u32,
        id: EntityId,
        table: TableId,
        name: EntityName,
    ) -> Result<Option<EntityId>, Unproduced> {
        if !self.predecessor(kind, id)? {
            return Ok(None);
        }
        self.admit_table_order(table)?;
        let admit = |t| {
            (t == table)
                .then_some(())
                .ok_or_else(|| Unproduced::refused("unexpected name holder table"))
        };
        if let Some(record) = Tracked(self, &admit).record(name.id())?
            && record.state.is_live()
            && let NameHolder::Entity(row) = record.state.holder()
            && row.table() == table
            && self.disclosed_with_subject(row)?
            && self.inherited_rank(row)?.is_some_and(|r| r.root == id)
        {
            return Ok(Some(row));
        }
        Ok(None)
    }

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
        self.resolve_admitting::<K>(held.id(), selection, &any_table)
    }

    /// [`resolve`](Self::resolve), refusing with `admit` a holder whose
    /// table it does not admit, before any row of that holder is read.
    pub fn resolve_admitting<K: NameKind>(
        &mut self,
        held: PersistentNameId,
        selection: NameSelection<'_>,
        admit: AdmitTable<'_>,
    ) -> Result<ResolvedName<K::Target>, Unproduced> {
        let raw = resolve_raw(&mut Tracked(self, admit), K::TAG, held, selection)?
            .ok_or_else(|| Unproduced::refused("the name was never born on this branch"))?;
        typed::<K>(raw).map_err(|_| Unproduced::refused("a lineage holder has the wrong kind"))
    }
}

/// A stored answer is disclosed to every reader of the use. Unlike an
/// interactive lookup it cannot even expose ambiguity from a hidden piece.
/// Track the missing gate, never probe the private lineage behind it.
struct Complete<'a, 'r, 'g> {
    source: Tracked<'a, 'r, 'g>,
    scheme: u32,
    scope: EntityId,
    projection: Option<worth_id::SchemaAspectId>,
    withheld: bool,
}

impl LineageSource for Complete<'_, '_, '_> {
    type Fault = Unproduced;

    fn record(&mut self, name: PersistentNameId) -> Result<Option<Record>, Unproduced> {
        self.source.0.charge(1)?;
        let Some(gate) = self.source.0.tracked(&gate_key(self.scope, name))? else {
            return Ok(None);
        };
        let table = gate_table(&gate).map_err(|_| Unproduced::refused("invalid name gate"))?;
        let found = self.source.lineage(name)?;
        Ok(found.filter(|record| record.scheme == self.scheme &&
            matches!(record.state.holder(), NameHolder::Entity(id) if Some(id.table()) == table)))
    }

    fn visible(&mut self, record: &Record) -> Result<bool, Unproduced> {
        if let (
            Some(field),
            NameState::Live {
                holder: NameHolder::Entity(id),
            },
        ) = (self.projection, record.state)
        {
            let reads = &mut self.source.0;
            let present = reads.projected_holder(id, self.scope, field)?;
            self.withheld |= !present;
            return Ok(present);
        }
        self.source.visible(record)
    }

    fn hidden(&mut self, _: PersistentNameId) -> Result<Hidden, Unproduced> {
        self.withheld = true;
        Ok(Hidden::Gone)
    }
}

impl DerivedReads<'_, '_> {
    /// Resolve a stored entity name for a standing. An absent birth, a
    /// different scheme or any withheld piece yields no public answer.
    /// Stops and input failures escape through the settlement boundary.
    pub fn resolve_complete(
        &mut self,
        name: PersistentNameId,
        scheme: u32,
        link: Option<(worth_id::SchemaAspectId, worth_id::SchemaAspectId)>,
    ) -> Result<Option<ResolvedName<EntityId>>, Unproduced> {
        let Some(scope) = self.name_scope(link.map(|(owner, _)| owner), scheme)? else {
            return Ok(None);
        };
        let mut source = Complete {
            scope,
            source: Tracked(self, &any_table),
            scheme,
            projection: link.map(|(_, field)| field),
            withheld: false,
        };
        let answer = resolve_raw(
            &mut source,
            crate::OfEntity::TAG,
            name,
            NameSelection::Exact,
        )?;
        if source.withheld {
            return Ok(None);
        }
        answer
            .map(typed::<crate::OfEntity>)
            .transpose()
            .map_err(|_| Unproduced::refused("a lineage holder has the wrong kind"))
    }
}
