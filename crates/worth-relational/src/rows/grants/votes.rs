//! The local root also holds a flat secondary index of the effective
//! partition, shared at fork. Edits replace only the changed id's entries.
//! For each subject, ability and polarity the newest unconditional vote
//! proves existence after the last ceiling cut. Only conditional candidates
//! need individual authorization. Seek past expired votes before decoding
//! any grants, then stop at the first live one.

use super::{
    by_id, Atom, BranchId, EntityId, Error, GrantRow, Grants, Masks, RowChange, RowKey, RowSpace,
    SchemaAspectId, Stamp, SystemCluster, AUTHORED,
};
use std::collections::BTreeSet;
use worth_value::Timestamp;

fn prefix(subject: EntityId, aspect: u32) -> RowKey {
    RowKey::system(
        SystemCluster::HomeGrants,
        subject,
        SchemaAspectId::new(aspect),
    )
}

fn ordered(at: Timestamp) -> u64 {
    at.unix_micros().cast_unsigned() ^ (1 << 63)
}

// In the private overlay, low Home clusters are disjoint from HomeGrants.
// Pack the subject generation, seven-bit ability and polarity there. The
// remaining subject prefix precedes the full ordered expiry, then grant id
// as a tie breaker. No timestamp or grant id is reserved as a sentinel.
fn expiring(subject: EntityId, bit: u32, allow: bool, expiry: u64) -> RowKey {
    let lane = u64::from(subject.generation()) << 8 | u64::from(bit) << 1 | u64::from(allow);
    let [a, b, c, d, e, f, g, h] = expiry.to_be_bytes();
    let high = u32::from_be_bytes([a, b, c, d]);
    let low = u32::from_be_bytes([e, f, g, h]);
    RowKey::new(
        crate::rows::Scope::Home,
        lane,
        EntityId::new(subject.table(), subject.slot(), high),
        SchemaAspectId::new(low),
    )
}

fn vote(subject: EntityId, bit: u32, allow: bool, conditional: bool) -> RowKey {
    prefix(
        subject,
        4 + bit * 4 + u32::from(allow) * 2 + u32::from(conditional),
    )
}

fn bits((mut builtin, mut custom): Masks) -> impl Iterator<Item = u32> {
    std::iter::from_fn(move || {
        if builtin != 0 {
            let bit = builtin.trailing_zeros();
            builtin &= builtin - 1;
            Some(bit)
        } else if custom != 0 {
            let bit = custom.trailing_zeros();
            custom &= custom - 1;
            Some(64 + bit)
        } else {
            None
        }
    })
}

impl Grants {
    pub(super) fn index_votes(&mut self, change: &RowChange, at: Stamp) -> Result<(), Error> {
        let key = by_id(change.key.item());
        let old = match self.local.get(&key)? {
            Some(row) => Some(row),
            None => self.basis.get(&key)?,
        };
        let mut edits = Vec::new();
        let marker = super::cell(Vec::new());
        for (fields, add) in [
            (old.as_ref().map(|r| r.cell()), false),
            (change.after.as_ref(), true),
        ] {
            let Some(fields) = fields.filter(|f| !f.is_empty()) else {
                continue;
            };
            let grant = GrantRow::decode(fields)?;
            let conditional = grant.valid_from.is_some()
                || grant.emergency.is_some()
                || grant.purpose.is_some()
                || grant.parent.is_some();
            let mut edit = |key: RowKey| {
                edits.push(RowChange {
                    key: key.with_item(grant.id),
                    before: None,
                    after: add.then(|| marker.clone()),
                    phase: AUTHORED,
                })
            };
            for bit in bits((grant.builtin, grant.custom)) {
                edit(match grant.expires_at {
                    Some(end) => expiring(grant.subject, bit, grant.allow, ordered(end)),
                    None => vote(grant.subject, bit, grant.allow, conditional),
                });
            }
        }
        self.local.write(&edits, |_| at)
    }
}

impl RowSpace {
    pub(crate) fn branch_vote(
        &self,
        branch: BranchId,
        subjects: &BTreeSet<EntityId>,
        masks: Masks,
        allow: bool,
        at: Timestamp,
        mut accept: impl FnMut(&Atom) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let grants = self.2.get(&branch).ok_or(Error::UnknownBranch(branch))?;
        let Some(bit) = bits(masks).next() else {
            return Ok(false);
        };
        let cut = grants
            .cuts
            .iter()
            .find_map(|&(at, (b, c))| {
                (allow && (b & masks.0 != 0 || c & masks.1 != 0)).then_some(at)
            })
            .unwrap_or(Stamp::ZERO);
        for &subject in subjects {
            let range = vote(subject, bit, allow, false).items_range();
            if grants
                .local
                .range_stamp(&range)?
                .newest
                .is_some_and(|stamp| stamp >= cut)
            {
                return Ok(true);
            }
        }
        for &subject in subjects {
            let mut found = false;
            let unbounded = vote(subject, bit, allow, true).items_range();
            let finite = ordered(at).checked_add(1).map(|start| {
                let low = expiring(subject, bit, allow, start);
                let high = expiring(subject, bit, allow, u64::MAX);
                low..=*high.items_range().end()
            });
            for range in [Some(unbounded), finite].into_iter().flatten() {
                grants.local.scan_while(&range, |key, row| {
                    if row.stamp() >= cut
                        && let Some(row) = grants.get(key.item())?
                    {
                        found = accept(&row)?;
                    }
                    Ok(!found)
                })?;
                if found {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}
