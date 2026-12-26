//! Direct footprint keys and disclosed changes for resident and durable reuse.
use super::{MemoDisclosure, Reading, DIFF_PAGE};
use crate::disclose::Pinned;
use crate::home::Fenced;
use crate::memo::{Audience, Cell, Changes, Versions};
use crate::{Error, Unknown};
use std::collections::BTreeSet;
use std::ops::ControlFlow;
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};
use worth_query_decl::{Evaluation, FieldId, ProducerDecl, Reproducibility};
use worth_relational::WalkDirection;

/// The edges of one page of changed rows followed to their owners.
const OWNERS_NAMED: usize = 1 << 16;

pub(super) type Projection = Option<(&'static str, Option<&'static [FieldId]>)>;

pub(super) fn projection(decl: ProducerDecl, reading: &Reading<'_>) -> Projection {
    reading
        .relation
        .map(|name| (name, decl.memo_footprint().map(|f| f.fields())))
}

/// Whom the versions of `scope` under `disclosure` are followed for.
pub(super) fn audience(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    scope: Projection,
) -> Audience {
    (
        disclosure.posture.bytes(),
        pinned.branch(),
        disclosure.view.relation_epoch(),
        scope,
    )
}

pub(super) fn fresh_producer(decl: ProducerDecl) -> Result<ProducerDecl, Error> {
    if decl.evaluation() != Evaluation::Fresh {
        return Err(Error::unsupported(
            decl.name(),
            "only a fresh producer reaches the tier-two memo",
        ));
    }
    Ok(decl)
}

/// The equivalence key and the disclosure under which it was computed.
pub(super) fn memo_key(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
) -> Result<([u8; 32], MemoDisclosure), Error> {
    let disclosure = MemoDisclosure::capture(pinned)?;
    let scope = projection(decl, reading);
    // Predicate-only readings have no direct versions. Their disclosed
    // diff is limited to the predicate's projection during validation.
    let versions = if reading.rows == Some(&[]) {
        std::sync::Arc::new(Versions::fresh(pinned.commit()))
    } else {
        pinned.core.footprints.lock()?.at(
            audience(pinned, &disclosure, scope),
            pinned.commit(),
            &mut |from| changed_since(pinned, &disclosure, from, scope),
        )?
    };
    let key = recipe(decl, reading, &disclosure);
    Ok((
        footprint(pinned, decl, reading, &versions, key)?.finish(),
        disclosure,
    ))
}

