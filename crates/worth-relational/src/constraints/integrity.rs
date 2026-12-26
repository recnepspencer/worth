//! Referential integrity: what every committed branch keeps, whichever
//! operation wrote it — an action, a merge or a replay. It is checked
//! once per commit, after its last write, over the rows the commit
//! changes, and reads through the draft so the fence re-proves every
//! fact it relied on before the commit lands on a moved head:
//!
//! - an application row (authored or derived) lies in the cluster its
//!   entity's directory row places it in, and a directory row that goes
//!   or moves leaves no row behind;
//! - an edge's two halves stand or fall together, each on placed
//!   endpoints (a record reference's target is a home record);
//! - a holder that goes takes its live name with it, and every live name
//!   a commit writes, through its lineage record or its holder index,
//!   names a holder that stands;
//! - a settled row stands with the record of its witnesses, on placed
//!   ones ([`super::witnessed`]).
//!
//! Each rule binds actions and three-way merges alike. What an action
//! reaches through the public API: an unplaced name holder (naming an
//! entity or edge the branch lacks) and a row written to an unplaced or
//! deleted entity, which the transaction's own existence checks usually
//! refuse first. The rest is defence in depth behind `Tx` and the merge's
//! deletion settlement (`home/deleted.rs`): half edges, rows a directory
//! row left behind, and a removed holder's live name. It is what a
//! three-way merge or replay would otherwise leave, and it reads only rows
//! the commit changes or the ranges they key.

use worth_id::{EntityId, ScopeKey};

use crate::naming::{held_by, stands_in, NameHolder, NameState, Record, RelationEdge};
use crate::rows::{
    all_edges, in_key, locate, out_key, ClusterSpec, DirectoryRow, Draft, Edge, ReferentialRule,
    RowChange, RowKey, Scope, StoredCell, NO_ITEM, RECORD_REFERENCE,
};
use crate::Error;

pub(super) fn dangling(entity: EntityId, what: &'static str) -> Error {
    Error::DanglingReference { entity, what }
}

/// Refuses `changes` when they leave the draft referring to something it
/// no longer has.
pub(crate) fn check_referential_integrity(
    draft: &mut Draft,
    changes: &[RowChange],
    governed: Option<&crate::rows::RowSpace>,
) -> Result<(), Error> {
    for change in changes
        .iter()
        .filter(|change| change.key.scope() == Scope::Branch)
    {
        let (key, after) = (&change.key, change.after.as_ref());
        // A reserved cluster no table row declares has no rule to keep: a
        // transaction never writes one, so only a corrupt row lies there.
        let Some(spec) = ClusterSpec::declared(key.cluster()) else {
            continue;
        };
        match (spec.referential, after) {
            (ReferentialRule::PlacedInCluster, Some(_)) => placed_in(draft, key)?,
            (ReferentialRule::Directory, _) => {
                let before = change.before.as_ref().map(|row| row.cell());
                directory(draft, key.entity(), (before, after), governed)?;
            }
            (ReferentialRule::HalfEdge, _) => {
                if let Some(edge) = Edge::from_row(key) {
                    half_edge(draft, edge, after.is_some())?;
                }
            }
            (ReferentialRule::Lineage, Some(cell)) => lineage(draft, cell)?,
            (ReferentialRule::EntityHolderIndex, Some(_)) => {
                indexed(draft, NameHolder::Entity(key.entity()))?;
            }
            (ReferentialRule::EdgeHolderIndex, Some(_)) => {
                let edge = RelationEdge::new(key.aspect().get(), key.entity(), key.item());
                indexed(draft, NameHolder::Relation(edge))?;
            }
            (ReferentialRule::Witness, _) => super::witnessed::check_record(draft, change)?,
            // Nothing to check, or a removal the rule does not cover.
            (ReferentialRule::Unchecked, _)
            | (
                ReferentialRule::PlacedInCluster
                | ReferentialRule::Lineage
                | ReferentialRule::EntityHolderIndex
                | ReferentialRule::EdgeHolderIndex,
                None,
            ) => {}
        }
    }
    Ok(())
}

/// An application row's entity is placed in the row's cluster.
fn placed_in(draft: &mut Draft, key: &RowKey) -> Result<(), Error> {
    match locate(draft, key.entity())? {
        Some(DirectoryRow { cluster, scope: _ }) if cluster == key.cluster() => Ok(()),
        Some(_) => Err(dangling(key.entity(), "a row outside its entity's cluster")),
        None => Err(dangling(
            key.entity(),
            "a row of an entity without a directory row",
        )),
    }
}

