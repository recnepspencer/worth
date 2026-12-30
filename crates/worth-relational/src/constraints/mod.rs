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
mod changes;
mod disclosure;
mod floor;
pub use floor::FloorCheck;
pub(crate) use floor::FloorEdits;
mod followed;
mod gate_reads;
pub(crate) use gate_reads::{RuleAccess, RuleIndexes, RuleRead};
mod gates;
mod genesis;
mod grant_rows;
mod integrity;
mod laws;
pub(crate) use laws::check_folded_edges;
mod links;
mod membership;
mod moved;
pub(crate) use links::check_replayed_links;
mod noncanonical;
mod references;
mod row_denies;
mod rules;
mod scoped;
mod unique;
mod withdrawal;
mod witnessed;
pub(crate) use withdrawal::{affected_holders, anchor_slot, occupant, withdrawn, Occupant};

use std::collections::BTreeSet;

pub(crate) use approvals::{action_nonce_key, approvals_at};
pub use approvals::{approval_key, program_nonce_key};
pub(crate) use authority::{author_link, membership_key, principal_cell, Resolved};
pub use authority::{nonce_key, principal_key, Facts};
pub(crate) use authority_lanes::Lanes;
pub use authority_lanes::{AuthorityLanes, GrantReach, Lane};
pub use branch_plane::ForkGrantCeiling;
pub(crate) use branch_plane::{approval_groups_key, drop_plane, stored_protection};
pub use branch_plane::{decode_approval_groups, fork_plane, protection_key};
pub(crate) use cascade::deletion_set;
pub use disclosure::{check_class_grants, class_grant};
pub(crate) use disclosure::{class_root, owner_of};
pub(crate) use gates::{enforce_gates, refused_gates, unreadable, visible_pick};
pub use gates::{gate_scope, gate_verdict, require_gates, GateDisclosure};
pub use genesis::Genesis;
pub use genesis::InitialOwner;
pub use grant_rows::grant_named;
pub(crate) use grant_rows::{check_grant_target, declare_scopes, grant_key, grants_range};
pub use grant_rows::{each_grant, grant_at, grant_cell};
pub(crate) use integrity::check_referential_integrity;
pub use integrity::stands;
pub use membership::MembershipClosure;
pub use moved::Moved;
pub(crate) use noncanonical::sync_noncanonical;
pub(crate) use references::check_unreferenced;
pub use rules::check_shape;
pub(crate) use rules::sync_isolated_refs;
pub(crate) use scoped::standing_work;
pub(crate) use unique::{address_holder, address_value, move_claims, reclaim, Held};
pub use unique::{preview_sees, reclaim_merged, Observation, Observes};

use worth_id::EntityId;

use crate::lifecycle::{Transition, TransitionLaws};
use crate::rows::{
    locate, DirectoryRow, Draft, Edge, RowChange, Scope, SystemCluster, RECORD_REFERENCE,
    RESERVED_CLUSTERS,
};
use crate::schema::{InvariantSetDigest, Schema};
use crate::Error;

/// Checks every law of `spine` the stage's `changes` can affect.
pub(crate) fn check_stage(
    schema: &Schema,
    draft: &mut Draft,
    changes: &[RowChange],
    (spine, reconciled, markers_ready): (TransitionLaws, bool, bool),
    (floors, access, work): (FloorCheck<'_>, RuleAccess<'_>, &worth_exec::Work),
    previewer: Option<&Observes>,
) -> Result<(), Error> {
    links::check_links(schema, draft, changes)?;
    let (invariants, isolation) = (
        spine.invariants.enforced(),
        spine.partition_isolation.enforced(),
    );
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
            if schema
                .classes()
                .child(change.key.entity().table())
                .and_then(|class| class.reference)
                == Some(change.key.aspect())
            {
                linked.insert(change.key.entity());
            }
            if isolation && let Some(cell) = &change.after {
                rules::check_isolated(schema, draft, &change.key, cell)?;
            }
        }
    }
    if invariants {
        for entity in &moved {
            for edge in crate::rows::incident(draft, *entity)? {
                if edge.kind != RECORD_REFERENCE {
                    laws::check_placement(schema, draft, edge)?;
                }
            }
            rows.insert(*entity);
            entities.insert(*entity);
        }
        for edge in &added {
            laws::check_added_edge(schema, draft, *edge)?;
        }
        for edge in &removed {
            laws::check_removed_edge(schema, draft, *edge)?;
        }
        for entity in &entities {
            if let Some(placement) = locate(draft, *entity)? {
                // A hidden refusal must neither block the disclosed
                // landing nor mask a later visible breach.
                if let Some(observe) = previewer
                    && !observe(
                        *entity,
                        Observation::Field(crate::rows::PRESENCE, Some(draft)),
                    )?
                {
                    continue;
                }
                rules::check_entity(schema, draft, *entity, placement)?;
                laws::check_reachability(schema, draft, *entity)?;
            }
        }
    }
    if isolation {
        rules::check_departed(schema, draft, &departed, reconciled)?;
    }
    if spine.co_disclosure.enforced() {
        let placed = disclosure::Placed {
            entities: &placed,
            moved: &moved,
            linked: &linked,
        };
        disclosure::check_classes(schema, draft, &placed)?;
    }
    if !invariants {
        return Ok(());
    }
    if reconciled && !markers_ready && !schema.invariants().is_empty() {
        noncanonical::rebuild_noncanonical(schema, draft)?;
    }
    let touched = followed::Touched {
        rows: &rows,
        added: &added,
        removed: &removed,
    };
    scoped::check_scoped(
        schema,
        draft,
        &touched,
        (floors, reconciled && markers_ready),
        access,
        work,
    )
}

