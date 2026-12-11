//! What a merge would land on its target, as one audience would observe it
//! there once landed: each aspect row's disclosed value on the target
//! before, at the source head and merged, and each relation edge (an
//! owner's included) it adds or removes. Everything is disclosed by the
//! merged rows' own authority, one disclosure for all of it; a row whose
//! change is hidden is not listed (nor one whose fields are all withheld,
//! set or not), and an edge is listed only when the
//! audience may read both of its ends.

use std::collections::BTreeSet;

use worth_authz::{Ability, DisclosedRow, Disclosure, RowRef};
use worth_id::{EntityId, SchemaAspectId};

use super::fields::project_observed;
use super::ReadView;
use crate::rows::{
    directory_key, DirectoryRow, RowKey, RowSpace, SystemCluster, RESERVED_CLUSTERS,
};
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

impl ReadView {
    /// The landing of `merged` (rows no commit holds yet) onto this view's
    /// commit, over the rows of `keys` the merge changes, with `source` the
    /// source head's rows.
    pub(crate) fn landing_onto(
        &self,
        merged: &RowSpace,
        source: &RowSpace,
        keys: BTreeSet<RowKey>,
    ) -> Result<Landing, Error> {
        let old = self.rows();
        self.disclose_over(merged, |disclosure| {
            let mut landing = Landing::default();
            for key in keys {
                let (before, after) = (old.get(&key)?, merged.get(&key)?);
                if before.as_ref().map(|row| row.cell()) == after.as_ref().map(|row| row.cell()) {
                    continue;
                }
                if key.cluster() == SystemCluster::RelationOut.id() {
                    let (from, to) = (key.entity(), key.item());
                    let ends = (reads(disclosure, (old, merged), from)?)
                        && reads(disclosure, (old, merged), to)?;
                    if ends {
                        landing.edges.push(LandedEdge {
                            from,
                            relation: key.aspect(),
                            to,
                            added: after.is_some(),
                        });
                    }
                    continue;
                }
                if key.cluster() >= RESERVED_CLUSTERS {
                    continue;
                }
                let entity = key.entity();
                let Some(scope) = scope_of((old, merged), entity)? else {
                    continue;
                };
                let (shape, reference) = (self.shape(key.aspect())?, RowRef::new(entity, scope));
                let project = |cell: Option<&[worth_value::Value]>| match cell {
                    Some(cell) => project_observed(disclosure, reference, &shape, cell),
                    None => Ok(None),
                };
                let before = project(before.as_ref().map(|row| row.cell().as_ref()))?;
                let after = project(after.as_ref().map(|row| row.cell().as_ref()))?;
                if before == after {
                    continue;
                }
                let held = source.get(&key)?;
                landing.rows.push(LandedRow {
                    entity,
                    aspect: key.aspect(),
                    before,
                    source: project(held.as_ref().map(|row| row.cell().as_ref()))?,
                    after,
                });
            }
            Ok(landing)
        })
    }
}

/// The disclosure scope of `entity`, placed in the merged rows or else in
/// the target's.
fn scope_of(
    (old, merged): (&RowSpace, &RowSpace),
    entity: EntityId,
) -> Result<Option<worth_id::ScopeKey>, Error> {
    let placed = |rows: &RowSpace| {
        rows.get(&directory_key(entity))?
            .map(|row| DirectoryRow::decode(row.cell()))
            .transpose()
    };
    Ok(placed(merged)?.or(placed(old)?).map(|found| found.scope))
}

/// Whether the audience may read `entity` once the merge lands.
fn reads(
    disclosure: &Disclosure<'_>,
    rows: (&RowSpace, &RowSpace),
    entity: EntityId,
) -> Result<bool, Error> {
    let Some(scope) = scope_of(rows, entity)? else {
        return Ok(false);
    };
    Ok(disclosure
        .rights(RowRef::new(entity, scope))?
        .contains(Ability::Read))
}
