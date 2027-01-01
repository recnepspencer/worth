//! A merge landing discloses each side through its own branch facts
//! and directory. Insertions and departures follow the visible difference
//! between the target and proposed head. Edges require both ends, and the
//! row an identified edge follows, to be visible on the side that holds
//! the edge.

use std::collections::BTreeSet;
use std::ops::ControlFlow;

use worth_authz::{Ability, DisclosedField, DisclosedRow, Disclosure, RowRef};
use worth_id::{EntityId, SchemaAspectId};

use super::class_owner::{disclosed_owner, ClassOwner};
use super::diff::changed_aspects;
use super::ReadView;
use crate::rows::{named, RowKey, RowSpace, SystemCluster};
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

/// The class owner of one entity a merge would change, on the target
/// before and after; `None` on a side where the entity is absent or hidden.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LandedOwner {
    pub entity: EntityId,
    pub before: Option<ClassOwner>,
    pub after: Option<ClassOwner>,
}

/// Everything a merge would land, as one audience would observe it.
// v2-guard: plain-data
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Landing {
    /// In key order: by entity, then aspect.
    pub rows: Vec<LandedRow>,
    /// In key order: by source end, relation, then target end.
    pub edges: Vec<LandedEdge>,
    /// One per entity of `rows`, in entity order.
    pub owners: Vec<LandedOwner>,
}

impl LandedRow {
    /// Only comparable fields prove a mutation. In particular, gaining
    /// or losing Reveal through a merged edge changes the projection.
    fn differs_from(
        &self,
        view: &ReadView,
        (prior, rows, before): (Option<&DisclosedRow>, &RowSpace, &Disclosure<'_>),
        after: (&RowSpace, &Disclosure<'_>),
        secrets_only: bool,
    ) -> Result<bool, Error> {
        use DisclosedField::{Revealable, Value};
        let (shown, missing) = match (prior, self.after.as_ref()) {
            (Some(a), Some(b)) => {
                // An optional slot can be visibly empty (a clear).
                // Compare by position, including an unmatched last field.
                let width = a.fields().len().max(b.fields().len());
                return Ok((0..width).any(|i| match (a.field(i), b.field(i)) {
                    (Some(Revealable(x)), Some(Revealable(y))) => x != y,
                    (Some(Revealable(_)), None) | (None, Some(Revealable(_))) => true,
                    (Some(Value(x)), Some(Value(y))) => !secrets_only && x != y,
                    (Some(Value(_)), None) | (None, Some(Value(_))) => !secrets_only,
                    _ => false,
                }));
            }
            (None, Some(row)) => (row, (rows, before)),
            (Some(row), None) => (row, after),
            (None, None) => return Ok(false),
        };
        // Missing only proves insertion or removal if the other side
        // would have disclosed the field at its own placement.
        if secrets_only && !shown.fields().iter().any(|f| matches!(f, Revealable(_))) {
            return Ok(false);
        }
        view.observes_aspect(missing, self.entity, self.aspect, secrets_only)
    }
}

impl ReadView {
    /// Disclose the logical difference to the proposed target, then
    /// look up each changed field through the source branch's own view.
    pub fn landing_onto(
        &self,
        merged: &RowSpace,
        source: &ReadView,
        keys: BTreeSet<RowKey>,
    ) -> Result<Landing, Error> {
        let production = source.root.reference(source.branch)?.is_live();
        let sides = (self.rows(), merged);
        let judged =
            super::witnessed::with_settled(&self.schema, keys.clone(), [sides.0, sides.1])?;
        let mut aspects = BTreeSet::new();
        for key in judged {
            changed_aspects(
                sides,
                key,
                |key| !self.schema.produces(key.aspect()),
                &mut aspects,
            )?;
        }
        let mut landing = Landing::default();
        let mut aspects = aspects.into_iter();
        self.disclose(|before| {
            self.disclose_over(merged, |after| {
                landing.edges = landed_edges(sides, (before, after), &keys)?;
                source.disclose(|from| {
                    self.visit_diffs((before, after), sides, &mut aspects, &mut |diff| {
                        let (entity, aspect) = (diff.entity, diff.aspect);
                        let row = LandedRow {
                            entity,
                            aspect,
                            before: diff.before,
                            source: source.observed_aspect(source.rows(), from, entity, aspect)?,
                            after: diff.after,
                        };
                        // MAIN may supply a protected value unchanged. A
                        // disclosed refusal also needs visible evidence
                        // that the proposed row differs from that source.
                        let target = (row.before.as_ref(), self.rows(), before);
                        let origin = (row.source.as_ref(), source.rows(), from);
                        let proposed = (merged, after);
                        if row.differs_from(self, target, proposed, true)?
                            && (!production || row.differs_from(source, origin, proposed, false)?)
                        {
                            return Err(Error::EffectPosture {
                                branch: self.branch,
                            });
                        }
                        landing.rows.push(row);
                        Ok(ControlFlow::Continue(()))
                    })
                    .map(drop)
                })?;
                landing.owners = self.landed_owners(&landing.rows, sides, (before, after))?;
                Ok(())
            })
        })?;
        Ok(landing)
    }
}

impl ReadView {
    /// Each landed entity's class owner, resolved under the same two
    /// disclosures the landing's rows were.
    fn landed_owners(
        &self,
        rows: &[LandedRow],
        (old, new): (&RowSpace, &RowSpace),
        (before, after): (&Disclosure<'_>, &Disclosure<'_>),
    ) -> Result<Vec<LandedOwner>, Error> {
        let entities: BTreeSet<EntityId> = rows.iter().map(|row| row.entity).collect();
        (entities.into_iter())
            .map(|entity| {
                Ok(LandedOwner {
                    entity,
                    before: disclosed_owner(&self.schema, old, before, entity)?,
                    after: disclosed_owner(&self.schema, new, after, entity)?,
                })
            })
            .collect()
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
        let (rows, disclosure, half) = if added {
            (new, after, now)
        } else {
            (old, before, was)
        };
        let followed = half.as_ref().and_then(|half| named(half.cell()));
        let reads = |entity| -> Result<bool, Error> {
            let Some(at) = rows.placement(entity)? else {
                return Ok(false);
            };
            Ok(disclosure
                .rights(RowRef::new(entity, at.scope))?
                .contains(Ability::Read))
        };
        let (from, to) = (key.entity(), key.item());
        if reads(from)? && reads(to)? && followed.map_or(Ok(true), reads)? {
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
