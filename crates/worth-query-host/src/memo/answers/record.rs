//! Resolve the installed declarations while recording, never during a clean hit.
use super::predicates::Probe;
use super::{Error, Pinned};
use std::collections::BTreeSet;
use worth_id::EntityId;
use worth_query_decl::lowering::{RawIndexProbe, WorthProjection, WorthRow};
use worth_query_runtime::{stored_producer as producer, stored_stamp as stamp};
use worth_relational::{FieldSelection, ReadSession, RecordedRead as Read, RecordedReads};
use worth_value::encode_column;

pub(super) fn installed(pinned: &Pinned, reads: &RecordedReads) -> bool {
    reads
        .recipes()
        .iter()
        .all(|s| producer(&pinned.core.program, s.name).map(stamp) == Some(*s))
}
impl super::ConfinedCore<'_> {
    pub(super) fn observe_row(&self, row: EntityId, aspects: FieldSelection) {
        self.call
            .evidence
            .borrow_mut()
            .observe(&self.snapshot.pinned, Read::Row { row, aspects });
    }

    pub(super) fn observe_fields(&self, row: EntityId, fields: &[usize]) -> Result<(), Error> {
        let layout = self.snapshot.pinned()?.core.lowered.layout(row.table())?;
        self.admit_fields(layout.name(), fields)?;
        let aspects = fields
            .iter()
            .map(|&i| layout.aspect_of(i))
            .collect::<Result<_, _>>()?;
        self.observe_row(row, FieldSelection::Fields(aspects));
        self.record(row, fields.iter().copied());
        Ok(())
    }
}

// Keep the unpartitioned operand in its original single-value format.
pub(super) fn spatial_operands(
    name: &'static str,
    probe: &RawIndexProbe,
) -> Result<Vec<u8>, Error> {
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
            let table = lower.table();
            let projected = projection.clone();
            if session.covers_areas(index, table, &projected) {
                return Ok(());
            }
            let predicate = lower.stored_spatial(index, &operands)?;
            let aspect = predicate.aspect();
            let (partition, (lo, hi)) =
                predicate
                    .into_region()
                    .ok_or(worth_query_runtime::error_from_inner(
                        worth_query_runtime::ErrorInner::Undeclared { name: index },
                    ))?;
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
        Probe::Query(selector, projected) => {
            let (_, layout) = core.lowered.registered_query(&core.program, selector)?;
            session.observe(Read::Query {
                selector,
                table: layout.table(),
                operands,
                projected: projected.clone(),
            });
        }
    }
    Ok(())
}
impl super::ConfinedCore<'_> {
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
            .ok_or(worth_query_runtime::error_from_inner(
                worth_query_runtime::ErrorInner::Undeclared {
                    name: M::Of::ROW_NAME,
                },
            ))?
            .table();
        let layout = pinned.core.lowered.layout(target)?;
        let projected: BTreeSet<_> = M::FIELDS
            .iter()
            .map(|&i| layout.aspect_of(i))
            .collect::<Result<_, _>>()?;
        let projected = FieldSelection::Fields(projected);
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
