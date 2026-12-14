//! Disclosure of names after their holders leave the graph.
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
        for entity in holder.entities() {
            let seen = match crate::rows::locate(self.rows, entity)? {
                Some(at) => self.row_visible(reader, RowRef::new(entity, at.scope))?,
                None => false,
            };
            if !seen {
                return Err(Error::UnknownEntity(entity));
            }
        }
        Ok(())
    }

    /// A guessed occurrence grants no authority to see a prior holder.
    /// Retired names retain their last placement. A group is disclosed
    /// through any visible live member, as in the public read view.
    pub(crate) fn is_disclosed(&mut self, old: &Record) -> Result<bool, Error> {
        // Trusted actions have no audience. In particular, reviving a
        // dissolved group does not require a surviving former member.
        let Some(reader) = self.audience else {
            return Ok(true);
        };
        if old.state.holder() != NameHolder::Group {
            return self.holder_visible(reader, old);
        }
        for name in &old.members {
            if let Some(member) = self.read(*name)?
                && member.state.is_live()
                && self.holder_visible(reader, &member)?
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Whether `reader` may see a row that stands now. One this action
    /// created has no committed audience yet and hides nothing from the
    /// actor creating it; seal authorizes it.
    fn row_visible(&mut self, reader: Audience, row: RowRef) -> Result<bool, Error> {
        let key = crate::rows::directory_key(row.entity());
        Ok(self.rows.get_committed(&key)?.is_none() || (self.visible)(self.rows, reader, row)?)
    }

    fn holder_visible(&mut self, reader: Audience, record: &Record) -> Result<bool, Error> {
        let holder = record.state.holder();
        let live = record.state.is_live();
        let scopes = if live {
            let Some(scopes) = self.placed(holder)? else {
                return Ok(false);
            };
            scopes
        } else {
            record.scopes.clone()
        };
        if let Some(owner) = record.owner {
            let Some(at) = crate::rows::locate(self.rows, owner)? else {
                return Ok(false);
            };
            if !(self.visible)(self.rows, reader, RowRef::new(owner, at.scope))? {
                return Ok(false);
            }
        }
        let entities = record.disclosers();
        if entities.len() != scopes.len() {
            return Ok(false);
        }
        for (entity, scope) in entities.into_iter().zip(scopes) {
            let row = RowRef::new(entity, scope);
            // A retired name's holder is off the head too, yet it is not
            // a row this action created.
            let seen = match live {
                true => self.row_visible(reader, row)?,
                false => (self.visible)(self.rows, reader, row)?,
            };
            if !seen {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
