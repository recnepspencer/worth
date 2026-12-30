//! What naming reads of the rows as they stand now, over a transaction's
//! draft or a view's snapshot alike: a lineage record, the live name a
//! holder's index row points at, whether a holder stands and the scopes it
//! stands in. A transaction reads through its draft, so the writer fence
//! re-proves each of these; a view reads its own snapshot.

use worth_id::{EntityId, ScopeKey};
use worth_value::PersistentNameId;

use super::name::NameHolder;
use super::record::{holder_key, lineage_key, NameState, Record};
use crate::rows::{
    directory_key, out_key, DirectoryRow, Draft, NameHolderRow, RowKey, RowSpace, StoredCell,
};
use crate::Error;

/// Rows a naming read takes as they stand now.
pub(crate) trait NameRows {
    fn row(&mut self, key: &RowKey) -> Result<Option<StoredCell>, Error>;

    fn contains(&mut self, key: &RowKey) -> Result<bool, Error> {
        Ok(self.row(key)?.is_some())
    }
}

impl NameRows for Draft {
    fn row(&mut self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        self.get(key)
    }

    fn contains(&mut self, key: &RowKey) -> Result<bool, Error> {
        Draft::contains(self, key)
    }
}

impl NameRows for &RowSpace {
    fn row(&mut self, key: &RowKey) -> Result<Option<StoredCell>, Error> {
        Ok(self.get(key)?.map(|row| row.cell().clone()))
    }
}

/// `name`'s lineage record on the branch `rows` reads, if it was born there.
pub(crate) fn lineage_record(
    rows: &mut impl NameRows,
    name: PersistentNameId,
) -> Result<Option<Record>, Error> {
    rows.row(&lineage_key(name))?
        .map(|cell| Record::decode(&cell))
        .transpose()
}

/// The live name `holder` holds, by its index row.
pub(crate) fn held(
    rows: &mut impl NameRows,
    holder: NameHolder,
) -> Result<Option<PersistentNameId>, Error> {
    Ok(held_record(rows, holder)?.map(|record| record.name))
}

pub(crate) fn held_record(
    rows: &mut impl NameRows,
    holder: NameHolder,
) -> Result<Option<Record>, Error> {
    let Some(index) = holder_key(holder) else {
        return Ok(None);
    };
    let Some(cell) = rows.row(&index)? else {
        return Ok(None);
    };
    let name = NameHolderRow::decode(&cell)?.name;
    let record = lineage_record(rows, name)?;
    if record.as_ref().is_some_and(|r| r.name != name) {
        return Err(Error::Corrupt("holder points to a different name"));
    }
    Ok(record.filter(|record| record.state == NameState::Live { holder }))
}

/// The live name `holder` holds on `rows`, by its index row.
pub fn held_by(rows: &mut Draft, holder: NameHolder) -> Result<Option<PersistentNameId>, Error> {
    held(rows, holder)
}

/// Clears `holder`'s index row if it still points at `name`, answering
/// whether it did.
pub(crate) fn release_index(
    rows: &mut Draft,
    holder: NameHolder,
    name: PersistentNameId,
) -> Result<bool, Error> {
    let Some(key) = holder_key(holder) else {
        return Ok(false);
    };
    match rows.get(&key)? {
        Some(cell) if NameHolderRow::decode(&cell)?.name == name => rows.delete(key).map(|()| true),
        _ => Ok(false),
    }
}

/// The scope `entity` stands in, when it is placed.
pub(crate) fn scope_of(
    rows: &mut impl NameRows,
    entity: EntityId,
) -> Result<Option<ScopeKey>, Error> {
    rows.row(&directory_key(entity))?
        .map(|cell| DirectoryRow::decode(&cell).map(|placement| placement.scope))
        .transpose()
}

/// The scopes `holder`'s entities stand in, when every one of them stands:
/// the scopes a lineage record notes, so a name, live or retired, is
/// disclosed where its holder was last placed.
pub(crate) fn placed(
    rows: &mut impl NameRows,
    holder: NameHolder,
) -> Result<Option<Vec<ScopeKey>>, Error> {
    let entities = holder.entities();
    let mut scopes = Vec::with_capacity(entities.len());
    for entity in entities {
        match scope_of(rows, entity)? {
            Some(scope) => scopes.push(scope),
            None => return Ok(None),
        }
    }
    Ok((!scopes.is_empty()).then_some(scopes))
}

/// Whether `holder` stands on `rows`: a placed entity, or an edge whose
/// forward row and both endpoints remain, an endpoint `pending` names
/// counting as placed. A group always stands.
pub(crate) fn stands_in(
    rows: &mut impl NameRows,
    holder: NameHolder,
    pending: impl Fn(EntityId) -> bool,
) -> Result<bool, Error> {
    Ok(match holder {
        NameHolder::Entity(entity) => scope_of(rows, entity)?.is_some(),
        NameHolder::Relation(edge) => {
            rows.contains(&out_key(edge.from(), edge.relation(), edge.to()))?
                && (pending(edge.from()) || scope_of(rows, edge.from())?.is_some())
                && (pending(edge.to()) || scope_of(rows, edge.to())?.is_some())
        }
        NameHolder::Group => true,
    })
}