/// Runs the whole-branch check `transition`'s reconcile law demands of
/// the `rows` it lands, whose rule-set stamp is `carried`, and answers
/// whether it ran: a transition that ran it stamps the program's rule set.
/// It is the one door to the whole-branch check, so no transition checks
/// or skips it except as its registry row decides.
pub fn reconcile_by_law(
    movement: (Transition, InvariantSetDigest),
    schema: &Schema,
    (rows, home): (&mut Draft, &mut Draft),
    floors: FloorCheck<'_>,
    workers: worth_exec::ExecutionRequestPolicy,
    limit: Option<(worth_exec::ExecutionBudget, worth_exec::CancellationToken)>,
) -> Result<bool, Error> {
    let mut work = standing_work(workers);
    if let Some((budget, stop)) = limit {
        work.narrow(budget, stop)?;
    }
    review_by_law(movement, schema, (rows, home), floors, &work)
}

/// [`reconcile_by_law`] for a preview, whose rules charge the `work` of the
/// request asking for it and stop with it.
pub fn review_by_law(
    (transition, carried): (Transition, InvariantSetDigest),
    schema: &Schema,
    (rows, home): (&mut Draft, &mut Draft),
    floors: FloorCheck<'_>,
    work: &worth_exec::Work,
) -> Result<bool, Error> {
    let spine = transition.laws();
    let checks = spine
        .reconcile
        .required(carried.covers(schema.invariant_digest()));
    if checks {
        check_all(schema, rows, spine, (floors, work))?;
        if spine.co_disclosure.enforced() {
            check_class_grants(schema, home)?;
        }
    }
    Ok(checks)
}

/// Checks every law of `spine` over the whole branch: every entity's rules
/// and reachability, every edge as if it were added now, and every unique
/// key, whose claims it rebuilds from the rows.
fn check_all(
    schema: &Schema,
    draft: &mut Draft,
    spine: TransitionLaws,
    (floors, work): (FloorCheck<'_>, &worth_exec::Work),
) -> Result<(), Error> {
    let mut entities = Vec::new();
    let directory = crate::rows::RowKey::cluster_range(
        Scope::Branch,
        crate::rows::SystemCluster::Directory.id(),
    );
    draft.scan(&directory, |key, _| entities.push(key.entity()))?;
    links::check_sources(schema, draft, entities.iter().copied())?;
    let mut edges = Vec::new();
    let out = crate::rows::RowKey::cluster_range(
        Scope::Branch,
        crate::rows::SystemCluster::RelationOut.id(),
    );
    draft.scan(&out, |key, _| edges.extend(Edge::from_out_row(key)))?;
    let invariants = spine.invariants.enforced();
    if invariants {
        for edge in edges
            .iter()
            .copied()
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
        unique::reclaim_all(schema, draft, &entities)?;
    }
    noncanonical::rebuild_noncanonical(schema, draft)?;
    if spine.co_disclosure.enforced() {
        disclosure::check_every_class(schema, draft, &entities)?;
    }
    if spine.partition_isolation.enforced() {
        rules::check_every_isolated(schema, draft)?;
    }
    match invariants {
        true => scoped::check_every_scope(schema, draft, floors, (&entities, &edges), work),
        false => Ok(()),
    }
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
