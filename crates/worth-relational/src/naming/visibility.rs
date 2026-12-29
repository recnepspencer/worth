//! Disclosure of names to an audience: the one rule a transaction's naming
//! and a read view both apply. A live name is disclosed when its holder
//! stands (an edge's forward row too) and the audience sees every entity
//! holding it where it stands now; a retired one where its holder was last
//! placed. An emitted name's owner must stand and be seen either way. A
//! group is disclosed through any disclosed live member.

use super::standing::{lineage_record, placed, scope_of, stands_in, NameRows};
use super::{NameHolder, Naming, Record};
use crate::Error;
use worth_authz::{Audience, RowRef};
use worth_id::EntityId;
use worth_value::PersistentNameId;

impl Record {
    pub(crate) fn disclosers(&self) -> Vec<EntityId> {
        self.owner
            .map_or_else(|| self.state.holder().entities(), |owner| vec![owner])
    }
}

/// An audience reading names over rows as they stand now.
pub(crate) trait NameAudience: NameRows {
    /// Whether the audience sees `row`; `standing` when the row stands now
    /// rather than where a retired name's holder was last placed.
    fn sees(&mut self, row: RowRef, standing: bool) -> Result<bool, Error>;
}

/// Whether the audience may see what `record` names: a name whose holder it
/// may not see reads as one never born, whether it lives or is retired.
pub(crate) fn disclosed(audience: &mut impl NameAudience, record: &Record) -> Result<bool, Error> {
    if record.state.holder() != NameHolder::Group {
        return holder_disclosed(audience, record);
    }
    for name in &record.members {
        if let Some(member) = lineage_record(audience, *name)?
            && member.state.is_live()
            && holder_disclosed(audience, &member)?
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// [`disclosed`] for a name held by entities or an edge, not a group. An
/// emitted name's owner must stand and be seen wherever the name is.
pub(crate) fn holder_disclosed(
    audience: &mut impl NameAudience,
    record: &Record,
) -> Result<bool, Error> {
    if let Some(owner) = record.owner {
        let Some(at) = scope_of(audience, owner)? else {
            return Ok(false);
        };
        if !audience.sees(RowRef::new(owner, at), true)? {
            return Ok(false);
        }
    }
    let holder = record.state.holder();
    if record.state.is_live() {
        if !stands_in(audience, holder, |_| false)? {
            return Ok(false);
        }
        let Some(scopes) = placed(audience, holder)? else {
            return Ok(false);
        };
        for (entity, scope) in holder.entities().into_iter().zip(scopes) {
            if !audience.sees(RowRef::new(entity, scope), true)? {
                return Ok(false);
            }
        }
        return Ok(true);
    }
    let entities = record.disclosers();
    if entities.len() != record.scopes.len() {
        return Ok(false);
    }
    for (entity, scope) in entities.into_iter().zip(&record.scopes) {
        if !audience.sees(RowRef::new(entity, *scope), false)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// A transaction's naming as one audience sees it.
struct Seen<'n, 'a> {
    naming: &'n mut Naming<'a>,
    reader: Audience,
}

impl NameRows for Seen<'_, '_> {
    fn row(&mut self, key: &crate::rows::RowKey) -> Result<Option<crate::rows::StoredCell>, Error> {
        self.naming.rows.row(key)
    }

    fn contains(&mut self, key: &crate::rows::RowKey) -> Result<bool, Error> {
        self.naming.rows.contains(key)
    }
}

impl NameAudience for Seen<'_, '_> {
    /// A row this action created has no committed audience yet and hides
    /// nothing from the actor creating it; seal authorizes it. A retired
    /// name's holder is off the head too, yet it is not a row this action
    /// created.
    fn sees(&mut self, row: RowRef, standing: bool) -> Result<bool, Error> {
        let rows = &mut *self.naming.rows;
        let created = standing
            && rows
                .get_committed(&crate::rows::directory_key(row.entity()))?
                .is_none();
        Ok(created || (self.naming.visible)(rows, self.reader, row)?)
    }
}

impl Naming<'_> {
    /// `name`'s record as an authored operation may use it: a name whose
    /// holder the reader may not see answers as one never born, whether it
    /// lives or is retired.
    pub(crate) fn disclosed(&mut self, name: PersistentNameId) -> Result<Record, Error> {
        let record = self.record(name)?;
        match self.is_disclosed(&record)? {
            true => Ok(record),
            false => Err(Error::UnknownName(name)),
        }
    }

    /// Refuses naming a row the reader may not see exactly as one that does
    /// not exist, before whether it already holds a name can matter.
    pub(crate) fn require_holder(&mut self, holder: NameHolder) -> Result<(), Error> {
        let Some(reader) = self.audience else {
            return Ok(());
        };
        let mut seen = Seen {
            naming: self,
            reader,
        };
        for entity in holder.entities() {
            let shown = match scope_of(&mut seen, entity)? {
                Some(scope) => seen.sees(RowRef::new(entity, scope), true)?,
                None => false,
            };
            if !shown {
                return Err(Error::UnknownEntity(entity));
            }
        }
        Ok(())
    }

    /// A guessed occurrence grants no authority to see a prior holder.
    /// Trusted actions have no audience. In particular, reviving a
    /// dissolved group does not require a surviving former member.
    pub(crate) fn is_disclosed(&mut self, old: &Record) -> Result<bool, Error> {
        let Some(reader) = self.audience else {
            return Ok(true);
        };
        disclosed(
            &mut Seen {
                naming: self,
                reader,
            },
            old,
        )
    }
}

/// Publication already holds both disclosures and their respective row trees.
/// Apply the same live, retired and group rule as a snapshot on each side.
struct Published<'a, 'b> {
    rows: &'a crate::RowSpace,
    disclosure: &'a worth_authz::Disclosure<'b>,
}

impl NameRows for Published<'_, '_> {
    fn row(&mut self, key: &crate::RowKey) -> Result<Option<crate::StoredCell>, Error> {
        self.rows.row(key)
    }
}

impl NameAudience for Published<'_, '_> {
    fn sees(&mut self, row: RowRef, _: bool) -> Result<bool, Error> {
        Ok(self
            .disclosure
            .row(row, &worth_authz::RowShape::new([]))?
            .is_visible())
    }
}

impl Record {
    /// Whether a live reader can observe this lineage image.
    pub fn disclosed_at(
        &self,
        rows: &crate::RowSpace,
        disclosure: &worth_authz::Disclosure<'_>,
    ) -> Result<bool, Error> {
        disclosed(&mut Published { rows, disclosure }, self)
    }
}
