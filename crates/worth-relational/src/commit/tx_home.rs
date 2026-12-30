//! A transaction's home-row and system-row operations: principals, memberships and grants;
//! global records and the references branches hold to them; and schedule definitions.

use super::tx::Tx;
use crate::{
    constraints::{
        check_grant_target, check_unreferenced, grant_cell, grant_key, membership_key,
        principal_cell, principal_key, program_nonce_key,
    },
    rows::{
        cell, keyed_fields, keyed_fields_at, keyed_record_key, keyed_row, CustodyRow, Edge,
        InertWrite, LoggedWrite, ReferenceMarkerRow, RowKey, StoredCell, SystemCluster, NO_ITEM,
        PRESENCE, RECORD_REFERENCE,
    },
    schedule::{schedule_key, Definition, ScheduleSpec},
    Error,
};
use std::collections::BTreeSet;
use worth_authz::{Grant, GrantTarget};
use worth_id::{BranchId, EntityId, SchemaAspectId, TableId};
use worth_value::{InlineBytes, Timestamp, Value};

pub fn record_id(space: &str, key: &[u8]) -> EntityId {
    use worth_id::{derive, Domain, SystemTable};
    let [a, b, c, d, e, f, g, h, i, j, k, l, ..] = derive(Domain::Record, &[space.as_bytes(), key]);
    EntityId::new(
        SystemTable::HostRecords.table(),
        u64::from_le_bytes([a, b, c, d, e, f, g, h]) >> 1,
        u32::from_le_bytes([i, j, k, l]),
    )
}

// A digest alone cannot tell a program key from a branch registry key.
// Raw IDs may write application rows only.
fn require_application_record(record: EntityId) -> Result<(), Error> {
    if record.table() == worth_id::SystemTable::HostRecords.table()
        || record.table() == crate::rows::KEYED_RECORD_TABLE
    {
        return Err(Error::Schema("reserved host record"));
    }
    Ok(())
}

pub fn record_key(record: EntityId) -> RowKey {
    RowKey::system(SystemCluster::Records, record, PRESENCE)
}

/// Each branch's count of references it took to `record`; a record
/// deletion reads the whole range, so it conflicts with any new reference.
fn reference_marker(record: EntityId, branch: BranchId) -> RowKey {
    RowKey::system(SystemCluster::Records, record, SchemaAspectId::new(1)).with_item(EntityId::new(
        TableId::new(0),
        branch.get(),
        0,
    ))
}

// Feature authority extends only to program keyed records. Home entities,
// grants, protection and custody keep their existing production fences.
fn feature_record(reference: &crate::BranchRef, key: RowKey) -> bool {
    reference.execution == crate::Execution::Feature
        && key.cluster() == SystemCluster::Records.id()
        && key.entity().table() == crate::rows::KEYED_RECORD_TABLE
}

fn inert_write(key: RowKey) -> InertWrite {
    SystemCluster::of(key.cluster())
        .map(SystemCluster::spec)
        .map_or(InertWrite::Forbidden, |spec| spec.inert_write)
}

/// The keyed owner binds receipts to the branch. Only this branch's
/// reference marker can fence deletion of a shared record.
pub(super) fn local_write(tx: &Tx, key: RowKey, durable: bool) -> Result<bool, Error> {
    Ok(match inert_write(key) {
        InertWrite::Forbidden | InertWrite::BirthRun => false,
        // Before attachment, only retirement of an unused ticket is local.
        InertWrite::AttachedCustody => durable && tx.home.peek(&key)?.is_none(),
        InertWrite::KeyedReceipt => true,
        InertWrite::BranchReferenceMarker => {
            feature_record(&tx.reference, key) || key == reference_marker(key.entity(), tx.branch)
        }
        InertWrite::DurableNonceSpend => durable && tx.home.peek(&key)?.is_some(),
    })
}

/// After authorization, consume_blobs can additionally spend an upload
/// ticket for a settled field. Seal and replay admit that receipt or
/// the durable retirement of a ticket left unused.
pub(super) fn local_commit_write(write: &LoggedWrite, reference: &crate::BranchRef) -> bool {
    match inert_write(write.key) {
        InertWrite::Forbidden => false,
        // Only seal emits birth counters. All branches advance the same
        // Home key, and replay checks the value before joining by maximum.
        InertWrite::BirthRun => write.after.is_some(),
        InertWrite::KeyedReceipt => true,
        InertWrite::BranchReferenceMarker => {
            feature_record(reference, write.key)
                || write.key == reference_marker(write.key.entity(), reference.id)
        }
        InertWrite::DurableNonceSpend => write.after.is_some(),
        InertWrite::AttachedCustody => match &write.after {
            None => super::stages::durable_outside_gesture(reference),
            Some(fields) => matches!(CustodyRow::decode(fields), Ok(CustodyRow::Attached(_))),
        },
    }
}

