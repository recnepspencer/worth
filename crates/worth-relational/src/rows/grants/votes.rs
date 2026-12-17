//! The local root also holds a flat secondary index of the effective
//! partition, shared at fork. Edits replace only the changed id's entries.
//! For each subject, ability and polarity the newest unconditional vote
//! proves existence after the last ceiling cut. Only conditional candidates
//! need individual authorization. Seek past expired votes before decoding
//! any grants, then stop at the first live one.

use super::{
    by_id, Atom, BranchId, EntityId, Error, GrantRow, Grants, RowChange, RowKey, RowSpace,
    SchemaAspectId, Stamp, SystemCluster, AUTHORED,
};
use crate::rows::Scope;
use std::collections::BTreeSet;
use worth_authz::{Ability, Rights};
use worth_value::Timestamp;

/// Where one ability's votes sit: a built-in ability by its bit, a domain
/// ability by its full canonical digest, so no two abilities ever share
/// an index entry and a declaration's order never reaches the index.
#[derive(Clone, Copy)]
enum Lane {
    Builtin(u32),
    Domain(u64),
}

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
// Pack the subject generation, built-in ability bit and polarity there.
// The remaining subject prefix precedes the full ordered expiry, then
// grant id as a tie breaker. No timestamp or grant id is reserved as a
// sentinel. A domain ability's digest is the cluster of a Volatile key,
// which nothing else in the overlay uses: its expiring votes leave no
// room for the subject generation or polarity, so a scan confirms both
// on the grant, and their aspect is at least four, apart from the exact
// unbounded votes below. Both maps are monotone in the expiry, so a seek
// past `at` still misses no vote expiring after it.
fn expiring(subject: EntityId, lane: Lane, allow: bool, expiry: u64) -> RowKey {
    let [a, b, c, d, e, f, g, h] = expiry.to_be_bytes();
    let high = u32::from_be_bytes([a, b, c, d]);
    let low = u32::from_be_bytes([e, f, g, h]);
    let entity = EntityId::new(subject.table(), subject.slot(), high);
    match lane {
        Lane::Builtin(bit) => {
            let lane =
                u64::from(subject.generation()) << 8 | u64::from(bit) << 1 | u64::from(allow);
            RowKey::new(Scope::Home, lane, entity, SchemaAspectId::new(low))
        }
        Lane::Domain(id) => {
            RowKey::new(Scope::Volatile, id, entity, SchemaAspectId::new(low.max(4)))
        }
    }
}

fn vote(subject: EntityId, lane: Lane, allow: bool, conditional: bool) -> RowKey {
    let polarity = u32::from(allow) * 2 + u32::from(conditional);
    match lane {
        Lane::Builtin(bit) => prefix(subject, 4 + bit * 4 + polarity),
        Lane::Domain(id) => {
            RowKey::new(Scope::Volatile, id, subject, SchemaAspectId::new(polarity))
        }
    }
}

fn lanes(rights: &Rights) -> impl Iterator<Item = Lane> + '_ {
    let mut builtin = rights.builtin_bits();
    let builtin = std::iter::from_fn(move || {
        (builtin != 0).then(|| {
            let bit = builtin.trailing_zeros();
            builtin &= builtin - 1;
            Lane::Builtin(bit)
        })
    });
    builtin.chain(rights.domain().iter().map(|id| Lane::Domain(id.get())))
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
            for lane in lanes(&grant.rights) {
                edit(match grant.expires_at {
                    Some(end) => expiring(grant.subject, lane, grant.allow, ordered(end)),
                    None => vote(grant.subject, lane, grant.allow, conditional),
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
        ability: Ability,
        allow: bool,
        at: Timestamp,
        mut accept: impl FnMut(&Atom) -> Result<bool, Error>,
    ) -> Result<bool, Error> {
        let grants = self.2.get(&branch).ok_or(Error::UnknownBranch(branch))?;
        let Some(lane) = lanes(&Rights::NONE.with(ability)).next() else {
            return Ok(false);
        };
        // Cuts keep more as they get newer: an inherited allow older than
        // the newest cut without the ability lost it there.
        let cut = grants
            .cuts
            .iter()
            .rev()
            .find(|(_, kept)| allow && !kept.contains(ability))
            .map_or(Stamp::ZERO, |&(at, _)| at);
        for &subject in subjects {
            let range = vote(subject, lane, allow, false).items_range();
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
            let unbounded = vote(subject, lane, allow, true).items_range();
            let finite = ordered(at).checked_add(1).map(|start| {
                let low = expiring(subject, lane, allow, start);
                let high = expiring(subject, lane, allow, u64::MAX);
                low..=*high.items_range().end()
            });
            for range in [Some(unbounded), finite].into_iter().flatten() {
                grants.local.scan_while(&range, |key, row| {
                    if row.stamp() >= cut
                        && let Some(row) = grants.get(key.item())?
                        && (key.scope() != Scope::Volatile || votes_for(&row, subject, allow)?)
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

/// Whether the grant `row` is a vote of `subject` with polarity `allow`:
/// what a domain ability's expiring vote key leaves out.
fn votes_for(row: &Atom, subject: EntityId, allow: bool) -> Result<bool, Error> {
    let grant = GrantRow::decode(row.cell())?;
    Ok(grant.subject == subject && grant.allow == allow)
}
