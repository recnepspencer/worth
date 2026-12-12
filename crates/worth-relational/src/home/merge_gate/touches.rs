//! The placements a branch movement touches. Source reads and approvals
//! cover all of them. Target writes retain each endpoint's role, even
//! when the same row is also edited or linked by a different relation.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{Ability, Rights, RowRef};

use crate::commit::Destination;
use crate::naming::{is_lineage_row, NameHolder, Record};
use crate::rows::{ClusterSpec, Draft, Edge, RowKey, RowSpace};
use crate::schema::Schema;
use crate::Error;

pub(in crate::home) fn touched_rows<const N: usize>(
    schema: &Schema,
    keys: &BTreeSet<RowKey>,
    sides: [&RowSpace; N],
) -> Result<Vec<RowRef>, Error> {
    let mut rows = BTreeSet::new();
    visit(schema, keys, (sides, None), |row, _, _| {
        rows.insert(row);
    })?;
    Ok(rows.into_iter().collect())
}

#[derive(Default)]
pub(in crate::home) struct Writes {
    pub(in crate::home) required: BTreeMap<RowRef, Rights>,
}

impl Writes {
    pub(in crate::home) fn merging(
        schema: &Schema,
        keys: &BTreeSet<RowKey>,
        sides: [&RowSpace; 2],
        candidate: Option<&Draft>,
    ) -> Result<Self, Error> {
        let mut writes = Self::default();
        writes.include(schema, keys, sides, candidate)?;
        // Source admission alone does not disclose the target balance.
        for (row, rights) in &mut writes.required {
            if schema.protects_group(row.entity().table()) {
                *rights = rights.with(Ability::Read);
            }
        }
        Ok(writes)
    }

    pub(in crate::home) fn include(
        &mut self,
        schema: &Schema,
        keys: &BTreeSet<RowKey>,
        sides: [&RowSpace; 2],
        candidate: Option<&Draft>,
    ) -> Result<(), Error> {
        visit(schema, keys, (sides, candidate), |row, target, holder| {
            let ability = target.and_then(|kind| schema.relation(kind).ok()?.target_ability);
            let needed = self.required.entry(row).or_insert(Rights::NONE);
            *needed = needed.with(ability.unwrap_or(Ability::Write));
            if holder || ability.is_some() {
                *needed = needed.with(Ability::Read);
            }
        })
    }

    pub(super) fn touched(&self) -> Vec<RowRef> {
        self.required.keys().copied().collect()
    }
}

/// Visit each placement with its relation kind when it is the target,
/// including last known placements of retired names. Each half alone
/// identifies both endpoints, in opposite key order.
fn visit<const N: usize>(
    schema: &Schema,
    keys: &BTreeSet<RowKey>,
    (sides, candidate): ([&RowSpace; N], Option<&Draft>),
    mut touch: impl FnMut(RowRef, Option<u32>, bool),
) -> Result<(), Error> {
    for key in keys {
        // A resolved merge may keep the endpoint or transfer the name.
        // Exempt only cleanup shared by the source and the actual landing.
        if let [before, after] = sides.as_slice()
            && let Some(edge) = Destination::Snapshot(after).detached(schema, before, key)?
            && match candidate {
                Some(rows) => {
                    Destination::Candidate(rows).detached(schema, before, key)? == Some(edge)
                }
                None => true,
            }
        {
            continue;
        }
        if is_lineage_row(key) {
            for side in sides {
                if let Some(row) = side.get(key)? {
                    let record = Record::decode(row.cell())?;
                    for (position, row) in record.holder_rows().enumerate() {
                        let target = match record.state.holder() {
                            NameHolder::Relation(edge) => {
                                (position == 1).then_some(edge.relation())
                            }
                            NameHolder::Entity(_) | NameHolder::Group => None,
                        };
                        touch(row, target, true);
                    }
                }
            }
            continue;
        }
        let endpoints = ClusterSpec::of(key)?.endpoints.of(key);
        // A self-link still needs both roles, so use key order, not ID equality.
        let incoming = key.cluster() == crate::rows::SystemCluster::RelationIn.id();
        let target_position = if incoming { 0 } else { 1 };
        for (position, entity) in endpoints.into_iter().flatten().enumerate() {
            let target = if position == target_position {
                Edge::from_row_or_name(key).map(|edge| edge.kind)
            } else {
                None
            };
            for side in sides {
                if let Some(at) = side.placement(entity)? {
                    touch(RowRef::new(entity, at.scope), target, false);
                }
            }
        }
    }
    Ok(())
}
