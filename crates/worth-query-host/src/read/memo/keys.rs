//! Direct footprint keys and disclosed changes for resident and durable reuse.
use super::{footprint, MemoDisclosure, Reading, DIFF_LIMIT};
use crate::disclose::Pinned;
use crate::home::DisclosureFingerprint;
use crate::memo::{Cell, Versions};
use crate::Error;
use std::collections::BTreeSet;
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};
use worth_query_decl::{FieldId, ProducerDecl, Reproducibility};

pub(super) type Projection = Option<(&'static str, Option<&'static [FieldId]>)>;

pub(super) fn projection(decl: ProducerDecl, reading: &Reading<'_>) -> Projection {
    reading
        .relation
        .map(|name| (name, decl.memo_footprint().map(|f| f.fields())))
}

/// The equivalence key and the disclosure under which it was computed.
pub(super) fn memo_key(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
) -> Result<([u8; 32], MemoDisclosure), Error> {
    let disclosure = MemoDisclosure::capture(pinned)?;
    let scope = projection(decl, reading);
    let audience = (
        disclosure.posture.bytes(),
        pinned.branch(),
        disclosure.view.relation_epoch(),
        scope,
    );
    // Predicate-only readings have no direct versions. Their disclosed
    // diff is limited to the predicate's projection during validation.
    let versions = if reading.rows == Some(&[]) {
        std::sync::Arc::new(Versions::fresh(pinned.commit()))
    } else {
        pinned
            .core
            .footprints
            .lock()?
            .at(audience, pinned.commit(), &mut |from| {
                changed_since(pinned, &disclosure, from, scope)
            })?
    };
    let key = recipe(decl, reading, disclosure.posture)
        .fixed(&disclosure.view.relation_epoch().to_bytes());
    Ok((
        footprint(pinned, decl, reading, &versions, key)?.finish(),
        disclosure,
    ))
}

pub(super) fn recipe(
    decl: ProducerDecl,
    reading: &Reading<'_>,
    posture: DisclosureFingerprint,
) -> Derivation {
    inputs(decl, reading).fixed(&posture.bytes())
}

pub(super) fn inputs(decl: ProducerDecl, reading: &Reading<'_>) -> Derivation {
    let output = decl.output();
    let seed = match decl.reproducibility_posture() {
        Reproducibility::Exact | Reproducibility::Observational => 0,
        Reproducibility::Seeded => reading.seed,
    };
    Derivation::new(Domain::Memo)
        .framed(decl.name().as_bytes())
        .u64(u64::from(decl.version()))
        .framed(output.namespace().as_bytes())
        .u64(u64::from(output.version()))
        .u64(output.schema_digest())
        .framed(reading.inputs)
        .u64(seed)
}

/// `key` extended with the versions of the reading's footprint: each row
/// it names, or each entity table its producer reads; under a declared
/// field footprint, only those fields of those rows or tables.
pub(super) fn footprint(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
    versions: &Versions,
    key: Derivation,
) -> Result<Derivation, Error> {
    let key = if reading.queries { key.u64(5) } else { key };
    // Owner identity matters even when no declared field belongs to
    // the owner table, and even when its incident range is empty.
    let key = if let (Some(name), Some(rows)) = (reading.relation, reading.rows) {
        let kind = pinned.core.lowered.relation(name)?;
        rows.iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .fold(key.u64(4).framed(name.as_bytes()), |key, owner| {
                key.fixed(&owner.to_le_bytes())
                    .fixed(&versions.cell(Cell::Incident(kind, owner)).to_bytes())
            })
    } else {
        key
    };
    if let Some(footprint) = decl.memo_footprint() {
        let mut fields = BTreeSet::new();
        for field in footprint.fields() {
            fields.insert(field_aspect(pinned, field.row(), field.index())?);
        }
        return Ok(match reading.rows {
            Some(rows) => {
                let rows: BTreeSet<EntityId> = rows.iter().copied().collect();
                rows.into_iter().fold(key.u64(2), |key, row| {
                    let key = key.fixed(&row.to_le_bytes());
                    fields
                        .iter()
                        .filter(|(table, _)| *table == row.table())
                        .fold(key, |key, &(_, aspect)| {
                            key.u64(u64::from(aspect.get()))
                                .fixed(&versions.cell(Cell::Field(row, aspect)).to_bytes())
                        })
                })
            }
            None => (fields.into_iter()).fold(key.u64(3), |key, (table, aspect)| {
                key.u64(u64::from(aspect.get()))
                    .fixed(&versions.field(table, aspect).to_bytes())
            }),
        });
    }
    Ok(match reading.rows {
        Some(rows) => {
            let rows: BTreeSet<EntityId> = rows.iter().copied().collect();
            let key = key.u64(1);
            (rows.into_iter()).fold(key, |key, row| {
                key.fixed(&row.to_le_bytes())
                    .fixed(&versions.row(row).to_bytes())
            })
        }
        None => {
            let mut key = key.u64(0);
            for relation in pinned.core.program.parts().relations {
                if decl.read_set().contains(&relation.name()) {
                    let kind = relation.kind().get();
                    key = key
                        .u64(u64::from(kind))
                        .fixed(&versions.cell(Cell::Adjacency(kind)).to_bytes());
                }
            }
            let tables: BTreeSet<_> = (decl.read_set().iter())
                .filter_map(|name| pinned.core.program.entity(name))
                .map(|entity| entity.table())
                .collect();
            (tables.into_iter()).fold(key, |key, table| {
                key.u64(u64::from(table.get()))
                    .fixed(&versions.table(table).to_bytes())
            })
        }
    })
}

