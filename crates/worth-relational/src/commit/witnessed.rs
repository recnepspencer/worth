//! Authored rows use the same partition, witness records and disclosure as
//! emitted rows. Only the authoring subject and the lifetime differ.
use std::collections::{BTreeMap, BTreeSet};

use worth_authz::Ability;
use worth_id::{Derivation, Domain, EntityId, TableId};

use super::{
    emissions::witnessed::{forget, PLACE},
    governed::{Supplied, SupplyRight},
    FieldWrites, Tx,
};
use crate::rows::{
    decode_witnesses, directory_key, locate, settled_from, witness_basis, witness_list,
    witness_records, RowKey, RowSpace, StoredCell, AUTHORED, OUTPUTS,
};
use crate::Error;

fn aligned(typed: EntityId, witness: EntityId) -> Result<(), Error> {
    if crate::kernel::same_subject(
        u128::from_le_bytes(typed.to_le_bytes()),
        u128::from_le_bytes(witness.to_le_bytes()),
    ) {
        Ok(())
    } else {
        Err(Error::UnknownEntity(typed))
    }
}

impl FieldWrites<'_> {
    pub fn insert_witnessed(
        &mut self,
        table: TableId,
        key: &[u8],
        named: &[EntityId],
        question: Option<EntityId>,
    ) -> Result<EntityId, Error> {
        let tx = &mut *self.tx;
        if !tx.schema.authored_witnesses(table) {
            return Err(Error::Schema(
                "insert_witnessed requires an authored witnessed table",
            ));
        }
        let action = tx
            .governed
            .subject
            .ok_or(Error::Schema("witnessed rows require an action subject"))?;
        if tx.schema.answer_subject(table).is_some() != question.is_some() {
            return Err(Error::Schema("an answer requires its typed subject"));
        }
        let subject = question.unwrap_or(action);
        aligned(subject, action)?;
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
        if question.is_some() {
            // Undo restores the parent commit, but advances this durable
            // generation. Redo restores the original rows without minting.
            id = id.u64(tx.reference.movement_generation());
        }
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
        tx.record_writer(row)?;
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

impl FieldWrites<'_> {
    /// Inserts the row `key` names among the parts of `owner`, a witnessed
    /// row whose value this attempt supplies. It carries the owner's exact
    /// subject and witnesses, so the two are disclosed and retired alike.
    pub fn insert_part(
        &mut self,
        table: TableId,
        owner: EntityId,
        key: &[u8],
    ) -> Result<EntityId, Error> {
        let tx = &mut *self.tx;
        let supplied = *(tx.governed.supplies.get(&owner)).ok_or(Error::UnknownEntity(owner))?;
        if !tx.schema.authored_witnesses(table) {
            return Err(Error::Schema("a part requires an authored witnessed table"));
        }
        let list = (tx.rows.get(&witness_list(owner))?).ok_or(Error::UnknownEntity(owner))?;
        let (subject, witnesses) = witness_basis(&list)?;
        let subject = subject.ok_or(Error::Corrupt("missing witness subject"))?;
        let index = witnesses
            .binary_search(&subject)
            .map_err(|_| Error::Corrupt("action subject"))?;
        let row = part_row(table, owner, key);
        if tx.exists(row)? {
            return Err(Error::Law {
                law: worth_value::GraphBreach::Uniqueness,
                entity: row,
            });
        }
        tx.record_writer(row)?;
        tx.rows.place(row, None, PLACE)?;
        for (key, record) in witness_records(row, &witnesses, Some(index)) {
            tx.rows.put(key, record)?;
        }
        tx.governed.supplies.insert(row, supplied);
        Ok(row)
    }
}

/// The part of `owner` that `key` names. A new ask is a new owner, so its
/// parts are new rows too.
pub fn part_row(table: TableId, owner: EntityId, key: &[u8]) -> EntityId {
    let slot = Derivation::new(Domain::Slot)
        .fixed(b"authored-witnessed-part")
        .fixed(&owner.to_le_bytes())
        .framed(key)
        .slot();
    EntityId::new(table, slot, 0)
}

impl Tx {
    fn check_subject(
        &mut self,
        row: EntityId,
        subject: EntityId,
        aspect: worth_id::SchemaAspectId,
    ) -> Result<(), Error> {
        let key = crate::rows::aspect_key(PLACE, row, aspect);
        let typed = self
            .rows
            .get(&key)?
            .as_ref()
            .and_then(crate::rows::named)
            .ok_or(Error::UnknownEntity(row))?;
        aligned(typed, subject)
    }

