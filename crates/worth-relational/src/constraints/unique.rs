//! Unique keys as claim rows. A claim is keyed by the hash of its scope and
//! value, so checking a value is one range scan; the scan is a read, which
//! makes two concurrent claims of one value a read-set conflict at the
//! writer fence (the MVCC phantom guard).

mod bucket;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};
use worth_value::{encode_column, InlineBytes, Value};

use crate::rows::{
    directory_key, locate, DirectoryRow, Draft, RowKey, Scope, StoredCell, StoredValue,
    SystemCluster, UniqueClaimRow, PRESENCE, RESERVED_CLUSTERS,
};
use crate::schema::{Schema, UniqueDecl};
use worth_value::GraphBreach;

use crate::indexes::key_over_budget;
use crate::Error;

fn claim_key(rule: usize, decl: &UniqueDecl, scope: u64, value: &Value) -> Result<RowKey, Error> {
    let bucket = Derivation::new(Domain::UniqueClaim)
        .fixed(&scope.to_le_bytes())
        .fixed(encode_column(value)?.as_bytes())
        .word();
    let rule = u32::try_from(rule)
        .map_err(|_| Error::Schema("a schema declares at most 4294967295 unique rules"))?;
    let holder = EntityId::new(TableId::new(rule), bucket, 0);
    Ok(RowKey::system(SystemCluster::Unique, holder, decl.aspect))
}

fn claim_scope(decl: &UniqueDecl, placement: DirectoryRow) -> u64 {
    if decl.global {
        u64::MAX
    } else {
        placement.scope.get()
    }
}

/// What a previewing reader observes: whether it may observe `aspect` of
/// `entity` everywhere the entity stands. A claim collision or a producer
/// refusal the reader may not observe never decides its preview (S8); a
/// commit has no reader to spare, and refuses every one.
#[derive(Clone, Copy)]
pub enum Observation<'a> {
    /// A new output has no placement on either head. Its placement
    /// and emitting subjects are in the private merge draft.
    Field(SchemaAspectId, Option<&'a Draft>),
    Class(&'a crate::rows::RowSpace),
    Retired(worth_value::PersistentNameId),
}

impl Observation<'_> {
    /// A field observation requires the row and every cell of the aspect.
    /// A sealed summary cannot disclose a producer's refusal.
    pub fn allows_field(
        disclosure: &worth_authz::Disclosure<'_>,
        row: worth_authz::RowRef,
        shape: &worth_authz::RowShape,
    ) -> Result<bool, Error> {
        let access = disclosure.row(row, shape)?;
        Ok(access.is_visible()
            && (0..shape.len()).all(|i| access.optional(i, || Some(())).influence_bit()))
    }
}

