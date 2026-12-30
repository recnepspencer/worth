//! A departure is a change of address or life, including a rekey with
//! unchanged directory and name. The opening head supplies the request.
//! Both warm settlement and WAL admission use the same net delta.
use crate::kernel::{merge_changed, same_life, Life};
use crate::rows::{
    directory_key, locate, ownership, source_record, sources, targets, DirectoryRow, Draft,
    EmissionSource, OwnershipRow, RowChange, RowKey, SystemCluster, PRESENCE,
};
use crate::schema::{Emissions, EmittedEndpoint};
use crate::{BrokenReference, Error, ReferenceBreach, Schema};
use std::collections::BTreeSet;
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::InlineBytes;

pub(crate) struct Occupant {
    pub(crate) id: EntityId,
    pub(crate) at: DirectoryRow,
    pub(crate) owner: EntityId,
    pub(crate) key: Option<InlineBytes>,
}

impl Occupant {
    pub(crate) fn compare(&self, next: Option<&Self>) -> Life {
        Life {
            opening: true,
            placed: next.is_some(),
            table: next.is_some_and(|n| n.id.table() == self.id.table()),
            scope: next.is_some_and(|n| n.at.scope == self.at.scope),
            owner: next.is_some_and(|n| n.owner == self.owner),
            key: next.is_some_and(|n| n.key == self.key),
            slot: next.is_some_and(|n| n.id.slot() == self.id.slot()),
            generation: next.is_some_and(|n| n.id.generation() == self.id.generation()),
        }
    }
}

pub(crate) fn anchor_slot(
    schema: &Schema,
    rows: &mut Draft,
    id: EntityId,
    output: SchemaAspectId,
) -> Result<RowKey, Error> {
    if schema.emitter(id.table()) != Some(output) {
        return Ok(ownership(id, output));
    }
    let cell = rows
        .get(&source_record(id))?
        .ok_or(Error::Corrupt("missing anchor source"))?;
    let subject = EmissionSource::decode(&cell)?.subject;
    Ok(ownership(subject, output).with_item(id))
}

pub(crate) fn occupant(
    schema: &Schema,
    rows: &mut Draft,
    id: EntityId,
) -> Result<Option<Occupant>, Error> {
    let Some(at) = locate(rows, id)? else {
        return Ok(None);
    };
    let Some(output) = schema.emitter(id.table()) else {
        return Ok(Some(Occupant {
            id,
            at,
            owner: id,
            key: None,
        }));
    };
    let (owner, key) = emitted_address(schema, rows, id, output)?;
    Ok(Some(Occupant {
        id,
        at,
        owner,
        key: Some(key),
    }))
}

pub(super) fn emitted_address(
    schema: &Schema,
    rows: &mut Draft,
    id: EntityId,
    output: SchemaAspectId,
) -> Result<(EntityId, InlineBytes), Error> {
    let slot = anchor_slot(schema, rows, id, output)?;
    let cell = rows
        .get(&slot)?
        .ok_or(Error::Corrupt("missing reference target ownership"))?;
    let owner = if let Some(class) = schema.classes().child(id.table()) {
        let owners = targets(rows, id, class.via)?;
        let [owner] = owners.as_slice() else {
            return Err(Error::Corrupt("invalid reference owner"));
        };
        *owner
    } else {
        slot.entity()
    };
    Ok((owner, OwnershipRow::decode(&cell)?.key))
}

pub(crate) fn affected_holders(schema: &Schema, changes: &[RowChange]) -> BTreeSet<EntityId> {
    use crate::kernel::{affected_holder, Affected, HolderChange};
    changes
        .iter()
        .filter_map(|change| {
            let key = change.key;
            let table = key.entity().table();
            let owner_edge = crate::rows::Edge::from_out_row(&key).is_some_and(|edge| {
                schema
                    .classes()
                    .child(table)
                    .is_some_and(|class| class.via == edge.kind)
            });
            match affected_holder(HolderChange {
                before: change.before.is_some(),
                directory: key == directory_key(key.entity()),
                removed: change.after.is_none(),
                emitted: schema.emitted(table),
                owner_edge,
                emissions: key.cluster() == SystemCluster::Emissions.id(),
                presence: key.aspect() == PRESENCE,
                item: key.item() != crate::rows::NO_ITEM,
            }) {
                Affected::Entity => Some(key.entity()),
                Affected::Item => Some(key.item()),
                Affected::Neither => None,
            }
        })
        .collect()
}

