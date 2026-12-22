//! Direct footprint keys and disclosed changes for resident and durable reuse.
use super::{MemoDisclosure, Reading, DIFF_LIMIT};
use crate::disclose::Pinned;
use crate::home::{DisclosureFingerprint, Fenced};
use crate::memo::{Cell, Versions};
use crate::{Error, Unknown};
use std::collections::BTreeSet;
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};
use worth_query_decl::{FieldId, ProducerDecl, Reproducibility};
use worth_relational::WalkDirection;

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
    let key = if reading.dynamic { key.u64(6) } else { key };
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

/// `from` as this disclosure's reader saw it, or `None` once another
/// posture would disclose it: a revocation at reopen could hide a
/// previously visible deletion. An unpublished head is compared with the
/// history it settles over, not with what the home published since.
pub(super) fn previous(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: worth_id::CommitId,
) -> Result<Option<Fenced>, Error> {
    let opened = if pinned.is_attempt() {
        let settled = disclosure.view.settled_over(from).map_err(Error::from);
        Unknown::Commit
            .absent(settled)?
            .map(|view| {
                let posture = view.posture()?.into();
                Ok::<_, Error>(Fenced { posture, view })
            })
            .transpose()?
    } else {
        pinned
            .core
            .try_open_view(pinned.branch(), pinned.reader, Some(from))?
    };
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
        && !projected_changes(&disclosure.view, kind, watch.as_ref(), &mut changed)?
    {
        return Ok(None);
    }
    Ok(Some(changed))
}

/// A visible neighbor supplies projected fields to the opposite endpoint.
/// Removed edges already moved both owners in the adjacency diff.
fn projected_changes(
    view: &worth_relational::ReadView,
    kind: u32,
    fields: Option<&worth_relational::WatchFootprint>,
    changed: &mut BTreeSet<crate::memo::Cell>,
) -> Result<bool, Error> {
    let rows: BTreeSet<_> = changed
        .iter()
        .filter_map(|cell| match cell {
            Cell::Field(row, aspect) => fields
                .is_none_or(|set| set.watches(row.table(), *aspect))
                .then_some(*row),
            Cell::Adjacency(_) | Cell::Incident(_, _) => None,
        })
        .collect();
    let mut remaining = super::DIFF_LIMIT.saturating_sub(changed.len());
    let relation = view.schema().relation(kind)?;
    for (table, direction) in [
        (relation.from(), WalkDirection::Out),
        (relation.to(), WalkDirection::In),
    ] {
        let sources: Vec<_> = rows
            .iter()
            .copied()
            .filter(|id| id.table() == table)
            .collect();
        if !sources.is_empty() {
            let (pairs, truncated) = view.adjacent_many((kind, direction), &sources, remaining)?;
            if truncated {
                return Ok(false);
            }
            remaining -= pairs.len();
            changed.extend(
                pairs
                    .into_iter()
                    .map(|(_, owner)| Cell::Incident(kind, owner)),
            );
        }
    }
    Ok(true)
}