/// A directory row that goes takes every row, edge and live name of its
/// entity with it; one that moves leaves no row in the cluster it left.
fn directory(
    draft: &mut Draft,
    entity: EntityId,
    (before, after): (Option<&StoredCell>, Option<&StoredCell>),
    governed: Option<&crate::rows::RowSpace>,
) -> Result<(), Error> {
    let moved_to = after.map(DirectoryRow::decode).transpose()?;
    let before = before.map(DirectoryRow::decode).transpose()?;
    let settled = |at: Option<DirectoryRow>| at.is_some_and(|at| at.scope == ScopeKey::WITNESSED);
    if settled(before) || settled(moved_to) {
        super::witnessed::check_partition(draft, entity, moved_to)?;
    }
    // Entity and path grants may authorize a placement on their own.
    // Program scopes must be declared independently of any such rows.
    // Declarations never disappear, so this needs no recheck at the fence.
    if let (Some(home), Some(at)) = (governed, moved_to)
        && at.scope.get() != 0
        && at.scope != ScopeKey::WITNESSED
        && home.get(&super::grant_rows::scope_key(at.scope))?.is_none()
    {
        return Err(dangling(entity, "undeclared disclosure scope"));
    }
    let Some(DirectoryRow { cluster, scope: _ }) = before else {
        return Ok(());
    };
    if moved_to.is_some_and(
        |DirectoryRow {
             cluster: now,
             scope: _,
         }| now == cluster,
    ) {
        return Ok(());
    }
    let left = RowKey::entity_range(Scope::Branch, cluster, entity);
    if draft.count(&left)? > 0 {
        return Err(dangling(entity, "a row left behind by its entity"));
    }
    if moved_to.is_some() {
        return Ok(());
    }
    super::witnessed::check_departed(draft, entity)?;
    for range in all_edges(entity) {
        if draft.count(&range)? > 0 {
            return Err(dangling(entity, "an edge on a deleted entity"));
        }
    }
    if held_by(draft, NameHolder::Entity(entity))?.is_some() {
        return Err(dangling(entity, "a live name on a deleted entity"));
    }
    Ok(())
}

/// An edge half stands with its twin on placed endpoints, or falls with
/// its twin and the live name it held.
fn half_edge(draft: &mut Draft, edge: Edge, present: bool) -> Result<(), Error> {
    let Edge { kind, from, to } = edge;
    let both = [out_key(from, kind, to), in_key(from, kind, to)];
    let mut standing = 0;
    for half in &both {
        standing += usize::from(draft.contains(half)?);
    }
    if present {
        if standing != both.len() {
            return Err(dangling(from, "a half edge"));
        }
        let endpoints: &[EntityId] = if kind == RECORD_REFERENCE {
            &[from]
        } else {
            &[from, to]
        };
        for endpoint in endpoints {
            if locate(draft, *endpoint)?.is_none() {
                return Err(dangling(*endpoint, "an edge on a deleted entity"));
            }
        }
        return Ok(());
    }
    if standing != 0 {
        return Err(dangling(from, "a half edge"));
    }
    let holder = NameHolder::Relation(RelationEdge::new(kind, from, to));
    if held_by(draft, holder)?.is_some() {
        return Err(dangling(from, "a live name on a removed edge"));
    }
    Ok(())
}

/// A live lineage record names a holder that stands.
fn lineage(draft: &mut Draft, cell: &StoredCell) -> Result<(), Error> {
    let record = Record::decode(cell)?;
    if let NameState::Live { holder } = record.state
        && !stands(draft, holder, |_| false)?
    {
        return Err(dangling(
            first(holder),
            "a live name on a holder that is gone",
        ));
    }
    Ok(())
}

/// A holder-index row that resolves to a live name sits on a holder that
/// stands.
fn indexed(draft: &mut Draft, holder: NameHolder) -> Result<(), Error> {
    if held_by(draft, holder)?.is_some() && !stands(draft, holder, |_| false)? {
        return Err(dangling(
            first(holder),
            "a holder index row on a holder that is gone",
        ));
    }
    Ok(())
}

/// The entity a refusal about `holder` names: its first entity.
fn first(holder: NameHolder) -> EntityId {
    match holder {
        NameHolder::Entity(entity) => entity,
        NameHolder::Relation(edge) => edge.from(),
        NameHolder::Group => NO_ITEM,
    }
}

/// Whether `holder` stands on `draft`: a placed entity, or an edge whose
/// forward row and both endpoints remain. During merge alone an emitted
/// endpoint may still be awaiting placement by its producer.
pub fn stands(
    draft: &mut Draft,
    holder: NameHolder,
    pending: impl Fn(EntityId) -> bool,
) -> Result<bool, Error> {
    stands_in(draft, holder, pending)
}
