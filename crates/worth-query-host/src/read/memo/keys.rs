//! Direct footprint keys and disclosed changes for resident and durable reuse.
use super::{MemoDisclosure, Reading};
use crate::disclose::Pinned;
use crate::home::{DisclosureFingerprint, Fenced};
use crate::{Error, Unknown};
use std::collections::BTreeSet;
use worth_id::{Derivation, Domain, EntityId, SchemaAspectId, TableId};
use worth_query_decl::{Evaluation, ProducerDecl, Reproducibility};

pub(super) fn fresh_producer(decl: ProducerDecl) -> Result<ProducerDecl, Error> {
    if decl.evaluation() != Evaluation::Fresh {
        return Err(Error::unsupported(
            decl.name(),
            "only a fresh producer reaches the tier-two memo",
        ));
    }
    Ok(decl)
}

pub(super) fn recipe(
    decl: ProducerDecl,
    reading: &Reading<'_>,
    posture: DisclosureFingerprint,
) -> Derivation {
    inputs(decl, reading).fixed(&posture.bytes())
}

pub(super) fn durable(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
    posture: DisclosureFingerprint,
    epoch: worth_id::CommitId,
) -> Result<[u8; 32], Error> {
    let program = &pinned.core.program;
    let recipe = recipe(decl, reading, posture)
        .framed(program.name().as_bytes())
        .u64(u64::from(program.version()));
    // Empty footprints can consist entirely of disclosed name lookups.
    // Their restored observations decide whether the epoch matters.
    let recipe = if reading.rows == Some(&[]) {
        recipe
    } else {
        recipe.fixed(&epoch.to_bytes())
    };
    Ok(footprint(pinned, decl, reading, recipe)?.finish())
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

/// Bind the declared footprint. Zero stamp fields preserve durable slot identities.
pub(super) fn footprint(
    pinned: &Pinned,
    decl: ProducerDecl,
    reading: &Reading<'_>,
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
        pinned.core.lowered.relation(name)?;
        rows.iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .fold(key.u64(4).framed(name.as_bytes()), |key, owner| {
                key.fixed(&owner.to_le_bytes()).fixed(&[0; 32])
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
                            key.u64(u64::from(aspect.get())).fixed(&[0; 32])
                        })
                })
            }
            None => (fields.into_iter()).fold(key.u64(3), |key, (_, aspect)| {
                key.u64(u64::from(aspect.get())).fixed(&[0; 32])
            }),
        });
    }
    Ok(match reading.rows {
        Some(rows) => {
            let rows: BTreeSet<EntityId> = rows.iter().copied().collect();
            let key = key.u64(1);
            (rows.into_iter()).fold(key, |key, row| {
                key.fixed(&row.to_le_bytes()).fixed(&[0; 32])
            })
        }
        None => {
            let mut key = key.u64(0);
            let declared = decl.whole_rows();
            for relation in pinned.core.program.relations() {
                if declared.contains(&relation.name()) {
                    let kind = relation.kind().get();
                    key = key.u64(u64::from(kind)).fixed(&[0; 32]);
                }
            }
            let tables: BTreeSet<_> = (declared.iter())
                .filter_map(|name| pinned.core.program.entity(name))
                .map(|entity| entity.table())
                .collect();
            (tables.into_iter()).fold(key, |key, table| {
                key.u64(u64::from(table.get())).fixed(&[0; 32])
            })
        }
    })
}

/// The table and aspect of field `index` of entity `row`.
pub(super) fn field_aspect(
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

impl super::Call<'_> {
    pub(super) fn enter(
        &mut self,
        pinned: &Pinned,
        decl: ProducerDecl,
        reading: &Reading<'_>,
    ) -> Result<[u8; 32], Error> {
        let identity = footprint(pinned, decl, reading, inputs(decl, reading))?.finish();
        let stack = &mut self.inherited.stack;
        if stack.contains(&identity) {
            return Err(Error::CyclicProducerDependency);
        }
        let limit = pinned.core.config.engine.memo_policy().max_producer_depth();
        if stack.len() >= limit {
            return Err(Error::Exec(worth_exec::Error::WorkCeilingReached {
                ceiling: worth_id::usize_to_u64(limit),
            }));
        }
        stack.push(identity);
        Ok(identity)
    }
}
