//! The integrity of a branch: the native graph laws, unique keys, exclusive
//! groups, scoped invariants, the owned cascade, referential integrity
//! and cross-branch reference counts. Checks run against the candidate at the end of every
//! batch stage and read through the draft, so the writer fence re-proves
//! every fact they relied on.

mod approvals;
mod authority;
mod authority_lanes;
mod branch_plane;
mod cascade;
mod disclosure;
mod followed;
mod gates;
mod grant_rows;
mod integrity;
mod laws;
mod membership;
mod references;
mod rules;
mod scoped;
mod unique;

use std::collections::BTreeSet;

pub(crate) use approvals::{approval_key, approvals_of};
pub(crate) use authority::{membership_key, nonce_key, principal_cell, principal_key, Facts};
pub(crate) use authority_lanes::{AuthorityLanes, Lane, Lanes, Reach};
pub use branch_plane::ForkGrantCeiling;
pub(crate) use branch_plane::{drop_plane, fork_plane, protection_key, stored_protection};
pub(crate) use cascade::deletion_set;
pub(crate) use disclosure::{check_class_grants, class_grant};
pub(crate) use gates::{gate_scope, refused_gates, require_gates};
pub(crate) use grant_rows::{grant_cell, grant_key, rights_masks, rights_of};
pub(crate) use integrity::{check_referential_integrity, stands};
pub(crate) use membership::MembershipClosure;
pub(crate) use references::check_unreferenced;
pub(crate) use rules::check_shape;
pub(crate) use unique::{reclaim, reclaim_merged};

use worth_id::EntityId;

use crate::rows::{
    locate, DirectoryRow, Draft, Edge, RowChange, Scope, SystemCluster, RECORD_REFERENCE,
    RESERVED_CLUSTERS,
};
use crate::schema::Schema;
use crate::Error;

/// Checks every law the stage's `changes` can affect.
pub(crate) fn check_stage(
    schema: &Schema,
    draft: &mut Draft,
    changes: &[RowChange],
) -> Result<(), Error> {
    let mut entities = BTreeSet::new();
    let mut rows = BTreeSet::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut departed = BTreeSet::new();
    let (mut placed, mut moved, mut linked) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for change in changes {
        if let Some(entity) = departed_scope(change)? {
            departed.insert(entity);
        }
        if let Some(entity) = placement(change) {
            placed.insert(entity);
            if change.before.is_some() {
                moved.insert(entity);
            }
        }
        if let Some(edge) = Edge::from_out_row(&change.key) {
            if edge.kind == RECORD_REFERENCE {
                continue;
            }
            match (&change.before, &change.after) {
                (None, Some(_)) => added.push(edge),
                (Some(_), None) => removed.push(edge),
                _ => {}
            }
            linked.insert(edge.from);
            entities.insert(edge.to);
        } else if change.key.scope() == Scope::Branch && change.key.cluster() < RESERVED_CLUSTERS {
            entities.insert(change.key.entity());
            rows.insert(change.key.entity());
            if let Some(cell) = &change.after {
                rules::check_isolated(schema, draft, &change.key, cell)?;
            }
        }
    }
    for edge in &added {
        laws::check_added_edge(schema, draft, *edge)?;
    }
    for edge in &removed {
        laws::check_removed_edge(schema, draft, *edge)?;
    }
    for entity in &entities {
        if let Some(placement) = locate(draft, *entity)? {
            rules::check_entity(schema, draft, *entity, placement)?;
            laws::check_reachability(schema, draft, *entity)?;
        }
    }
    rules::check_departed(schema, draft, &departed)?;
    let placed = disclosure::Placed {
        entities: &placed,
        moved: &moved,
        linked: &linked,
    };
    disclosure::check_classes(schema, draft, &placed)?;
    let edges = [added, removed].concat();
    let touched = followed::Touched {
        rows: &rows,
        edges: &edges,
    };
    scoped::check_scoped(schema, draft, &touched)
}

/// Checks what stamping a branch reconciled to the program's rule set
/// demands, as every door that stamps it does (a reconcile, a program
/// transition, a fenced merge): every law and row rule over the branch's
/// `rows`, and no grant or deny naming a co-disclosed row in `home`.
pub(crate) fn check_reconciled(
    schema: &Schema,
    rows: &mut Draft,
    home: &mut Draft,
) -> Result<(), Error> {
    check_all(schema, rows)?;
    check_class_grants(schema, home)
}

/// Checks every law and row rule over the whole branch: every entity's
/// rules and reachability, and every edge as if it were added now.
fn check_all(schema: &Schema, draft: &mut Draft) -> Result<(), Error> {
    let mut entities = Vec::new();
    let directory = crate::rows::RowKey::cluster_range(
        Scope::Branch,
        crate::rows::SystemCluster::Directory.id(),
    );
    draft.scan(&directory, |key, _| entities.push(key.entity()))?;
    let mut edges = Vec::new();
    let out = crate::rows::RowKey::cluster_range(
        Scope::Branch,
        crate::rows::SystemCluster::RelationOut.id(),
    );
    draft.scan(&out, |key, _| edges.extend(Edge::from_out_row(key)))?;
    for edge in edges
        .into_iter()
        .filter(|edge| edge.kind != RECORD_REFERENCE)
    {
        laws::check_added_edge(schema, draft, edge)?;
    }
    for entity in &entities {
        if let Some(placement) = locate(draft, *entity)? {
            rules::check_entity(schema, draft, *entity, placement)?;
            laws::check_reachability(schema, draft, *entity)?;
        }
    }
    disclosure::check_every_class(schema, draft, &entities)?;
    rules::check_every_isolated(schema, draft)?;
    scoped::check_every_scope(schema, draft)
}

/// The entity whose directory row `change` writes: one placed or moved.
fn placement(change: &RowChange) -> Option<EntityId> {
    let key = &change.key;
    let directory = key.scope() == Scope::Branch && key.cluster() == SystemCluster::Directory.id();
    (directory && change.after.is_some()).then(|| key.entity())
}

/// The entity `change` takes out of its scope, when it is a directory
/// row placed before and deleted or placed in another scope after (a
/// delete, a delete and an insert of one entity, or a merge carrying
/// either).
fn departed_scope(change: &RowChange) -> Result<Option<EntityId>, Error> {
    let key = &change.key;
    if key.scope() != Scope::Branch || key.cluster() != SystemCluster::Directory.id() {
        return Ok(None);
    }
    let Some(before) = &change.before else {
        return Ok(None);
    };
    let Some(after) = &change.after else {
        return Ok(Some(key.entity()));
    };
    let (before, after) = (
        DirectoryRow::decode(before.cell())?,
        DirectoryRow::decode(after)?,
    );
    Ok((before.scope != after.scope).then_some(key.entity()))
}
