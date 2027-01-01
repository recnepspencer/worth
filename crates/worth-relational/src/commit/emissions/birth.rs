//! Bind a birth once, before choosing its holder. The pending pool uses
//! this exact specification through handoff, deferral and batch settlement.
use super::import::source_name;
use super::names::birth_name;
use super::{Emissions, Error, Local, Tx};
use crate::naming::NameSpec;
use crate::rows::RowKey;
use crate::schema::{Occurrence, PlannedName};
use crate::Transition;
use std::collections::BTreeMap;
use worth_id::{derive, Domain, EntityId, ScopeKey};

/// Reservation projects the current name without binding a renewable
/// root. Its ordinal can still advance when live successors consume it.
pub(super) fn spec(
    tx: &mut Tx,
    owner: EntityId,
    scope: ScopeKey,
    (scheme, occurrence): &(u32, Occurrence),
) -> Result<NameSpec, Error> {
    match occurrence {
        Occurrence::Authored(key) => Ok(NameSpec::new(*scheme, key.as_bytes())),
        Occurrence::Renewable(key) | Occurrence::Native(key) => {
            available(tx, owner, scope, *scheme, key.as_bytes())
        }
    }
}

pub(super) fn bind(
    tx: &mut Tx,
    (writer, owner): (RowKey, EntityId),
    scope: ScopeKey,
    rows: &Emissions,
    held: &super::Owned,
) -> Result<BTreeMap<Local, PlannedName<NameSpec>>, Error> {
    let mut plans = BTreeMap::new();
    for (local, plan) in rows.names.iter() {
        let bound = match plan {
            PlannedName::Birth(birth) => {
                // Only this subject's surviving slot may omit its history.
                // Never infer a sibling transfer from a matching local key.
                if matches!(birth.1, Occurrence::Native(_))
                    && let Some(&child) = held.get(local)
                    && tx.imported.slot(writer, local).is_none_or(|id| id == child)
                    && let Some(name) = super::names::held(tx, child)?
                {
                    check_incoming(tx, writer, local, name)?;
                    continue;
                }
                let spec = spec(tx, owner, scope, birth)?;
                if matches!(birth.1, Occurrence::Renewable(_) | Occurrence::Native(_)) {
                    check_incoming(tx, writer, local, birth_name(&spec))?;
                }
                PlannedName::Birth(spec)
            }
            PlannedName::Split(key, side) => PlannedName::Split(key.clone(), side.clone()),
            PlannedName::Merge(keys) => PlannedName::Merge(keys.clone()),
            PlannedName::MergeKeeping(key, others) => {
                PlannedName::MergeKeeping(key.clone(), others.clone())
            }
            PlannedName::Retire => PlannedName::Retire,
        };
        plans.insert(local.clone(), bound);
    }
    Ok(plans)
}

/// A merge carries the source holder and its authored references together.
/// A pick or inverse replays just one change against the target's history.
fn check_incoming(
    tx: &Tx,
    writer: RowKey,
    local: &Local,
    expected: worth_value::PersistentNameId,
) -> Result<(), Error> {
    if matches!(
        tx.transition(),
        Transition::ThreeWayMerge | Transition::AdoptGesture
    ) && let Some(source) = &tx.imported.source
        && let Some(id) = tx.imported.slot(writer, local)
        && let Some(origin) = tx.imported.origin(id)
        && let Some(incoming) = source_name(source, origin)?
        && incoming != expected
    {
        return Err(Error::Naming("divergent emitted lineage"));
    }
    Ok(())
}

fn available(
    tx: &mut Tx,
    owner: EntityId,
    scope: ScopeKey,
    scheme: u32,
    occurrence: &[u8],
) -> Result<NameSpec, Error> {
    // Separate framed fields make ordinary occurrences disjoint. Only
    // authored data and the scope qualify the root, never allocated ids.
    let digest = derive(
        Domain::Occurrence,
        &[&scope.get().to_le_bytes(), occurrence],
    );
    let spec = |ordinal| NameSpec::from_digest(scheme, digest).discriminator(ordinal);
    let mut taken = |ordinal| {
        let name = birth_name(&spec(ordinal));
        // Carry has landed any imported history and apply has committed
        // the live splits and merges. Only those records count.
        tx.with_naming(|n| {
            let Some(record) = n.read(name)? else {
                return Ok(false);
            };
            Ok(record.owner == Some(owner)
                && record.scopes == [scope]
                && !record.successors.is_empty()
                && !n.unobserved(&record)?
                && n.is_disclosed(&record)?)
        })
    };
    // Consumption is permanent. Bracket the end of the consumed prefix,
    // then bisect, without walking the history of earlier incarnations.
    if !taken(0)? {
        return Ok(spec(0));
    }
    let (mut lo, mut hi) = (0, 1_u64);
    while taken(hi)? {
        lo = hi;
        hi = hi
            .checked_mul(2)
            .ok_or(Error::Naming("birth occurrences exhausted"))?;
    }
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if taken(mid)? {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Ok(spec(hi))
}

pub(super) fn restored(
    tx: &mut Tx,
    plan: Option<&PlannedName<NameSpec>>,
) -> Result<Option<EntityId>, Error> {
    match plan {
        Some(PlannedName::Birth(spec)) => tx.retired_holder(spec),
        _ => Ok(None),
    }
}
