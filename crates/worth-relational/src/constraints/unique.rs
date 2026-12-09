//! Unique keys as claim rows. A claim is keyed by the hash of its scope and
//! value, so checking a value is one range scan; the scan is a read, which
//! makes two concurrent claims of one value a read-set conflict at the
//! writer fence (the MVCC phantom guard).

use sha2::{Digest, Sha256};
use worth_id::{EntityId, SchemaAspectId, TableId};
use worth_value::{encode_column, Value};

use super::graph::Placement;
use crate::rows::{cell, Cell, Draft, RowChange, RowKey, Scope, SystemCluster};
use crate::schema::{Schema, UniqueDecl};
use crate::{Error, GraphLaw};

fn claim_key(rule: usize, decl: &UniqueDecl, scope: u64, value: &Value) -> Result<RowKey, Error> {
    let mut hash = Sha256::new();
    hash.update(b"worth.relational.unique\0");
    hash.update(scope.to_le_bytes());
    hash.update(encode_column(value)?.as_bytes());
    let digest: [u8; 32] = hash.finalize().into();
    let mut bucket = [0u8; 8];
    bucket.copy_from_slice(&digest[..8]);
    let holder = EntityId::new(TableId::new(rule as u32), u64::from_le_bytes(bucket), 0);
    Ok(RowKey::system(
        Scope::Branch,
        SystemCluster::Unique,
        holder,
        decl.aspect,
    ))
}

fn claim_scope(decl: &UniqueDecl, placement: Placement) -> u64 {
    if decl.global {
        u64::MAX
    } else {
        placement.scope.get()
    }
}

/// Moves `entity`'s claims on `aspect` from the `before` fields to the
/// `after` fields, refusing a value another entity already claims.
pub(crate) fn reclaim(
    schema: &Schema,
    draft: &mut Draft,
    entity: EntityId,
    placement: Placement,
    aspect: SchemaAspectId,
    fields: (Option<&Cell>, Option<&Cell>),
) -> Result<(), Error> {
    let (before, after) = fields;
    for (rule, decl) in schema
        .unique()
        .iter()
        .enumerate()
        .filter(|(_, decl)| decl.aspect == aspect)
    {
        let scope = claim_scope(decl, placement);
        let old = before.and_then(|fields| fields.get(decl.field));
        let new = after.and_then(|fields| fields.get(decl.field));
        if old == new {
            continue;
        }
        if let Some(value) = old {
            draft.delete(claim_key(rule, decl, scope, value)?.with_item(entity))?;
        }
        if let Some(value) = new {
            let key = claim_key(rule, decl, scope, value)?;
            let mut taken = false;
            draft.scan(&key.items_range(), |claim, held| {
                taken |= claim.item() != entity
                    && held.get(1) == Some(value)
                    && held.first() == Some(&Value::UInt(scope));
            })?;
            if taken {
                return Err(Error::Law {
                    law: GraphLaw::Uniqueness,
                    entity,
                });
            }
            draft.put(
                key.with_item(entity),
                cell(vec![Value::UInt(scope), value.clone()]),
            )?;
        }
    }
    Ok(())
}

/// Refuses a claim `changes` write while another entity claims the same
/// value: a merge writes both sides' claim rows without [`reclaim`], so two
/// entities created apart with one value meet only here.
pub(crate) fn check_claims(draft: &mut Draft, changes: &[RowChange]) -> Result<(), Error> {
    for change in changes {
        let (key, Some(held)) = (change.key, &change.after) else {
            continue;
        };
        if key.scope() != Scope::Branch || key.cluster() != SystemCluster::Unique.id() {
            continue;
        }
        let mut taken = false;
        draft.scan(&key.items_range(), |claim, other| {
            taken |= claim.item() != key.item() && other[..] == held[..];
        })?;
        if taken {
            return Err(Error::Law {
                law: GraphLaw::Uniqueness,
                entity: key.item(),
            });
        }
    }
    Ok(())
}
