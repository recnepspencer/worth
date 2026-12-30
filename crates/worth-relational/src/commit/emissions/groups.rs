//! Close membership after the last writer and its departing donors.
//! The reverse posting survives the donor's last field, so withdrawals
//! and reparenting need neither a row scan nor a surviving old image.
use super::{links, Pending, Tx};
use crate::derived::ChildDiff;
use crate::kernel::{admit_group_birth, group_move, group_step};
use crate::rows::{
    aspect_key, cell, locate, ownership, require, source_record, EmissionSource, StoredCell,
};
use crate::schema::GroupInputs;
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{usize_to_u64, EntityId};
use worth_value::{InlineBytes, Value};

type Address = (EntityId, InlineBytes);

#[derive(Default)]
struct Changes {
    removed: Vec<EntityId>,
    added: Vec<EntityId>,
    values: Vec<Value>,
}

fn previous(tx: &mut Tx, group: &GroupInputs, member: EntityId) -> Result<Option<Address>, Error> {
    let Some(row) = tx.rows.get(&group.reverse(member))? else {
        return Ok(None);
    };
    let [Value::Entity(owner), Value::Bytes(key)] = row.fields()? else {
        return Err(Error::Corrupt("group reverse posting"));
    };
    Ok(Some((*owner, key.clone())))
}

fn current(
    tx: &mut Tx,
    group: &GroupInputs,
    member: EntityId,
) -> Result<Option<(Address, Vec<Value>)>, Error> {
    let Some(at) = locate(&mut tx.rows, member)? else {
        return Ok(None);
    };
    let mut field = |aspect| {
        let cells = tx.rows.values(&aspect_key(at, member, aspect))?;
        let Some([value]) = cells.as_deref() else {
            return Err(Error::Schema("missing group field"));
        };
        Ok(value.clone())
    };
    let Value::Entity(owner) = field(group.via)? else {
        return Err(Error::Schema("missing group owner"));
    };
    let values = group
        .fields
        .iter()
        .copied()
        .map(field)
        .collect::<Result<Vec<_>, Error>>()?;
    Ok(Some(((owner, GroupInputs::encode(&values)?), values)))
}

fn collect(
    tx: &mut Tx,
    g: &GroupInputs,
    members: BTreeSet<EntityId>,
) -> Result<BTreeMap<Address, Changes>, Error> {
    let mut changes = BTreeMap::<Address, Changes>::new();
    for member in members {
        let old = previous(tx, g, member)?;
        let next = current(tx, g, member)?;
        let equal = old.as_ref() == next.as_ref().map(|p| &p.0);
        let (remove, add) = group_move(old.is_some(), next.is_some(), equal);
        if remove && let Some(key) = old {
            changes.entry(key).or_default().removed.push(member);
            tx.rows.delete(g.reverse(member))?;
        }
        if add && let Some(((owner, key), values)) = next {
            tx.rows.put(
                g.reverse(member),
                cell(vec![Value::Entity(owner), Value::Bytes(key.clone())]),
            )?;
            let edit = changes.entry((owner, key)).or_default();
            edit.values = values;
            edit.added.push(member);
        }
    }
    Ok(changes)
}

struct Edit {
    address: Address,
    held: Option<EntityId>,
    count: u64,
    changes: Changes,
}

pub(in crate::commit) fn close(
    tx: &mut Tx,
    g: &GroupInputs,
    members: BTreeSet<EntityId>,
    names: &mut Pending,
    canonical: bool,
) -> Result<(), Error> {
    let mut diff = ChildDiff::default();
    let schema = tx.schema.clone();
    for (address, changes) in collect(tx, g, members)? {
        let (owner, key) = &address;
        let row = tx.rows.get(&g.address(*owner, key))?;
        let (held, prior) = g.prior(row.as_ref(), key)?;
        if canonical && schema.tracing_settlement() {
            for (number, _) in schema.derived_for_table(g.table()) {
                schema.count((number, *owner), |s| s.group_key_visits += 1);
            }
        }
        let (count, birth, retire) = group_step(
            prior,
            usize_to_u64(changes.removed.len()),
            usize_to_u64(changes.added.len()),
        )
        .ok_or(Error::Corrupt("group occupancy"))?;
        let edit = Edit {
            address,
            held,
            count,
            changes,
        };
        if retire {
            diff.to_remove.push(edit);
        } else if birth {
            diff.to_add.push(edit);
        } else {
            diff.to_replace.push(edit);
        }
    }
    for edit in diff.to_remove {
        let id = edit
            .held
            .ok_or(Error::Corrupt("missing group incarnation"))?;
        let (owner, key) = edit.address;
        tx.rows.delete(g.address(owner, &key))?;
        for member in edit.changes.removed {
            tx.rows.delete(g.members(id).with_item(member))?;
        }
        let writer = ownership(owner, g.output);
        if tx.rows.contains(&writer.with_item(id))? {
            names.depart(tx, writer, (g.table().get(), key), id)?;
        }
    }
    super::erase_unclaimed(tx, names)?;
    for edit in diff.to_replace.into_iter().chain(diff.to_add) {
        publish(tx, g, names, edit)?;
    }
    Ok(())
}

fn publish(tx: &mut Tx, g: &GroupInputs, names: &mut Pending, edit: Edit) -> Result<(), Error> {
    let (owner, key) = edit.address;
    let slot = g.address(owner, &key);
    let id = match edit.held {
        Some(id) => id,
        None => {
            // Another full key in this batch may have claimed the same
            // directory slot since both births were planned.
            if !admit_group_birth(tx.rows.contains(&slot)?) {
                return Err(Error::Corrupt("occupied group address"));
            }
            let at = require(&mut tx.rows, owner)?;
            let writer = ownership(owner, g.output);
            let local = (g.table().get(), key.clone());
            let id = tx
                .imported
                .slot(writer, &local)
                .unwrap_or_else(|| tx.mint(g.table(), at.scope));
            tx.rows.place(id, None, at)?;
            names.hold(tx, writer, &local, id)?;
            links::disclose(tx, id, owner)?;
            tx.rows.put(
                source_record(id),
                EmissionSource {
                    subject: owner,
                    rank: None,
                }
                .cell(),
            )?;
            tx.rows.put(
                aspect_key(at, id, g.reference),
                cell(vec![Value::Entity(owner)]),
            )?;
            tx.rows.put(
                aspect_key(at, id, g.key),
                StoredCell::from_values(edit.changes.values)?,
            )?;
            id
        }
    };
    tx.rows.put(
        slot,
        cell(vec![
            Value::Entity(id),
            Value::UInt(edit.count),
            Value::Bytes(key),
        ]),
    )?;
    for member in edit.changes.removed {
        tx.rows.delete(g.members(id).with_item(member))?;
    }
    for member in edit.changes.added {
        tx.rows
            .put(g.members(id).with_item(member), cell(Vec::new()))?;
    }
    Ok(())
}

pub(super) fn source_key(
    source: &crate::rows::RowSpace,
    g: &GroupInputs,
    id: EntityId,
) -> Result<StoredCell, Error> {
    let at = source
        .placement(id)?
        .ok_or(Error::Corrupt("missing imported group"))?;
    let row = source
        .get(&aspect_key(at, id, g.key))?
        .ok_or(Error::Corrupt("missing imported group key"))?;
    Ok(row.cell().clone())
}
