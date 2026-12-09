//! The integrity of a branch: the native graph laws, unique keys, exclusive
//! groups, single-row invariants, the owned cascade and cross-branch
//! reference counts. Checks run against the candidate at the end of every
//! batch stage and read through the draft, so the writer fence re-proves
//! every fact they relied on.

mod authority;
mod branch_plane;
mod cascade;
mod graph;
mod laws;
mod membership;
mod references;
mod rules;
mod unique;

use std::collections::BTreeSet;

pub(crate) use authority::{
    grant_cell, grant_key, membership_key, principal_cell, principal_key, Facts,
};
pub use branch_plane::ForkGrantCeiling;
pub(crate) use branch_plane::{
    drop_plane, fork_plane, protection_cell, protection_key, protection_of,
};
pub(crate) use cascade::deletion_set;
pub(crate) use graph::{
    all_edges, aspect_key, directory_key, in_range, locate, out_range, presence_key, require,
    targets, Edge, Placement, RECORD_REFERENCE,
};
pub(crate) use membership::MembershipClosure;
pub(crate) use references::check_unreferenced;
pub(crate) use rules::check_shape;
pub(crate) use unique::{reclaim, reclaim_merged};

use crate::rows::{Draft, RowChange, Scope, RESERVED_CLUSTERS};
use crate::schema::Schema;
use crate::Error;

/// Checks every law the stage's `changes` can affect.
pub(crate) fn check_stage(
    schema: &Schema,
    draft: &mut Draft,
    changes: &[RowChange],
) -> Result<(), Error> {
    let mut entities = BTreeSet::new();
    let mut added = Vec::new();
    let mut removed = Vec::new();
    for change in changes {
        if let Some(edge) = Edge::from_out_row(&change.key) {
            if edge.kind == RECORD_REFERENCE {
                continue;
            }
            match (&change.before, &change.after) {
                (None, Some(_)) => added.push(edge),
                (Some(_), None) => removed.push(edge),
                _ => {}
            }
            entities.insert(edge.to);
        } else if change.key.scope() == Scope::Branch && change.key.cluster() < RESERVED_CLUSTERS {
            entities.insert(change.key.entity());
        }
    }
    for edge in added {
        laws::check_added_edge(schema, draft, edge)?;
    }
    for edge in removed {
        laws::check_removed_edge(schema, draft, edge)?;
    }
    for entity in entities {
        if let Some(placement) = locate(draft, entity)? {
            rules::check_entity(schema, draft, entity, placement)?;
            laws::check_reachability(schema, draft, entity)?;
        }
    }
    Ok(())
}