impl Tx {
    /// Registers `principal`, active or suspended.
    pub fn set_principal(&mut self, principal: EntityId, active: bool) -> Result<(), Error> {
        let key = principal_key(principal);
        let Some(row) = self.home.get(&key)? else {
            return self.home.put(key, principal_cell(active));
        };
        let mut standing = crate::rows::PrincipalRow::decode(&row)?;
        standing.local = active;
        self.home.put(key, standing.cell())
    }
    /// Whether `principal` is registered, active or suspended, as this
    /// transaction sees it; the read joins its read set.
    pub fn principal_registered(&mut self, principal: EntityId) -> Result<bool, Error> {
        Ok(self.home.get(&principal_key(principal))?.is_some())
    }
    /// The owner's permanent attestation that two registered principals
    /// share authorship. Both directions commit together.
    pub fn link_principals(&mut self, a: EntityId, b: EntityId) -> Result<(), Error> {
        if a == b || !self.principal_registered(a)? || !self.principal_registered(b)? {
            return Err(Error::Schema("link two different registered principals"));
        }
        for (who, other) in [(a, b), (b, a)] {
            self.home.put(
                crate::constraints::author_link(who, other),
                cell(Vec::new()),
            )?;
        }
        Ok(())
    }
    pub fn add_member(&mut self, member: EntityId, group: EntityId) -> Result<(), Error> {
        self.home
            .put(membership_key(member, group), cell(Vec::new()))
    }
    pub fn remove_member(&mut self, member: EntityId, group: EntityId) -> Result<(), Error> {
        self.home.delete(membership_key(member, group))
    }
    /// Writes `grant` with its validity window, parent grant and
    /// delegability. An entity disclosed with its owner holds no grant or
    /// deny of its own: it has exactly its owner's rights.
    pub fn grant(&mut self, grant: &Grant) -> Result<(), Error> {
        check_grant_target(&self.schema, grant.target())?;
        if let GrantTarget::Branch(branch) = grant.target() {
            self.catalog.rely_on(&self.base.branches, branch)?;
        }
        self.home
            .put(grant_key(grant.target(), grant.id()), grant_cell(grant))
    }
    /// Revokes grant `grant` on `target`; every grant delegated from it
    /// grants nothing from then on.
    pub fn revoke(&mut self, target: GrantTarget, grant: EntityId) -> Result<(), Error> {
        if let GrantTarget::Branch(branch) = target {
            self.catalog.rely_on(&self.base.branches, branch)?;
        }
        self.home.delete(grant_key(target, grant))
    }
    /// Writes a home-global record every branch may reference.
    pub fn put_record(&mut self, record: EntityId, fields: Vec<Value>) -> Result<(), Error> {
        require_application_record(record)?;
        self.put_record_fields(record, fields)
    }
    /// Write or remove a program's keyed record. Derive the address here
    /// so a caller cannot substitute a registry ID for a program key.
    pub fn write_program_record(
        &mut self,
        space: &str,
        key: &[u8],
        fields: Option<Vec<Value>>,
    ) -> Result<(), Error> {
        self.write_program_record_with_expiry(space, key, fields, None)
    }
    /// Write a program's expiring keyed record with an explicit expiry
    /// timestamp indexed in [`SystemCluster::RecordExpiries`].
    pub fn write_expiring_program_record(
        &mut self,
        space: &str,
        key: &[u8],
        fields: Vec<Value>,
        expires_at: Timestamp,
    ) -> Result<(), Error> {
        self.write_program_record_with_expiry(space, key, Some(fields), Some(expires_at))
    }
    fn write_program_record_with_expiry(
        &mut self,
        space: &str,
        key: &[u8],
        fields: Option<Vec<Value>>,
        expires_at: Option<Timestamp>,
    ) -> Result<(), Error> {
        if !space.starts_with("worth.record.") {
            return Err(Error::Schema("reserved host record"));
        }
        let row_key = keyed_record_key(space, key);
        match fields {
            Some(fields) => {
                if self.authority.disclosure_audience().is_some()
                    && fields.iter().any(|v| v.held_blob().is_some())
                {
                    return Err(super::unavailable());
                }
                let encoded = keyed_row(key, expires_at, fields)?;
                self.home.put(row_key, StoredCell::from_values(encoded)?)
            }
            None if self.home.get(&row_key)?.is_some() => self.home.delete(row_key),
            None => Ok(()),
        }
    }
    /// Reads a keyed home record (host or program) through this transaction's
    /// read set, optionally treating rows with `expiry <= now` as absent.
    pub fn keyed_record(
        &mut self,
        space: &str,
        key: &[u8],
        now: Option<Timestamp>,
    ) -> Result<Option<Vec<Value>>, Error> {
        let row_key = keyed_record_key(space, key);
        let values = self.home.values(&row_key)?.map(|fields| fields.to_vec());
        match now {
            Some(at) => keyed_fields_at(values, key, at),
            None => keyed_fields(values, key),
        }
    }
    /// Walks up to `limit` live keyed records in `space` whose user key starts
    /// with `prefix`, strictly after `after`, joining this transaction's read
    /// set and merging uncommitted writes.
    pub fn scan_program_records(
        &mut self,
        space: &str,
        prefix: &[u8],
        after: Option<RowKey>,
        limit: usize,
        now: Option<Timestamp>,
    ) -> Result<(Vec<(RowKey, InlineBytes, Vec<Value>)>, Option<RowKey>), Error> {
        self.home
            .scan_keyed_records(space, prefix, after, limit, now)
    }
    /// Spends `digest` of program `space`: false, spending nothing, when
    /// spent already. Tracked, so racing spends conflict at the fence.
    pub fn spend_program_nonce(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        let fresh = !self.program_nonce_spent(space, digest)?;
        if fresh {
            self.home
                .put(program_nonce_key(space, digest), cell(Vec::new()))?;
        }
        Ok(fresh)
    }
    /// Whether `digest` of program `space` is spent; tracked.
    pub fn program_nonce_spent(&mut self, space: &str, digest: &[u8]) -> Result<bool, Error> {
        Ok(self.home.get(&program_nonce_key(space, digest))?.is_some())
    }
    fn put_record_fields(&mut self, record: EntityId, fields: Vec<Value>) -> Result<(), Error> {
        if self.authority.disclosure_audience().is_some()
            && fields.iter().any(|v| v.held_blob().is_some())
        {
            return Err(super::unavailable());
        }
        self.home
            .put(record_key(record), StoredCell::from_values(fields)?)
    }
    pub fn record(&mut self, record: EntityId) -> Result<Option<Vec<Value>>, Error> {
        let fields = self.home.values(&record_key(record))?;
        Ok(fields.map(|fields| fields.to_vec()))
    }
    /// Deletes a global record; refused while any branch head references it.
    pub fn delete_record(&mut self, record: EntityId) -> Result<(), Error> {
        require_application_record(record)?;
        self.remove_record(record)
    }
    fn remove_record(&mut self, record: EntityId) -> Result<(), Error> {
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
        let range = crate::rows::in_range(record, RECORD_REFERENCE);
        Ok(self.rows.count(&range)? > 0)
    }
    pub(super) fn require_record(&mut self, record: EntityId) -> Result<(), Error> {
        if !self.home.contains(&record_key(record))? {
            return Err(Error::UnknownEntity(record));
        }
        Ok(())
    }
    /// Makes branch entity `from` reference global record `record`.
    pub fn reference_record(&mut self, from: EntityId, record: EntityId) -> Result<(), Error> {
        if self.schema.witnessed(from.table()) {
            return Err(Error::Schema("a settled row references no record"));
        }
        self.hold_record(record)?;
        Edge {
            kind: RECORD_REFERENCE,
            from,
            to: record,
        }
        .put(&mut self.rows)
    }
    /// Holds the record of every reference among `writes`, which a merge or a replay wrote, that
    /// its branch had not taken: the reference refuses a deleted record, and conflicts with a
    /// deletion racing it, as [`Tx::reference_record`] does.
    pub fn hold_landed_records(
        &mut self,
        writes: &[(RowKey, Option<StoredCell>)],
    ) -> Result<(), Error> {
        let mut landed = BTreeSet::new();
        for (key, _) in writes {
            if let Some(edge) = Edge::from_out_row(key).filter(|edge| edge.references_record())
                && self.rows.peek(key)?.is_some()
                && self.rows.base().get(key)?.is_none()
            {
                landed.insert(edge.to);
            }
        }
        for record in landed {
            self.hold_record(record)?;
        }
        Ok(())
    }
    /// Counts one more reference of this branch to `record`, which must stand.
    fn hold_record(&mut self, record: EntityId) -> Result<(), Error> {
        self.require_record(record)?;
        // The marker counts references, so a reference taken again after
        // an unreference still writes it and conflicts a racing deletion.
        let marker = reference_marker(record, self.branch);
        let taken = match self.home.get(&marker)? {
            Some(fields) => ReferenceMarkerRow::decode(&fields)?.taken,
            None => 0,
        };
        let taken = taken + 1;
        self.home.put(marker, ReferenceMarkerRow { taken }.cell())
    }
    pub fn unreference_record(&mut self, from: EntityId, record: EntityId) -> Result<(), Error> {
        Edge {
            kind: RECORD_REFERENCE,
            from,
            to: record,
        }
        .delete(&mut self.rows)
    }
    /// Defines or redefines a schedule on this branch. Redefinition moves its generation, so its
    /// frontier restarts from the next activation. The defining principal is stored with it, and
    /// every firing runs under that principal's rights as they stand when it fires.
    pub fn define_schedule(&mut self, spec: ScheduleSpec) -> Result<(), Error> {
        let actor = (self.authority.write_actor()).map(|audience| audience.principal());
        self.define_schedule_as(spec, actor)
    }

    /// Defines or redefines a schedule on this branch bound to `actor`.
    pub fn define_schedule_as(
        &mut self,
        spec: ScheduleSpec,
        actor: Option<worth_id::EntityId>,
    ) -> Result<(), Error> {
        let key = schedule_key(spec.id());
        let generation = match self.rows.get(&key)? {
            Some(old) => Definition::decode(spec.id(), &old)?.generation + 1,
            None => 1,
        };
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
}
