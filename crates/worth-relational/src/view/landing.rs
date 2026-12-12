//! A merge landing discloses each side through its own branch facts
//! and directory. Insertions and departures follow the visible difference
//! between the target and proposed head. Edges require both ends to be
//! visible on the side that holds the edge.

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use worth_authz::{Ability, DisclosedField, DisclosedRow, Disclosure, RowRef};
use worth_id::{EntityId, SchemaAspectId};

use super::history::changed_aspects;
use super::ReadView;
use crate::rows::{RowKey, RowSpace, SystemCluster};
use crate::Error;

/// One aspect row a merge would change on its target, as the audience
/// would observe it once landed. Each value is `None` where the row is
/// absent or hidden.
// v2-guard: plain-data
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LandedRow {
    pub entity: EntityId,
    pub aspect: SchemaAspectId,
    /// The row on the target before the merge.
    pub before: Option<DisclosedRow>,
    /// The row at the source head.
    pub source: Option<DisclosedRow>,
    /// The row the merge would leave on the target.
    pub after: Option<DisclosedRow>,
}

/// One relation edge a merge would add to, or remove from, its target.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LandedEdge {
    pub from: EntityId,
    /// The relation's aspect.
    pub relation: SchemaAspectId,
    pub to: EntityId,
    /// Added when `true`, removed when `false`.
    pub added: bool,
}

/// Everything a merge would land, as one audience would observe it.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Landing {
    /// In key order: by entity, then aspect.
    pub rows: Vec<LandedRow>,
    /// In key order: by source end, relation, then target end.
    pub edges: Vec<LandedEdge>,
}

impl Landing {
    /// Compare only secrets the reviewer can see. An unrelated visible
    /// field changing on the same row grants no access to sealed values.
    pub(crate) fn changes_secrets(&self, production: bool) -> bool {
        fn secrets(row: &Option<DisclosedRow>) -> impl Iterator<Item = (usize, &DisclosedField)> {
            row.iter()
                .flat_map(DisclosedRow::fields)
                .enumerate()
                .filter(|(_, field)| matches!(field, DisclosedField::Revealable(_)))
        }
        self.rows.iter().any(|row| {
            if secrets(&row.before).eq(secrets(&row.after)) {
                return false;
            }
            // Different rights on MAIN and the target can give the same
            // stored row different projections. Only a difference between
            // mutually visible values proves a departure from MAIN.
            if !production {
                return true;
            }
            let (Some(source), Some(after)) = (&row.source, &row.after) else {
                return false;
            };
            source.fields().iter().zip(after.fields()).any(|(a, b)| {
                use DisclosedField::{Revealable, Value};
                matches!(
                    (a, b),
                    (Value(_), Value(_)) | (Revealable(_), Revealable(_))
                ) && a != b
            })
        })
    }
}

impl ReadView {
    /// Disclose the logical difference to the proposed target, then
    /// look up each changed field through the source branch's own view.
    pub(crate) fn landing_onto(
        &self,
        merged: &RowSpace,
        source: &ReadView,
        keys: BTreeSet<RowKey>,
    ) -> Result<Landing, Error> {
        let sides = (self.rows(), merged);
        let aspects = changed_aspects(sides, keys.iter().copied(), |key| {
            !self
                .schema
                .derived()
                .iter()
                .any(|decl| decl.output == key.aspect())
        })?;
        let mut landing = Landing::default();
        self.disclose(|before| {
            self.disclose_over(merged, |after| {
                landing.edges = landed_edges(sides, (before, after), &keys)?;
                source.disclose(|from| {
                    self.visit_diffs((before, after), sides, aspects, &mut |diff| {
                        let (entity, aspect) = (diff.entity, diff.aspect);
                        landing.rows.push(LandedRow {
                            entity,
                            aspect,
                            before: diff.before,
                            source: source.observed_aspect(source.rows(), from, entity, aspect)?,
                            after: diff.after,
                        });
                        Ok(ControlFlow::Continue(()))
                    })
                    .map(drop)
                })
            })
        })?;
        Ok(landing)
    }
}

fn landed_edges(
    (old, new): (&RowSpace, &RowSpace),
    (before, after): (&Disclosure<'_>, &Disclosure<'_>),
    keys: &BTreeSet<RowKey>,
) -> Result<Vec<LandedEdge>, Error> {
    let mut edges = Vec::new();
    for key in keys
        .iter()
        .filter(|key| key.cluster() == SystemCluster::RelationOut.id())
    {
        let (was, now) = (old.get(key)?, new.get(key)?);
        if was.as_ref().map(|row| row.cell()) == now.as_ref().map(|row| row.cell()) {
            continue;
        }
        let added = now.is_some();
        let (rows, disclosure) = if added { (new, after) } else { (old, before) };
        let reads = |entity| -> Result<bool, Error> {
            let Some(at) = rows.placement(entity)? else {
                return Ok(false);
            };
            Ok(disclosure
                .rights(RowRef::new(entity, at.scope))?
                .contains(Ability::Read))
        };
        let (from, to) = (key.entity(), key.item());
        if reads(from)? && reads(to)? {
            edges.push(LandedEdge {
                from,
                relation: key.aspect(),
                to,
                added,
            });
        }
    }
    Ok(edges)
}