pub(crate) struct Withdrawal {
    pub(crate) table: TableId,
    pub(crate) output: SchemaAspectId,
    pub(crate) broken: BrokenReference,
}

/// Both native ranges are already sorted by the opposite ID. Merge them
/// with two advancing cursors, visiting each incident role exactly once.
fn incidence(
    before: Vec<EntityId>,
    after: Vec<EntityId>,
) -> impl Iterator<Item = (EntityId, bool, bool)> {
    let mut old = before.into_iter().peekable();
    let mut new = after.into_iter().peekable();
    std::iter::from_fn(move || {
        let id = match (old.peek(), new.peek()) {
            (Some(a), Some(b)) => *a.min(b),
            (Some(a), None) | (None, Some(a)) => *a,
            (None, None) => return None,
        };
        Some((
            id,
            old.next_if_eq(&id).is_some(),
            new.next_if_eq(&id).is_some(),
        ))
    })
}

/// A renewed name can leave the same edge bytes in place. Its new
/// request must be recoverable from the frozen field or anchor suffix.
struct Role {
    anchor: EntityId,
    slot: RowKey,
    kind: u32,
    field: Option<SchemaAspectId>,
    number: u32,
}

impl Role {
    fn replacement(
        &self,
        (schema, opening, rows): (&Schema, &mut Draft, &mut Draft),
        (prior, actual): (&Occupant, Option<&Occupant>),
        stood: bool,
        requests: &mut impl FnMut(u32, EntityId) -> Result<Option<Emissions>, Error>,
    ) -> Result<(bool, bool), Error> {
        let association = |draft: &mut Draft, slot: RowKey| -> Result<_, Error> {
            Ok(draft
                .get(&slot)?
                .as_ref()
                .map(OwnershipRow::decode)
                .transpose()?
                .and_then(|mut r| r.keyed.remove(&(self.kind, prior.id))))
        };
        let key = actual.and_then(|a| a.key.as_ref());
        if let Some(aspect) = self.field {
            let Some(key) = key else {
                return Ok((false, false));
            };
            let Some(cell) = rows.get(&self.slot)? else {
                return Ok((false, false));
            };
            let local = (
                (self.anchor.table().get(), OwnershipRow::decode(&cell)?.key),
                aspect.get(),
            );
            let emitted = requests(self.number, self.slot.entity())?;
            let requested = emitted.as_ref().and_then(|e| e.bound.get(&local));
            Ok((
                matches!(requested,Some(EmittedEndpoint::Keyed(k)) if k==key),
                prior.key.as_ref() != Some(key),
            ))
        } else {
            let previous = if stood {
                let slot = anchor_slot(schema, opening, self.anchor, self.slot.aspect())?;
                association(opening, slot)?
            } else {
                None
            };
            let next = association(rows, self.slot)?;
            Ok((key.is_some() && next.as_ref() == key, previous != next))
        }
    }
}

