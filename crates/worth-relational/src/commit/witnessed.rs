//! Authored rows use the same partition, witness records and disclosure as
//! emitted rows. Only the authoring subject and the lifetime differ.
use std::collections::BTreeSet;

use worth_authz::Ability;
use worth_id::{Derivation, Domain, EntityId, TableId};

use super::{
    emissions::witnessed::{forget, PLACE},
    FieldWrites, Tx,
};
use crate::rows::{
    decode_witnesses, directory_key, locate, settled_from, witness_basis, witness_list,
    witness_records, RowSpace, AUTHORED, OUTPUTS,
};
use crate::Error;

impl FieldWrites<'_> {
    pub fn insert_witnessed(
        &mut self,
        table: TableId,
        key: &[u8],
        named: &[EntityId],
    ) -> Result<EntityId, Error> {
        let tx = &mut *self.tx;
        if !tx.schema.authored_witnesses(table) {
            return Err(Error::Schema(
                "insert_witnessed requires an authored witnessed table",
            ));
        }
        let subject = tx
            .governed
            .subject
            .ok_or(Error::Schema("witnessed rows require an action subject"))?;
        let mut witnesses = named.to_vec();
        witnesses.push(subject);
        witnesses.sort_unstable();
        witnesses.dedup();
        let index = witnesses
            .binary_search(&subject)
            .map_err(|_| Error::Corrupt("action subject"))?;
        let mut id = Derivation::new(Domain::Slot)
            .fixed(b"authored-witnessed")
            .fixed(&subject.to_le_bytes())
            .framed(key);
        for &witness in &witnesses {
            if !tx.permits(Ability::Read, witness)?
                || tx.schema.witnessed(witness.table())
                || tx.schema.emitted(witness.table())
                || !tx.exists(witness)?
            {
                return Err(Error::UnknownEntity(witness));
            }
            id = id.fixed(&witness.to_le_bytes());
        }
        if !tx.permits(Ability::Write, subject)? {
            return Err(Error::UnknownEntity(subject));
        }
        let row = EntityId::new(table, id.slot(), 0);
        if tx.exists(row)? {
            return Err(Error::Law {
                law: worth_value::GraphBreach::Uniqueness,
                entity: row,
            });
        }
        tx.rows.place(row, None, PLACE)?;
        for (key, record) in witness_records(row, &witnesses, Some(index)) {
            tx.rows.put(key, record)?;
        }
        // Even an insertion cancelled in this draft remains an attempt.
        tx.require(Ability::Write, subject);
        for witness in witnesses {
            tx.require(Ability::Read, witness);
        }
        Ok(row)
    }
}

impl Tx {
    /// Bind the outer action once, including through composed edits.
    pub fn bind_action_subject(&mut self, subject: EntityId) -> Result<(), Error> {
        if self.governed.subject.is_some_and(|prior| prior != subject) {
            return Err(Error::Schema("action subject changed"));
        }
        self.governed.subject = Some(subject);
        Ok(())
    }

    pub(super) fn admit_witnessed(&mut self, row: EntityId) -> Result<(), Error> {
        let key = witness_list(row);
        let standing = self.rows.get_committed(&key)?;
        let proposed = self.rows.get(&key)?;
        let Some(list) = standing.or(proposed) else {
            // An insertion cancelled by this action has retained its requirements.
            if self.rows.get_committed(&directory_key(row))?.is_some() || self.exists(row)? {
                return Err(Error::Corrupt("missing witnessed action"));
            }
            return Ok(());
        };
        let (subject, witnesses) = witness_basis(&list)?;
        let subject = subject.ok_or(Error::Corrupt("missing witness subject"))?;
        if (self.governed.subject != Some(subject) && self.governed.replayed_from.is_none())
            || !self.permits(Ability::Write, subject)?
        {
            return Err(Error::UnknownEntity(row));
        }
        for witness in witnesses {
            if !self.permits(Ability::Read, witness)? {
                return Err(Error::UnknownEntity(row));
            }
        }
        Ok(())
    }

    pub(super) fn forget_witnesses(&mut self, entity: EntityId) -> Result<(), Error> {
        let list = self
            .rows
            .get(&witness_list(entity))?
            .ok_or(Error::Corrupt("missing witnesses"))?;
        forget(self, entity, &decode_witnesses(&list)?)
    }

    /// A witness can disappear on either side of a merge. Walk only
    /// changed lists and the reverse ranges of departing witnesses.
    pub(super) fn retire_unwitnessed(&mut self) -> Result<(), Error> {
        if !self.schema.has_authored_witnesses() {
            return Ok(());
        }
        let mut retired = BTreeSet::new();
        for change in self.rows.changes()? {
            let row = change.key.entity();
            if change.key == directory_key(row) && change.after.is_none() {
                self.rows.scan(&settled_from(row), |key, _| {
                    if self.schema.authored_witnesses(key.item().table()) {
                        retired.insert(key.item());
                    }
                })?;
            }
            if change.key == witness_list(row)
                && self.schema.authored_witnesses(row.table())
                && let Some(list) = change.after
            {
                for witness in decode_witnesses(&list)? {
                    if locate(&mut self.rows, witness)?.is_none() {
                        if self.governed.subject.is_some() {
                            return Err(Error::UnknownEntity(witness));
                        }
                        retired.insert(row);
                        break;
                    }
                }
            }
        }
        self.rows.enter_phase(OUTPUTS);
        for row in retired {
            self.erase(row)?;
        }
        self.rows.enter_phase(AUTHORED);
        Ok(())
    }
}

impl RowSpace {
    /// The subject and complete read obligations of a witnessed action
    /// carried by a branch movement.
    pub fn witnessed_action(
        &self,
        row: EntityId,
    ) -> Result<Option<(EntityId, Vec<EntityId>)>, Error> {
        let Some(list) = self.get(&witness_list(row))? else {
            return Ok(None);
        };
        let (subject, witnesses) = witness_basis(list.cell())?;
        Ok(subject.map(|owner| (owner, witnesses)))
    }
}
