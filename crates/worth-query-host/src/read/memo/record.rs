//! Resolve the installed declarations while recording, never during a clean hit.
use super::{keys, Confined, Error, MemoField, Pinned};
use crate::memo::{stored::producer, Probe};
use crate::read::settled::partitioned;
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{usize_to_u64, EntityId, TableId};
use worth_query_decl::{IndexProbe, ProducerDecl, WorthProjection, WorthRow};
use worth_relational::{ReadSession, RecipeStamp, RecordedRead as Read, RecordedReads};
use worth_value::{decode_admitted, encode_column, DecodeBudget, Value};

fn stamp(decl: ProducerDecl) -> RecipeStamp {
    let output = decl.output();
    RecipeStamp {
        name: decl.name(),
        version: decl.version().into(),
        output: (output.namespace(), output.version().into()),
        schema: output.schema_digest(),
    }
}
pub(super) fn installed(pinned: &Pinned, reads: &RecordedReads) -> bool {
    reads
        .recipes()
        .iter()
        .all(|s| producer(&pinned.core.program, s.name).map(stamp) == Some(*s))
}
pub(super) fn direct(
    session: &mut ReadSession,
    pinned: &Pinned,
    decl: ProducerDecl,
    rows: Option<&[EntityId]>,
) -> Result<(), Error> {
    session.recipe(stamp(decl));
    let program = &pinned.core.program;
    let mut tables = BTreeMap::<TableId, BTreeSet<_>>::new();
    if let Some(fields) = decl.memo_footprint() {
        for field in fields.fields() {
            let (table, aspect) = keys::field_aspect(pinned, field.row(), field.index())?;
            tables.entry(table).or_default().insert(aspect);
        }
    } else {
        for name in decl.read_set() {
            if let Some(entity) = program.entity(name) {
                tables.entry(entity.table()).or_default();
            }
        }
        if rows.is_none() {
            for r in program.parts().relations {
                if decl.read_set().contains(&r.name()) {
                    session.observe(Read::Relation {
                        relation: r.kind().get(),
                    });
                }
            }
        }
    }
    if let Some(rows) = rows {
        for &row in rows {
            let aspects = tables.get(&row.table()).cloned().unwrap_or_default();
            session.observe(Read::Row { row, aspects });
        }
    } else {
        for (table, aspects) in tables {
            session.observe(Read::Table { table, aspects });
        }
    }
    Ok(())
}
pub(super) fn lower(
    pinned: &Pinned,
    session: &mut ReadSession,
    field: &MemoField,
) -> Result<(), Error> {
    let core = &pinned.core;
    match field {
        MemoField::Resolution(name, selection) => {
            session.observe(Read::Resolution(*name, selection.clone()))
        }
        MemoField::HeldName(id) => session.observe(Read::HeldName(*id)),
        MemoField::Witness { .. } => {}
        MemoField::Reading {
            producer: name,
            rows,
            ..
        } => {
            let child = producer(&core.program, name).ok_or(Error::Undeclared { name })?;
            direct(session, pinned, child, rows.as_deref())?;
        }
        MemoField::Output(name, row) => {
            let (_, aspect) = core.lowered.produced(name)?;
            session.observe(Read::Output {
                producer: name,
                row: *row,
                aspect,
            });
        }
        MemoField::Incident {
            relation,
            owner,
            incoming,
            limit,
        } => session.observe(Read::Neighbours {
            relation: core.lowered.relation(relation)?,
            owner: *owner,
            incoming: *incoming,
            limit: *limit,
        }),
        MemoField::Batch {
            relation,
            sources,
            incoming,
            limit,
            target,
            projected,
            targets,
        } => {
            for &row in targets {
                session.observe(Read::Row {
                    row,
                    aspects: projected.clone(),
                });
            }
            session.observe(Read::NeighbourBatch {
                relation: core.lowered.relation(relation)?,
                sources: sources.clone(),
                incoming: *incoming,
                limit: *limit,
                target: *target,
                projected: projected.clone(),
            });
        }
        MemoField::Predicate(Probe::Spatial(index), operands) => {
            let lower = core.lowered.index(index)?;
            let table = lower.table;
            let crate::schema::IndexPlan::Spatial {
                aspect,
                axes,
                partition,
                ..
            } = lower.plan
            else {
                return Err(Error::Undeclared { name: index });
            };
            if core.lowered.settling(table).is_some() {
                let (key, area): (Value, Value) = decode_admitted(operands, DecodeBudget::STORED)?;
                let probe = IndexProbe::OverlapsIn(key, area);
                if let Some((by, side, key)) = partitioned(&core.lowered, index, &probe)? {
                    let partition = (usize_to_u64(side), key);
                    session.observe(Read::Coverage {
                        producer: by.producer,
                        partition: Some(encode_column(&partition)?.into_vec()),
                    });
                }
            }
            // Every area of an index projects the same columns, so once the
            // index itself is recorded its operands need no decoding.
            if session.covers_areas(index, table) {
                return Ok(());
            }
            let (partition, area) = if partition.is_some() {
                let (key, area): (Value, Value) = decode_admitted(operands, DecodeBudget::STORED)?;
                (
                    key.ordered_key().ok_or(Error::Undeclared { name: index })?,
                    area,
                )
            } else {
                (Vec::new(), decode_admitted(operands, DecodeBudget::STORED)?)
            };
            let (lo, hi) =
                crate::schema::bounds(&area, axes).ok_or(Error::Undeclared { name: index })?;
            let projected = core
                .lowered
                .layout(table)?
                .slots
                .iter()
                .map(|s| s.aspect)
                .collect();
            session.observe(Read::Area {
                aspect,
                partition,
                corners: (lo.map(f64::to_bits), hi.map(f64::to_bits)),
                index,
                table,
                operands: operands.clone(),
                projected,
            });
        }
        MemoField::Predicate(Probe::Pairs(producer), operands) => session.observe(Read::Pairs {
            producer,
            operands: operands.clone(),
        }),
        MemoField::Predicate(Probe::Query(selector), operands) => {
            let (_, layout) = core.lowered.registered_query(&core.program, selector)?;
            session.observe(Read::Query {
                selector,
                table: layout.table,
                operands: operands.clone(),
                projected: BTreeSet::new(),
            });
        }
    }
    Ok(())
}
impl<P> Confined<'_, P> {
    pub(super) fn batch_read<M: WorthProjection>(
        &self,
        relation: &'static str,
        sources: impl Iterator<Item = EntityId>,
        incoming: bool,
        limit: usize,
        targets: impl Iterator<Item = EntityId>,
    ) -> Result<(), Error> {
        let pinned = self.snapshot.pinned();
        let target = pinned
            .core
            .program
            .entity(M::Of::ROW_NAME)
            .ok_or(Error::Undeclared {
                name: M::Of::ROW_NAME,
            })?
            .table();
        let layout = pinned.core.lowered.layout(target)?;
        let projected = M::FIELDS
            .iter()
            .map(|&i| layout.aspect_of(i))
            .collect::<Result<_, _>>()?;
        let sources = sources.collect::<BTreeSet<_>>().into_iter().collect();
        self.call.evidence.borrow_mut().observe(
            self.snapshot.pinned(),
            MemoField::Batch {
                relation,
                sources,
                incoming,
                limit,
                target,
                projected,
                targets: targets.collect(),
            },
        );
        Ok(())
    }
}
