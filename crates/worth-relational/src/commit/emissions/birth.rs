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

pub(super) fn bind(
    tx: &mut Tx,
    (writer, owner): (RowKey, EntityId),
    scope: ScopeKey,
    rows: &Emissions,
) -> Result<BTreeMap<Local, PlannedName<NameSpec>>, Error> {
    let mut plans = BTreeMap::new();
    for (local, plan) in rows.names.iter() {
        let bound = match plan {
            PlannedName::Birth((scheme, Occurrence::Authored(key))) => {
                PlannedName::Birth(NameSpec::new(*scheme, key.as_bytes()))
            }
            PlannedName::Birth((scheme, Occurrence::Renewable(key))) => {
                let spec = available(tx, owner, scope, *scheme, key.as_bytes())?;
                check_incoming(tx, writer, local, &spec)?;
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
fn check_incoming(tx: &Tx, writer: RowKey, local: &Local, spec: &NameSpec) -> Result<(), Error> {
    if matches!(
        tx.transition(),
        Transition::ThreeWayMerge | Transition::AdoptGesture
    ) && let Some(source) = &tx.imported.source
        && let Some(id) = tx.imported.slot(writer, local)
        && let Some(origin) = tx.imported.origin(id)
        && let Some(incoming) = source_name(source, origin)?
        && incoming != birth_name(spec)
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

/// A retained typed sibling witnesses the exact split parent. Restore only
/// its unconsumed side on its recorded life, inside this writer and owner.
/// Never search by label across unrelated histories.
pub(super) fn returning_side(
    tx: &mut Tx,
    owner: EntityId,
    slots: &super::Owned,
    set: &super::names::Set,
    local: &Local,
) -> Result<Option<(EntityId, crate::Record)>, Error> {
    use crate::naming::{Discriminator, NameHolder, NameState};
    let Some(PlannedName::Split(parent, wanted)) = set.plans.get(local) else {
        return Ok(None);
    };
    if slots.contains_key(&(local.0, parent.clone())) {
        return Ok(None);
    }
    let mut witness = None;
    for (slot, plan) in &set.plans {
        let PlannedName::Split(key, side) = plan else {
            continue;
        };
        if slot.0 != local.0 || key != parent || side == wanted {
            continue;
        }
        let Some(&id) = slots.get(slot) else { continue };
        let Some(name) = super::names::held(tx, id)? else {
            continue;
        };
        let sibling = tx.with_naming(|n| n.disclosed(name))?;
        if sibling.owner != Some(owner)
            || sibling.discriminator != Discriminator::Typed(side.clone())
        {
            continue;
        }
        let [root] = sibling.parents.as_slice() else {
            continue;
        };
        if witness.replace(*root).is_some_and(|prior| prior != *root) {
            return Err(Error::Naming("ambiguous split parent"));
        }
    }
    let Some(root) = witness else { return Ok(None) };
    let parent = tx.with_naming(|n| n.disclosed(root))?;
    if parent.owner != Some(owner) || parent.scheme != wanted.scheme {
        return Ok(None);
    }
    for name in parent.successors {
        let mut record = tx.with_naming(|n| n.disclosed(name))?;
        if record.parents != [root]
            || record.owner != Some(owner)
            || record.discriminator != Discriminator::Typed(wanted.clone())
            || !record.successors.is_empty()
        {
            continue;
        }
        if let Some(id) = tx.retired_entity(name)? {
            record.state = NameState::Live {
                holder: NameHolder::Entity(id),
            };
            return Ok(Some((id, record)));
        }
    }
    Ok(None)
}
