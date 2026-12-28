//! Resolve the installed declarations while recording, never during a clean hit.
use super::predicates::Probe;
use super::{keys, Confined, Error, Pinned};
use crate::memo::stored::{producer, stamp};
use std::collections::{BTreeMap, BTreeSet};
use worth_id::{EntityId, TableId};
use worth_query_decl::{IndexProbe, ProducerDecl, WorthProjection, WorthRow};
use worth_relational::{ReadSession, RecordedRead as Read, RecordedReads};
use worth_value::{decode_admitted, encode_column, DecodeBudget, Value};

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
// Keep the unpartitioned operand in its original single-value format.
pub(super) fn spatial_operands(name: &'static str, probe: &IndexProbe) -> Result<Vec<u8>, Error> {
    let (key, area) = crate::read::pairs::spatial_selection(name, probe)?;
    Ok(match key {
        Some(key) => encode_column(&(key.clone(), area.clone()))?.into_vec(),
        None => encode_column(area)?.into_vec(),
    })
}

pub(super) fn predicate(
    pinned: &Pinned,
    session: &mut ReadSession,
    probe: Probe<'_>,
    operands: Vec<u8>,
) -> Result<(), Error> {
    let core = &pinned.core;
    match probe {
        Probe::Spatial(index, projection) => {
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
            // Pair selection depends only on membership. A probe returning
            // the rows of this same index needs their entire projection.
            let layout = core.lowered.layout(table)?;
            let projected = projection
                .cloned()
                .unwrap_or_else(|| layout.slots.iter().map(|s| s.aspect).collect());
            if session.covers_areas(index, table, &projected) {
                return Ok(());
            }
            let (partition, area) = if partition.is_some() {
                let (key, area): (Value, Value) = decode_admitted(&operands, DecodeBudget::STORED)?;
                (
                    key.ordered_key().ok_or(Error::Undeclared { name: index })?,
                    area,
                )
            } else {
                (
                    Vec::new(),
                    decode_admitted(&operands, DecodeBudget::STORED)?,
                )
            };
            let (lo, hi) =
                crate::schema::bounds(&area, axes).ok_or(Error::Undeclared { name: index })?;
            session.observe(Read::Area {
                aspect,
                partition,
                corners: (lo.map(f64::to_bits), hi.map(f64::to_bits)),
                index,
                table,
                operands,
                projected,
            });
        }
        Probe::Query(selector) => {
            let (_, layout) = core.lowered.registered_query(&core.program, selector)?;
            session.observe(Read::Query {
                selector,
                table: layout.table,
                operands,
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
        let pinned = self.snapshot.pinned()?;
        let target = pinned
            .core
            .program
            .entity(M::Of::ROW_NAME)
            .ok_or(Error::Undeclared {
                name: M::Of::ROW_NAME,
            })?
            .table();
        let layout = pinned.core.lowered.layout(target)?;
        let projected: BTreeSet<_> = M::FIELDS
            .iter()
            .map(|&i| layout.aspect_of(i))
            .collect::<Result<_, _>>()?;
        let sources = sources.collect::<BTreeSet<_>>().into_iter().collect();
        let mut evidence = self.call.evidence.borrow_mut();
        for row in targets {
            evidence.observe(
                pinned,
                Read::Row {
                    row,
                    aspects: projected.clone(),
                },
            );
        }
        evidence.observe(
            pinned,
            Read::NeighbourBatch {
                relation: pinned.core.lowered.relation(relation)?,
                sources,
                incoming,
                limit,
                target,
                projected,
            },
        );
        Ok(())
    }
}