/// The table and aspect of field `index` of entity `row`.
fn field_aspect(
    pinned: &Pinned,
    row: &'static str,
    index: usize,
) -> Result<(TableId, SchemaAspectId), Error> {
    let entity = (pinned.core.program.entity(row)).ok_or(Error::unsupported(
        row,
        "a memo footprint names fields of declared entities",
    ))?;
    let layout = pinned.core.lowered.layout(entity.table())?;
    Ok((layout.table, layout.aspect_of(index)?))
}

/// A revocation at reopen could hide a previously visible deletion.
pub(super) fn previous(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: worth_id::CommitId,
) -> Result<Option<crate::home::Fenced>, Error> {
    let opened = pinned
        .core
        .try_open_view(pinned.branch(), pinned.reader, Some(from))?;
    Ok(opened.filter(|old| old.posture == disclosure.posture))
}

/// Disclosed changes since `from`, or `None` if the prior commit cannot
/// be compared under the original posture within the diff limit.
pub(super) fn changed_since(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: worth_id::CommitId,
    scope: Projection,
) -> Result<Option<BTreeSet<Cell>>, Error> {
    let Some(reopened) = previous(pinned, disclosure, from)? else {
        return Ok(None);
    };
    let mut watch = None;
    if let Some((_, Some(fields))) = scope {
        let mut selected = worth_relational::WatchFootprint::new();
        for field in fields {
            let (table, aspect) = field_aspect(pinned, field.row(), field.index())?;
            selected = selected.with(table, aspect);
        }
        watch = Some(selected);
    }
    let mut changed = BTreeSet::new();
    let within = disclosure.view.diff_from_within(
        &reopened.view,
        watch.as_ref(),
        DIFF_LIMIT,
        &mut |diff| {
            changed.insert(Cell::Field(diff.entity, diff.aspect));
            Ok(())
        },
    )?;
    if !within {
        return Ok(None);
    }
    // Ordinary readings share table versions. Owner readings advance
    // independently so an unused relation never needs endpoint postings.
    let owner = scope
        .map(|(name, _)| pinned.core.lowered.relation(name))
        .transpose()?;
    let kinds = match owner {
        Some(kind) => BTreeSet::from([kind]),
        None => {
            let parts = pinned.core.program.parts();
            parts
                .relations
                .iter()
                .filter(|r| {
                    parts
                        .producers
                        .iter()
                        .any(|p| p.read_set().contains(&r.name()))
                })
                .map(|r| r.kind().get())
                .collect()
        }
    };
    if !kinds.is_empty()
        && !disclosure.view.changed_adjacency_from(
            &reopened.view,
            kinds,
            owner.is_some(),
            &mut |kind, a, b| {
                if owner.is_some() {
                    changed.insert(Cell::Incident(kind, a));
                    changed.insert(Cell::Incident(kind, b));
                } else {
                    changed.insert(Cell::Adjacency(kind));
                }
                changed.len() <= DIFF_LIMIT
            },
        )?
    {
        return Ok(None);
    }
    if let Some(kind) = owner
        && !footprint::projected_changes(&disclosure.view, kind, watch.as_ref(), &mut changed)?
    {
        return Ok(None);
    }
    Ok(Some(changed))
}