pub(super) fn recipe(
    decl: ProducerDecl,
    reading: &Reading<'_>,
    disclosure: &MemoDisclosure,
) -> Derivation {
    let key = inputs(decl, reading).fixed(&disclosure.posture.bytes());
    // Empty direct footprints have no versions to partition by epoch.
    // Consulted names and incident ranges compare their disclosed answers.
    // Nested versions and predicates still require the same epoch below.
    if reading.rows == Some(&[]) {
        key
    } else {
        key.fixed(&disclosure.view.relation_epoch().to_bytes())
    }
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
    let key = if reading.nested_trace {
        key.u64(8)
    } else {
        key
    };
    let key = match reading.output {
        Some((id, field)) => key
            .u64(7)
            .fixed(&id.to_le_bytes())
            .u64(worth_id::usize_to_u64(field)),
        None => key,
    };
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
                    let first = (row.table(), SchemaAspectId::new(0));
                    (fields.range(first..))
                        .take_while(|(table, _)| *table == row.table())
                        .fold(key, |key, &(_, aspect)| {
                            key.u64(u64::from(aspect.get()))
                                .fixed(&versions.cell(Cell::Field(row, aspect)).to_bytes())
                        })
                })
            }
            None => (fields.into_iter()).fold(key.u64(3), |key, (table, aspect)| {
                key.u64(u64::from(aspect.get()))
                    .fixed(&versions.cell(Cell::Column(table, aspect)).to_bytes())
            }),
        });
    }
    Ok(match reading.rows {
        Some(rows) => {
            let rows: BTreeSet<EntityId> = rows.iter().copied().collect();
            let key = key.u64(1);
            (rows.into_iter()).fold(key, |key, row| {
                key.fixed(&row.to_le_bytes())
                    .fixed(&versions.cell(Cell::Row(row)).to_bytes())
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
                    .fixed(&versions.cell(Cell::Table(table)).to_bytes())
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
pub(super) fn previous_disclosure(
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

/// Diff-based validation needs the same epoch even for an indirect read.
/// A placement change can alter visibility without rewriting any edge.
pub(super) fn previous(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: worth_id::CommitId,
) -> Result<Option<Fenced>, Error> {
    Ok(previous_disclosure(pinned, disclosure, from)?
        .filter(|old| old.view.relation_epoch() == disclosure.view.relation_epoch()))
}

/// Disclosed changes since `from`, however many, or `None` if the prior
/// commit cannot be compared under the original posture. Each commit is
/// judged as it read while it was the head, since pins read under every
/// later head share the versions these changes advance.
pub(super) fn changed_since(
    pinned: &Pinned,
    disclosure: &MemoDisclosure,
    from: worth_id::CommitId,
    scope: Projection,
) -> Result<Option<Changes>, Error> {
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
    // Ordinary readings share table versions. Owner readings advance
    // independently so an unused relation never needs endpoint postings.
    let owner = scope
        .map(|(name, _)| pinned.core.lowered.relation(name))
        .transpose()?;
    let view = &disclosure.view;
    let mut changed = Changes::default();
    view.changed_aspect_pages(&reopened.view, watch.as_ref(), DIFF_PAGE, |page| {
        for row in &page {
            changed.field(row.entity, row.aspect);
        }
        if let Some(kind) = owner {
            let rows = (page.iter())
                .filter(|row| {
                    (watch.as_ref()).is_none_or(|w| w.watches(row.entity.table(), row.aspect))
                })
                .map(|row| row.entity)
                .collect();
            projected_changes(view, kind, &rows, &mut changed)?;
        }
        Ok::<_, Error>(ControlFlow::Continue(()))
    })?;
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
    if !kinds.is_empty() {
        view.changed_adjacency_from(&reopened.view, kinds, owner.is_some(), &mut |kind, a, b| {
            if owner.is_some() {
                changed.note(Cell::Incident(kind, a));
                changed.note(Cell::Incident(kind, b));
            } else {
                changed.note(Cell::Adjacency(kind));
            }
        })?;
    }
    Ok(Some(changed))
}

/// A visible neighbor supplies projected fields to the opposite endpoint.
/// Removed edges already moved both owners in the adjacency diff. Past
/// `OWNERS_NAMED` edges of one page's rows, every owner is told as moved.
fn projected_changes(
    view: &worth_relational::ReadView,
    kind: u32,
    rows: &BTreeSet<EntityId>,
    changed: &mut Changes,
) -> Result<(), Error> {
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
            let (pairs, truncated) =
                view.adjacent_many_then((kind, direction), &sources, OWNERS_NAMED)?;
            if truncated {
                changed.all_owners(kind);
                return Ok(());
            }
            for (_, owner) in pairs {
                changed.note(Cell::Incident(kind, owner));
            }
        }
    }
    Ok(())
}

impl super::Call {
    pub(super) fn enter(
        &mut self,
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
    ) -> Result<[u8; 32], Error> {
        let base = Versions::fresh(worth_id::CommitId::from_bytes([0; 32]));
        let identity = footprint(pinned, decl, reading, &base, inputs(decl, reading))?.finish();
        let stack = &mut self.inherited.stack;
        if stack.contains(&identity) {
            return Err(Error::CyclicProducerDependency);
        }
        if stack.len() >= super::MAX_DEPTH {
            return Err(Error::Exec(worth_exec::Error::WorkCeilingReached {
                ceiling: super::MAX_DEPTH.try_into().unwrap_or(u64::MAX),
            }));
        }
        stack.push(identity);
        Ok(identity)
    }
}