    /// Bind the supply right to the subject stored on this answer.
    pub fn supply_witnessed(&mut self, row: EntityId, right: SupplyRight) -> Result<(), Error> {
        let list = (self.rows.get(&witness_list(row))?).ok_or(Error::UnknownEntity(row))?;
        let subject = (witness_basis(&list)?.0).ok_or(Error::Corrupt("missing witness subject"))?;
        let aspect = self
            .schema
            .answer_subject(row.table())
            .ok_or(Error::UnknownEntity(row))?;
        self.check_subject(row, subject, aspect)?;
        let supplied = Supplied { answer: row, right };
        self.governed.supplies.insert(row, supplied);
        Ok(())
    }

    /// A row never inherits the last active frame at seal. Reject a second
    /// writer with a different subject even for a no-op or a cancelled edit.
    pub(super) fn record_writer(&mut self, row: EntityId) -> Result<(), Error> {
        if self.schema.authored_witnesses(row.table())
            && let Some(subject) = self.governed.subject
            && *self.governed.writers.entry(row).or_insert(subject) != subject
        {
            return Err(Error::UnknownEntity(row));
        }
        Ok(())
    }

    pub fn action_subject(&self) -> Option<EntityId> {
        self.governed.subject
    }

    /// Restore the parent on every exit, including a caught unwind.
    pub fn in_subaction<R>(&mut self, subject: EntityId, apply: impl FnOnce(&mut Tx) -> R) -> R {
        struct Frame<'a>(&'a mut Tx, Option<EntityId>);
        impl Drop for Frame<'_> {
            fn drop(&mut self) {
                self.0.governed.subject = self.1;
            }
        }
        let prior = self.governed.subject.replace(subject);
        let frame = Frame(self, prior);
        apply(frame.0)
    }

    /// A supplier can act on either the answer itself or its subject.
    fn acts_on(&self, row: EntityId, subject: Option<EntityId>) -> bool {
        let supplied = self.governed.supplies.get(&row).map(|s| s.answer);
        let writer = self.governed.writers.get(&row).copied();
        writer.is_some() && (writer == subject || writer == supplied)
    }

    /// Bind the outer action once, including through composed edits.
    pub fn bind_action_subject(&mut self, subject: EntityId) -> Result<(), Error> {
        if self.governed.subject.is_some_and(|prior| prior != subject) {
            return Err(Error::Schema("action subject changed"));
        }
        self.governed.subject = Some(subject);
        Ok(())
    }

    /// A signed merge carries rows from other actions too. Check the subject
    /// only on the signer's own attempts, including deletes of imported rows.
    pub fn finish_signed_action(&mut self) -> Result<BTreeMap<RowKey, Option<StoredCell>>, Error> {
        let attempted = self.rows.end_stage();
        for key in attempted.keys() {
            let row = key.entity();
            if !self.schema.authored_witnesses(row.table())
                || !key.bundled() && *key != directory_key(row)
            {
                continue;
            }
            let list = witness_list(row);
            let prior = attempted.get(&list).and_then(Option::as_ref);
            let proposed = self.rows.get(&list)?;
            if let Some(record) = prior.or(proposed.as_ref())
                && !self.acts_on(row, witness_basis(record)?.0)
            {
                return Err(Error::UnknownEntity(row));
            }
        }
        Ok(attempted)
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
        if let Some(aspect) = self.schema.answer_subject(row.table())
            && self.exists(row)?
        {
            self.check_subject(row, subject, aspect)?;
        }
        let landed = self.governed.replayed_from.is_some()
            || matches!(
                self.transition(),
                crate::Transition::AdoptGesture | crate::Transition::ThreeWayMerge
            );
        let right = self.governed.supplies.get(&row).map(|s| s.right);
        let asked = right == Some(SupplyRight::Asked);
        let writable = !asked && self.permits(Ability::Write, subject)?;
        if !crate::kernel::admit_witnessed(
            landed,
            self.acts_on(row, Some(subject)),
            asked,
            writable,
        ) {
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

    /// Carry the platform's retirement or its inverse through reconciliation.
    /// A later action attempt on the same key still takes the authored phase.
    pub fn apply_witness_cleanup(
        &mut self,
        key: RowKey,
        after: Option<StoredCell>,
        restamp: bool,
    ) -> Result<(), Error> {
        self.rows.enter_phase(OUTPUTS);
        let result = match after {
            Some(cell) if restamp => self.rows.restamp(key, cell),
            Some(cell) => self.rows.put(key, cell),
            None => self.rows.delete(key),
        };
        self.rows.enter_phase(AUTHORED);
        result
    }

    /// A witness can disappear on either side of a merge. Walk only
    /// changed lists and the reverse ranges of departing witnesses.
    pub(super) fn retire_unwitnessed(&mut self) -> Result<(), Error> {
        if !self.schema.has_authored_witnesses() {
            return Ok(());
        }
        let mut retired = BTreeSet::new();
        for change in self.rows.changes()?.iter() {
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
                && let Some(list) = &change.after
            {
                for witness in decode_witnesses(list)? {
                    if locate(&mut self.rows, witness)?.is_none() {
                        if self.governed.subject.is_some() && !self.is_merging() {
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
