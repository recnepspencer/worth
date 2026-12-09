//! A transaction's home-row and system-row operations: principals,
//! memberships and grants; global records and the references branches hold
//! to them; schedule definitions; and persistent-naming batches.

use worth_authz::{Grant, GrantTarget};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_value::{PersistentNameId, Value};

use super::tx::Tx;
use crate::constraints::{
    check_unreferenced, grant_cell, grant_key, membership_key, principal_cell, principal_key, Edge,
    RECORD_REFERENCE,
};
use crate::naming::{read_lineage, Lineage, NamingBatch};
use crate::rows::{cell, RowKey, Scope, SystemCluster, NO_ITEM, PRESENCE};
use crate::time::{schedule_key, Definition, ScheduleSpec};
use crate::Error;

fn record_key(record: EntityId) -> RowKey {
    RowKey::system(Scope::Home, SystemCluster::Records, record, PRESENCE)
}

/// Each branch's count of references it took to `record`; a record
/// deletion reads the whole range, so it conflicts with any new reference.
fn reference_marker(record: EntityId, branch: BranchId) -> RowKey {
    RowKey::system(
        Scope::Home,
        SystemCluster::Records,
        record,
        SchemaAspectId::new(1),
    )
    .with_item(EntityId::new(TableId::new(0), branch.get(), 0))
}

impl Tx {
    /// Registers `principal`, active or suspended.
    pub fn set_principal(&mut self, principal: EntityId, active: bool) -> Result<(), Error> {
        self.home
            .put(principal_key(principal), principal_cell(active))
    }

    pub fn add_member(&mut self, member: EntityId, group: EntityId) -> Result<(), Error> {
        self.home
            .put(membership_key(member, group), cell(Vec::new()))
    }

    pub fn remove_member(&mut self, member: EntityId, group: EntityId) -> Result<(), Error> {
        self.home.delete(membership_key(member, group))
    }

    pub fn grant(&mut self, grant: &Grant) -> Result<(), Error> {
        self.home
            .put(grant_key(grant.target(), grant.id()), grant_cell(grant))
    }

    pub fn revoke(&mut self, target: GrantTarget, grant: EntityId) -> Result<(), Error> {
        self.home.delete(grant_key(target, grant))
    }

    /// Writes a home-global record every branch may reference.
    pub fn put_record(&mut self, record: EntityId, fields: Vec<Value>) -> Result<(), Error> {
        self.home.put(record_key(record), cell(fields))
    }

    pub fn record(&mut self, record: EntityId) -> Result<Option<Vec<Value>>, Error> {
        Ok(self
            .home
            .get(&record_key(record))?
            .map(|fields| fields.to_vec()))
    }

    /// Deletes a global record; refused while any branch head references it.
    pub fn delete_record(&mut self, record: EntityId) -> Result<(), Error> {
        let markers = reference_marker(record, BranchId::new(0)).with_item(NO_ITEM)
            ..=reference_marker(record, BranchId::new(u64::MAX));
        self.home.scan(&markers, |_, _| {})?;
        let others = self
            .base
            .branches
            .keys()
            .filter(|branch| **branch != self.branch)
            .map(|branch| self.base.head(*branch))
            .collect::<Result<Vec<_>, Error>>()?;
        check_unreferenced(others.iter().map(|head| &head.snapshot.rows), record)?;
        if self.targets_record(record)? {
            return Err(Error::StillReferencedByBranches {
                record,
                branches: 1,
            });
        }
        self.home.delete(record_key(record))
    }

    fn targets_record(&mut self, record: EntityId) -> Result<bool, Error> {
        let range = crate::constraints::in_range(record, RECORD_REFERENCE);
        Ok(self.rows.count(&range)? > 0)
    }

    /// Makes branch entity `from` reference global record `record`.
    pub fn reference_record(&mut self, from: EntityId, record: EntityId) -> Result<(), Error> {
        if self.home.get(&record_key(record))?.is_none() {
            return Err(Error::UnknownEntity(record));
        }
        // The marker counts references, so a reference taken again after
        // an unreference still writes it and conflicts a racing deletion.
        let marker = reference_marker(record, self.branch);
        let taken = match self.home.get(&marker)?.as_deref() {
            Some([Value::UInt(taken)]) => *taken,
            _ => 0,
        };
        self.home.put(marker, cell(vec![Value::UInt(taken + 1)]))?;
        Edge {
            kind: RECORD_REFERENCE,
            from,
            to: record,
        }
        .put(&mut self.rows)
    }

    pub fn unreference_record(&mut self, from: EntityId, record: EntityId) -> Result<(), Error> {
        Edge {
            kind: RECORD_REFERENCE,
            from,
            to: record,
        }
        .delete(&mut self.rows)
    }

    /// Defines or redefines a schedule on this branch. Redefinition moves
    /// its generation, so its frontier restarts from the next activation.
    /// The defining principal is stored with it, and every firing runs
    /// under that principal's rights as they stand when it fires.
    pub fn define_schedule(&mut self, spec: ScheduleSpec) -> Result<(), Error> {
        let key = schedule_key(spec.id());
        let generation = match self.rows.get(&key)? {
            Some(old) => Definition::decode(spec.id(), &old)?.generation + 1,
            None => 1,
        };
        let actor = self.actor.map(|audience| audience.principal());
        self.rows.put(
            key,
            Definition {
                spec,
                generation,
                actor,
            }
            .cell(),
        )
    }

    pub fn remove_schedule(&mut self, schedule: EntityId) -> Result<(), Error> {
        self.rows.delete(schedule_key(schedule))
    }

    /// Applies a naming batch in its verified mint order; answers each
    /// operation's output names.
    /// The lineage of `name` on this branch as this action sees it.
    pub fn lineage(&mut self, name: PersistentNameId) -> Result<Lineage, Error> {
        read_lineage(&mut self.rows, name)
    }

    pub fn name(&mut self, batch: &NamingBatch) -> Result<Vec<Vec<PersistentNameId>>, Error> {
        batch.apply(&mut self.rows)
    }
}