pub type Observes = Arc<dyn Fn(EntityId, Observation<'_>) -> Result<bool, Error> + Send + Sync>;

pub fn preview_sees(preview: Option<&Observes>, id: EntityId) -> Result<bool, Error> {
    preview.map_or(Ok(true), |sees| {
        sees(id, Observation::Field(PRESENCE, None))
    })
}

/// Moves `entity`'s claims on `aspect` from the `before` fields to the
/// `after` fields, refusing a value another entity already claims.
pub(crate) fn reclaim(
    schema: &Schema,
    draft: &mut Draft,
    entity: EntityId,
    placement: DirectoryRow,
    aspect: SchemaAspectId,
    fields: (Option<&StoredCell>, Option<&StoredCell>),
) -> Result<(), Error> {
    claim(schema, draft, (entity, placement, aspect), fields, None)
}

/// [`reclaim`], a collision refusing only where `observes` (a previewing
/// reader's) observes the key on the claiming entity and on any holder.
fn claim(
    schema: &Schema,
    draft: &mut Draft,
    (entity, placement, aspect): (EntityId, DirectoryRow, SchemaAspectId),
    (before, after): (Option<&StoredCell>, Option<&StoredCell>),
    observes: Option<&Observes>,
) -> Result<(), Error> {
    for (rule, decl) in schema
        .unique()
        .iter()
        .enumerate()
        .filter(|(_, decl)| decl.aspect == aspect)
    {
        let scope = claim_scope(decl, placement);
        let old = before.and_then(|fields| fields.slot(decl.field));
        let new = after.and_then(|fields| fields.slot(decl.field));
        if old == new {
            continue;
        }
        // A claim is keyed by its value, so a spilled value claims nothing.
        fn keyed(slot: &StoredValue) -> Result<&Value, Error> {
            slot.inline().ok_or_else(key_over_budget)
        }
        let old = old.as_ref().map(keyed).transpose()?;
        let new = new.as_ref().map(keyed).transpose()?;
        if let Some(value) = old {
            draft.delete(claim_key(rule, decl, scope, value)?.with_item(entity))?;
        }
        if let Some(value) = new {
            let key = claim_key(rule, decl, scope, value)?;
            let mut holders = Vec::new();
            draft.scan(&key.items_range(), |claim, held| {
                if claim.item() != entity
                    && UniqueClaimRow::decode(held) == Some(UniqueClaimRow { scope, value })
                {
                    holders.push(claim.item());
                }
            })?;
            // An emitted digest is a bucket. Only exact addresses compete,
            // including when replay reconstructs claims from the row tree.
            if !holders.is_empty()
                && schema
                    .address(entity.table())
                    .is_some_and(|k| k.digest == Some(aspect))
            {
                let (owner, key) = exact_address(schema, draft, entity)?;
                bucket::retain(&mut holders, entity.table(), owner, &key, |other| {
                    exact_address(schema, draft, other)
                })?;
            }
            // Every holder counts: a preview's unobserved holder never
            // hides an observed one behind it.
            let told = match observes {
                _ if holders.is_empty() => false,
                None => true,
                Some(observes) => {
                    observes(entity, Observation::Field(aspect, Some(draft)))? && {
                        let mut seen = false;
                        for holder in holders {
                            if observes(holder, Observation::Field(aspect, Some(draft)))? {
                                seen = true;
                                break;
                            }
                        }
                        seen
                    }
                }
            };
            if told {
                return Err(Error::Law {
                    law: GraphBreach::Uniqueness,
                    entity,
                });
            }
            draft.put(
                key.with_item(entity),
                UniqueClaimRow { scope, value }.cell(),
            )?;
        }
    }
    Ok(())
}

/// One entity's fields on one aspect, at one placement: a claim to release
/// or to take.
pub(crate) type Held = (EntityId, DirectoryRow, SchemaAspectId, Option<StoredCell>);

/// Releases every claim of `released`, then takes every claim of `taken`,
/// so values swapped between entities, within or across partitions, never
/// collide; a value another entity still claims refuses, in a preview only
/// where its reader `observes` the key on the claimant and on any holder.
pub(crate) fn move_claims(
    schema: &Schema,
    draft: &mut Draft,
    (released, taken): (&[Held], &[Held]),
    observes: Option<&Observes>,
) -> Result<(), Error> {
    for (entity, placement, aspect, before) in released {
        let fields = (before.as_ref(), None);
        claim(
            schema,
            draft,
            (*entity, *placement, *aspect),
            fields,
            observes,
        )?;
    }
    for (entity, placement, aspect, after) in taken {
        let fields = (None, after.as_ref());
        claim(
            schema,
            draft,
            (*entity, *placement, *aspect),
            fields,
            observes,
        )?;
    }
    Ok(())
}

/// Rebuilds every unique claim of the branch from its rows: drops every
/// claim row, then takes one for each unique field of every placed entity
/// in `entities`, so a key rolled out over rows the branch never touched
/// refuses two of them sharing a value, and claims each for the rows
/// written after. A claim of a key the program no longer declares goes
/// with the rest. Every row read is recorded, so the writer fence
/// re-proves it.
pub(crate) fn reclaim_all(
    schema: &Schema,
    draft: &mut Draft,
    entities: &[EntityId],
) -> Result<(), Error> {
    let claims = RowKey::cluster_range(Scope::Branch, SystemCluster::Unique.id());
    let mut held = Vec::new();
    draft.scan(&claims, |key, _| held.push(*key))?;
    for key in held {
        draft.delete(key)?;
    }
    let keyed: BTreeSet<SchemaAspectId> = schema.unique().iter().map(|decl| decl.aspect).collect();
    let mut taken: Vec<Held> = Vec::new();
    for entity in entities.iter().copied() {
        let Some(placement) = locate(draft, entity)? else {
            continue;
        };
        for aspect in &keyed {
            let key = RowKey::new(Scope::Branch, placement.cluster, entity, *aspect);
            if let Some(fields) = draft.get(&key)? {
                taken.push((entity, placement, *aspect, Some(fields)));
            }
        }
    }
    move_claims(schema, draft, (&[], &taken), None)
}

/// Moves the unique claims of every entity a merge wrote from the rows as
/// committed (the target head) to the merged rows in `draft`.
///
/// An entity whose placement the merge changed (moved, created or deleted)
/// releases the claims of all its rows on the head under its old placement
/// and takes one for each of its merged rows under its new placement.
/// Otherwise only the aspects the merge changed move: a row it wrote only
/// for the merge clock held its claim on the head and keeps it, so a value
/// it holds refuses the row that would take it, and the refusal never
/// names the holder.
///
/// Every release comes before every claim ([`move_claims`]). Every row
/// read is recorded, so the writer fence re-proves it.
pub fn reclaim_merged(
    schema: &Schema,
    draft: &mut Draft,
    writes: &[(RowKey, Option<StoredCell>)],
    observes: Option<&Observes>,
) -> Result<(), Error> {
    let mut written: BTreeMap<EntityId, BTreeSet<RowKey>> = BTreeMap::new();
    for (key, _) in writes {
        if key.scope() != Scope::Branch {
            continue;
        }
        if key.cluster() == SystemCluster::Directory.id() {
            written.entry(key.entity()).or_default();
        } else if key.cluster() < RESERVED_CLUSTERS && key.aspect() != PRESENCE {
            written.entry(key.entity()).or_default().insert(*key);
        }
    }
    let (mut released, mut taken): (Vec<Held>, Vec<Held>) = (Vec::new(), Vec::new());
    for (entity, keys) in written {
        let old = draft
            .get_committed(&directory_key(entity))?
            .map(|found| DirectoryRow::decode(&found))
            .transpose()?;
        let new = locate(draft, entity)?;
        if old == new {
            let Some(placement) = old else { continue };
            for key in keys {
                let (before, after) = (draft.get_committed(&key)?, draft.get(&key)?);
                if before != after {
                    released.push((entity, placement, key.aspect(), before));
                    taken.push((entity, placement, key.aspect(), after));
                }
            }
            continue;
        }
        super::noncanonical::sync_noncanonical(schema, draft, entity, old, new)?;
        if let Some(placement) = old {
            let rows = RowKey::entity_range(Scope::Branch, placement.cluster, entity);
            draft.scan_committed(&rows, |key, fields| {
                if key.aspect() != PRESENCE {
                    released.push((entity, placement, key.aspect(), Some(fields.clone())));
                }
            })?;
        }
        if let Some(placement) = new {
            let rows = RowKey::entity_range(Scope::Branch, placement.cluster, entity);
            draft.scan(&rows, |key, fields| {
                if key.aspect() != PRESENCE {
                    taken.push((entity, placement, key.aspect(), Some(fields.clone())));
                }
            })?;
        }
    }
    move_claims(schema, draft, (&released, &taken), observes)?;
    super::rules::move_isolated_refs(schema, draft, (&released, &taken))
}

/// A private projected aspect, never a second table of addresses.
pub(crate) fn address_value(
    schema: &Schema,
    owner: EntityId,
    table: TableId,
    key: &InlineBytes,
) -> Result<(SchemaAspectId, Value), Error> {
    let decl = schema
        .address(table)
        .ok_or(Error::Schema("not an owner-keyed output"))?;
    let fp = decl.fingerprint;
    let digest = Derivation::new(Domain::UniqueClaim)
        .framed(b"emitted-key-v1")
        .fixed(&owner.to_le_bytes())
        .fixed(&table.get().to_le_bytes())
        .framed(fp.namespace().as_bytes())
        .fixed(&fp.version().to_le_bytes())
        .u64(fp.schema_digest())
        .framed(key.as_bytes())
        .finish();
    Ok((
        decl.digest.ok_or(Error::Schema("missing address aspect"))?,
        Value::Bytes(InlineBytes::try_new(digest.to_vec())?),
    ))
}

fn exact_address(
    schema: &Schema,
    draft: &mut Draft,
    holder: EntityId,
) -> Result<(EntityId, InlineBytes), Error> {
    use crate::rows::{ownership, source_record, targets, EmissionSource, OwnershipRow};
    let invalid = Error::Corrupt("incomplete emitted key claim");
    let table = holder.table();
    let via = schema
        .classes()
        .child(table)
        .ok_or_else(|| invalid.clone())?
        .via;
    let owners = targets(draft, holder, via)?;
    let [owner] = owners.as_slice() else {
        return Err(invalid);
    };
    let output = schema.emitter(table).ok_or_else(|| invalid.clone())?;
    let source = draft
        .get(&source_record(holder))?
        .ok_or_else(|| invalid.clone())?;
    let subject = EmissionSource::decode(&source)?.subject;
    let slot = draft
        .get(&ownership(subject, output).with_item(holder))?
        .ok_or(invalid)?;
    Ok((*owner, OwnershipRow::decode(&slot)?.key))
}

/// The range read fences a miss as well as a hit. Never identify a row
/// from a digest alone, even if only one candidate occupies its bucket.
pub(crate) fn address_holder(
    schema: &Schema,
    draft: &mut Draft,
    placement: DirectoryRow,
    owner: EntityId,
    table: TableId,
    key: &InlineBytes,
) -> Result<Option<EntityId>, Error> {
    let (aspect, value) = address_value(schema, owner, table, key)?;
    let (rule, decl) = schema
        .unique()
        .iter()
        .enumerate()
        .find(|(_, d)| d.aspect == aspect)
        .ok_or(Error::Schema("missing emitted unique constraint"))?;
    let scope = claim_scope(decl, placement);
    let bucket = claim_key(rule, decl, scope, &value)?;
    let mut candidates = Vec::new();
    draft.scan_while(&bucket.items_range(), false, |claim, cell| {
        let held = UniqueClaimRow::decode(cell).ok_or(Error::Corrupt("invalid emitted claim"))?;
        if held
            == (UniqueClaimRow {
                scope,
                value: &value,
            })
        {
            candidates.push(claim.item());
        }
        Ok(true)
    })?;
    bucket::retain(&mut candidates, table, owner, key, |holder| {
        exact_address(schema, draft, holder)
    })?;
    if candidates.len() > 1 {
        return Err(Error::Corrupt("duplicate emitted holder"));
    }
    Ok(candidates.pop())
}
