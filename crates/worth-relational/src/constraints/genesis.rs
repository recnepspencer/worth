//! Only an active standing followed by the owner's explicit, canonical
//! root allows may travel in an incarnation. No row authoring API escapes.

use worth_authz::{Grant, GrantTarget, Rights};
use worth_id::{derive, usize_to_u64, Domain, EntityId};
use worth_value::{ColumnReader, ColumnWriter, DecodeBudget, TypeFingerprint, WorthBinaryValue};

use super::grant_rows::{
    check_grant_target, decode_grant, grant_cell, grant_key, grant_named, target_of, target_slot,
};
use super::{principal_cell, principal_key};
use crate::rows::LoggedWrite;
use crate::schema::Schema;
use crate::Error;

/// Untrusted configuration consumed only by the attempted creation.
// v2-guard: plain-data
pub struct InitialOwner {
    pub key: Vec<u8>,
    pub grants: Vec<(GrantTarget, Rights)>,
}

fn standing(owner: EntityId) -> LoggedWrite {
    LoggedWrite::authored(principal_key(owner), Some(principal_cell(true)))
}

fn allowance(owner: EntityId, target: GrantTarget, rights: Rights) -> LoggedWrite {
    // Frame the principal and the grant row's target (aspect tag + slot)
    // independently. Rights can change without changing this grant's id.
    let (slot, tag) = target_slot(target);
    let encoded = [tag.to_le_bytes().as_slice(), &slot.to_le_bytes()].concat();
    let label = derive(
        Domain::Grant,
        &[b"initial-owner/v1", &owner.to_le_bytes(), &encoded],
    );
    let id = grant_named(&label);
    let grant = Grant::allow(id, owner, rights, target);
    LoggedWrite::authored(grant_key(target, id), Some(grant_cell(&grant)))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Genesis(Vec<LoggedWrite>);

impl Genesis {
    pub(crate) fn enroll(schema: &Schema, mut request: InitialOwner) -> Result<Self, Error> {
        use Error::InvalidInitialOwner as Invalid;
        if request.key.is_empty() || request.grants.is_empty() {
            return Err(Invalid("a key and explicit grants are required"));
        }
        request.grants.sort_unstable_by_key(|(target, _)| *target);
        let owner = schema.principal_named(&request.key);
        let mut writes = vec![standing(owner)];
        let mut previous = None;
        for (target, rights) in request.grants {
            if rights.is_empty() || previous == Some(target) {
                return Err(Invalid(
                    "grant targets must be distinct and rights nonempty",
                ));
            }
            check_grant_target(schema, target)?;
            writes.push(allowance(owner, target, rights));
            previous = Some(target);
        }
        // The outer vector spends one item per write and the inner vectors
        // one per field. All cells here are fixed-size scalars. The stored
        // item budget binds before the 16 MiB single WAL frame limit.
        let items = writes
            .iter()
            .map(|w| 1 + w.after.as_ref().map_or(0, |v| usize_to_u64(v.len())))
            .sum::<u64>();
        if items > DecodeBudget::STORED.items() {
            return Err(Invalid("grants exceed the stored item budget"));
        }
        Ok(Self(writes))
    }

    pub(crate) fn writes(&self, schema: &Schema) -> Result<Vec<LoggedWrite>, Error> {
        let Some((first, grants)) = self.0.split_first() else {
            return Err(Error::Corrupt("empty owner enrollment"));
        };
        if first.key.entity().table() != schema.registration_table() {
            return Err(Error::Corrupt("initial owner principal table"));
        }
        for row in grants {
            check_grant_target(schema, target_of(row.key)?)?;
        }
        Ok(self.0.clone())
    }
}

impl WorthBinaryValue for Genesis {
    const FINGERPRINT: TypeFingerprint = Vec::<LoggedWrite>::FINGERPRINT;
    const MIN_WIRE_BYTES: usize = Vec::<LoggedWrite>::MIN_WIRE_BYTES;

    fn encode(&self, out: &mut ColumnWriter) -> Result<(), worth_value::Error> {
        out.write(&self.0)
    }

    fn decode(input: &mut ColumnReader<'_>) -> Result<Self, worth_value::Error> {
        let bad = || worth_value::Error::OutOfRange {
            what: "initial owner enrollment",
        };
        let rows = input.read::<Vec<LoggedWrite>>()?;
        let (first, grants) = rows.split_first().ok_or_else(bad)?;
        let owner = first.key.entity();
        if grants.is_empty()
            || owner.generation() != 0
            || owner.slot() >> 63 != 0
            || *first != standing(owner)
        {
            return Err(bad());
        }
        // Compare the entire row, including cluster, key, phase, subject,
        // authority masks and every optional grant field. A decoder alone
        // could silently narrow an allow with unknown bits.
        let mut previous = None;
        for row in grants {
            let target = target_of(row.key).map_err(|_| bad())?;
            let fields = row.after.as_deref().ok_or_else(bad)?;
            let grant = decode_grant(target, fields).map_err(|_| bad())?;
            if previous.is_some_and(|last| last >= target)
                || grant.rights().is_empty()
                || *row != allowance(owner, target, grant.rights())
            {
                return Err(bad());
            }
            previous = Some(target);
        }
        Ok(Self(rows))
    }
}
