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
    pub(super) fn disclosed(&mut self, name: PersistentNameId) -> Result<Record, Error> {
        let record = self.record(name)?;
        self.require_disclosed(&record)?;
        Ok(record)
    }

    /// Refuses naming a row the reader may not see exactly as one that does
    /// not exist, before whether it already holds a name can matter.
    pub(crate) fn require_holder(&mut self, holder: NameHolder) -> Result<(), Error> {
        let Some(reader) = self.audience else {
            return Ok(());
        };
        for entity in holder.entities() {
            let seen = match crate::rows::locate(self.rows, entity)? {
                Some(at) => (self.visible)(self.rows, reader, RowRef::new(entity, at.scope))?,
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
    pub(crate) fn require_disclosed(&mut self, old: &Record) -> Result<(), Error> {
        // Trusted actions have no audience. In particular, reviving a
        // dissolved group does not require a surviving former member.
        let Some(reader) = self.audience else {
            return Ok(());
        };
        if old.state.holder() == NameHolder::Group {
            for name in &old.members {
                if let Some(member) = self.read(*name)?
                    && member.state.is_live()
                    && self.holder_visible(reader, &member)?
                {
                    return Ok(());
                }
            }
        } else if self.holder_visible(reader, old)? {
            return Ok(());
        }
        Err(Error::UnknownName(old.name))
    }

    fn holder_visible(&mut self, reader: Audience, record: &Record) -> Result<bool, Error> {
        let holder = record.state.holder();
        let scopes = if record.state.is_live() {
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
            if !(self.visible)(self.rows, reader, RowRef::new(entity, scope))? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