pub(crate) fn withdrawn(
    schema: &Schema,
    opening: &mut Draft,
    rows: &mut Draft,
    (mut affected, withdrawn_on_source): (BTreeSet<EntityId>, &BTreeSet<EntityId>),
    work: Option<&worth_exec::Work>,
    mut requests: impl FnMut(u32, EntityId) -> Result<Option<Emissions>, Error>,
) -> Result<Vec<Withdrawal>, Error> {
    let mut failures = Vec::new();
    if !schema.derived().iter().any(|d| !d.links.is_empty()) {
        return Ok(failures);
    }
    let mut old = Vec::new();
    let mut pairs = Vec::new();
    affected.extend(withdrawn_on_source);
    for (index, id) in affected.into_iter().enumerate() {
        if index.is_multiple_of(1024)
            && let Some(work) = work
        {
            work.checkpoint()?;
        }
        if let Some(prior) = occupant(schema, opening, id)? {
            // A physically unchanged target row can have lost its life
            // on the other branch since their common base.
            let after = if withdrawn_on_source.contains(&id) {
                None
            } else {
                occupant(schema, rows, id)?
            };
            pairs.push(prior.compare(after.as_ref()));
            old.push(prior);
        }
    }
    let mut visited = 0usize;
    for i in merge_changed(&pairs) {
        let prior = old.get(i).ok_or(Error::Corrupt("invalid changed holder"))?;
        let target = prior.id;
        // One claim lookup per departed address, never one per edge.
        let holder = if let Some(key) = prior
            .key
            .as_ref()
            .filter(|_| schema.address(target.table()).is_some())
        {
            super::address_holder(schema, rows, prior.at, prior.owner, target.table(), key)?
        } else {
            Some(target)
        };
        let next = holder
            .map(|id| occupant(schema, rows, id))
            .transpose()?
            .flatten();
        let continuity =
            !withdrawn_on_source.contains(&target) && same_life(prior.compare(next.as_ref()), None);
        let actual = occupant(schema, rows, target)?;
        for (number, decl) in schema.derived().iter().enumerate() {
            for &kind in &decl.links {
                let rel = schema.relation(kind)?;
                let (table, out) = schema.link_anchor(rel, decl.output)?;
                if (if out { rel.to() } else { rel.from() }) != target.table() {
                    continue;
                }
                // The opening range also survives a forged deletion of both
                // halves during replay. Fence the candidate range against new
                // arrivals, including requests bound in an earlier wave.
                let incident = |draft: &mut Draft| {
                    if out {
                        sources(draft, target, kind)
                    } else {
                        targets(draft, target, kind)
                    }
                };
                let number =
                    u32::try_from(number).map_err(|_| Error::Corrupt("invalid producer number"))?;
                for (anchor, stood, attached) in incidence(incident(opening)?, incident(rows)?) {
                    if visited.is_multiple_of(1024)
                        && let Some(work) = work
                    {
                        work.checkpoint()?;
                    }
                    visited += 1;
                    if locate(rows, anchor)?.is_none() {
                        continue;
                    }
                    let slot = anchor_slot(schema, rows, anchor, decl.output)?;
                    let subject = slot.entity();
                    let reattached = if let Some(id) = holder.filter(|&id| id != target) {
                        let (from, to) = if out { (anchor, id) } else { (id, anchor) };
                        rows.contains(&crate::rows::out_key(from, kind, to))?
                    } else {
                        false
                    };
                    let role = Role {
                        anchor,
                        slot,
                        kind,
                        field: rel.linked_field().map(|(aspect, _)| aspect),
                        number,
                    };
                    let (rebound, changed_request) = if attached && decl.references() {
                        role.replacement(
                            (schema, opening, rows),
                            (prior, actual.as_ref()),
                            stood,
                            &mut requests,
                        )?
                    } else {
                        (false, false)
                    };
                    if crate::kernel::request_survives(
                        continuity,
                        !attached && !reattached,
                        rebound,
                        changed_request,
                    ) {
                        continue;
                    }
                    let field = decl
                        .reference_fields
                        .get(&kind)
                        .copied()
                        .unwrap_or("relation");
                    let row = decl
                        .keys
                        .iter()
                        .find(|k| k.table == table)
                        .map_or(field, |k| k.name);
                    failures.push(Withdrawal {
                        table,
                        output: decl.output,
                        broken: BrokenReference {
                            row,
                            field,
                            subject,
                            breach: ReferenceBreach::Withdrawn,
                        },
                    });
                }
            }
        }
    }
    Ok(failures)
}
