//! The placement laws of co-disclosure classes: a child row points at
//! exactly one owner through its `via` and sits in that owner's scope and
//! cluster, and a cluster holding a row of a class holds only rows of one
//! owner of it. Together they let a derived output read its own owner's
//! rows, and scan its own cluster, without reading anything its audience
//! may not see.
//!
//! Each law is checked for the entities a stage places or moves and the
//! children whose `via` edges it adds or removes, with range counts once
//! per cluster and owner, and a moved owner's children once each; a program
//! transition or a reconcile checks every entity, and every grant row.

use std::collections::BTreeSet;

use worth_id::{EntityId, TableId};
use worth_value::GraphBreach;

use crate::rows::{
    locate, out_range, require, sources, DirectoryRow, Draft, RowKey, Scope, SystemCluster,
    PRESENCE,
};
use crate::schema::{CoDisclosure, Schema};
use crate::Error;

fn refuse(law: GraphBreach, entity: EntityId) -> Error {
    Error::Law { law, entity }
}

/// What a stage did that a class law reads.
pub(super) struct Placed<'a> {
    /// Entities placed or moved.
    pub(super) entities: &'a BTreeSet<EntityId>,
    /// Entities moved from one placement to another.
    pub(super) moved: &'a BTreeSet<EntityId>,
    /// Sources of the edges added or removed.
    pub(super) linked: &'a BTreeSet<EntityId>,
}

/// Checks every class law `placed` can affect.
pub(super) fn check_classes(
    schema: &Schema,
    draft: &mut Draft,
    placed: &Placed<'_>,
) -> Result<(), Error> {
    let classes = schema.classes();
    if classes.is_empty() {
        return Ok(());
    }
    let linked = placed
        .linked
        .iter()
        .filter(|e| classes.child(e.table()).is_some());
    let entities: BTreeSet<EntityId> = placed.entities.iter().chain(linked).copied().collect();
    let mut checked = ClusterChecks::default();
    for entity in entities {
        let Some(at) = locate(draft, entity)? else {
            continue;
        };
        check_entity(classes, draft, &mut checked, entity, at)?;
        if placed.moved.contains(&entity) && classes.class_of(entity.table()).is_some() {
            check_children(classes, draft, entity, at)?;
        }
    }
    Ok(())
}

/// Checks the class laws of every entity on the branch.
pub(super) fn check_every_class(
    schema: &Schema,
    draft: &mut Draft,
    entities: &[EntityId],
) -> Result<(), Error> {
    let classes = schema.classes();
    if classes.is_empty() {
        return Ok(());
    }
    let mut checked = ClusterChecks::default();
    for entity in entities {
        if let Some(at) = locate(draft, *entity)? {
            check_entity(classes, draft, &mut checked, *entity, at)?;
        }
    }
    Ok(())
}

/// A validation pass only reads the candidate. The exclusion ranges depend
/// on the cluster and resolved owner, never on which child led us there.
/// Keep the evidence in the draft and forget the results before any edit.
#[derive(Default)]
struct ClusterChecks {
    checked: BTreeSet<(u64, Option<EntityId>)>,
    classed: Option<Vec<[TableId; 2]>>,
    unclassed: Option<Vec<[TableId; 2]>>,
}

/// A child's one owner shares its placement; `entity`'s cluster holds no
/// row of another class or of another owner.
fn check_entity(
    classes: &CoDisclosure,
    draft: &mut Draft,
    checks: &mut ClusterChecks,
    entity: EntityId,
    at: DirectoryRow,
) -> Result<(), Error> {
    let owner = match classes.child(entity.table()) {
        Some(child) => {
            let target = owner_of(draft, entity, child.via, at)?;
            if let Some(reference) = child.reference {
                let value = draft.get(&crate::rows::aspect_key(at, entity, reference))?;
                let named = value.as_ref().and_then(crate::rows::named);
                if named != Some(target) {
                    return Err(refuse(GraphBreach::SamePartition, entity));
                }
            }
            Some(class_root(classes, draft, target, at)?)
        }
        None => classes.class_of(entity.table()).map(|_| entity),
    };
    if !checks.checked.insert((at.cluster, owner)) {
        return Ok(());
    }
    let foreign = match owner {
        Some(owner) => other_owners(classes, draft, at.cluster, owner)? > 0,
        None => false,
    };
    let runs = match owner {
        Some(_) => checks.unclassed.get_or_insert_with(|| classes.runs(false)),
        None => checks.classed.get_or_insert_with(|| classes.runs(true)),
    };
    for &run in runs.iter() {
        let range = RowKey::tables_range(Scope::Branch, at.cluster, run);
        if draft.count(&range)? > 0 {
            return Err(refuse(GraphBreach::SamePartition, entity));
        }
    }
    match foreign {
        true => Err(refuse(GraphBreach::SamePartition, entity)),
        false => Ok(()),
    }
}

/// Follow the unique inherited edges to the root on this side of a change.
/// Each lookup records the via range and the parent's placement.
pub(crate) fn class_root(
    classes: &CoDisclosure,
    draft: &mut Draft,
    mut entity: EntityId,
    at: DirectoryRow,
) -> Result<EntityId, Error> {
    while let Some(child) = classes.child(entity.table()) {
        entity = owner_of(draft, entity, child.via, at)?;
        if entity.table() != child.owner {
            return Err(refuse(GraphBreach::SamePartition, entity));
        }
    }
    Ok(entity)
}

/// The owner child `entity` points at through `via`, refused unless it
/// has exactly one, placed in `at`'s scope and cluster.
pub(crate) fn owner_of(
    draft: &mut Draft,
    entity: EntityId,
    via: u32,
    at: DirectoryRow,
) -> Result<EntityId, Error> {
    let mut owners = Vec::new();
    draft.scan(&out_range(entity, via), |key, _| owners.push(key.item()))?;
    let [owner] = owners[..] else {
        return Err(refuse(GraphBreach::Cardinality, entity));
    };
    same_placement(entity, at, require(draft, owner)?)?;
    Ok(owner)
}

/// Every child of moved owner `entity` still shares its placement. A
/// child its owner's deletion took and the same stage put back where it
/// was keeps its directory and edge rows as they were, so only the owner's
/// move shows it.
fn check_children(
    classes: &CoDisclosure,
    draft: &mut Draft,
    entity: EntityId,
    at: DirectoryRow,
) -> Result<(), Error> {
    for via in classes.vias_into(entity.table()) {
        for child in sources(draft, entity, via)? {
            same_placement(child, require(draft, child)?, at)?;
        }
    }
    Ok(())
}

/// Child `child`, placed at `at`, sits where its owner, placed at `to`,
/// does.
fn same_placement(child: EntityId, at: DirectoryRow, to: DirectoryRow) -> Result<(), Error> {
    if to.scope != at.scope {
        return Err(refuse(GraphBreach::CrossContext, child));
    }
    if to.cluster != at.cluster {
        return Err(refuse(GraphBreach::SamePartition, child));
    }
    Ok(())
}

/// How many rows of owner tables in `cluster` belong to an owner other
/// than `owner`.
fn other_owners(
    classes: &CoDisclosure,
    draft: &mut Draft,
    cluster: u64,
    owner: EntityId,
) -> Result<u64, Error> {
    let mut rows = 0;
    for table in classes.owners() {
        rows += draft.count(&RowKey::tables_range(Scope::Branch, cluster, [table; 2]))?;
    }
    let own = draft.count(&RowKey::entity_range(Scope::Branch, cluster, owner))?;
    Ok(rows.saturating_sub(own))
}

/// An entity of a child table that a grant or deny of the home names, as
/// one made before its table was disclosed with an owner may: a child
/// holds exactly its owner's rights, so while one stands no branch keeps
/// the program's rule set. Grants are home rows, shared by every branch;
/// none naming a child is ever written under the class, so they only
/// shrink. One O(log N) range per child table, none without classes.
pub fn class_grant(schema: &Schema, home: &mut Draft) -> Result<Option<EntityId>, Error> {
    for (child, _) in schema.classes().children() {
        let any = RowKey::system(
            SystemCluster::HomeGrants,
            EntityId::new(child, 0, 0),
            PRESENCE,
        );
        let range = RowKey::tables_range(any.scope(), any.cluster(), [child; 2]);
        let mut named = None;
        home.scan(&range, |key, _| {
            named.get_or_insert(key.entity());
        })?;
        if named.is_some() {
            return Ok(named);
        }
    }
    Ok(None)
}

/// Refuses while [`class_grant`] finds a grant or deny naming a child.
pub fn check_class_grants(schema: &Schema, home: &mut Draft) -> Result<(), Error> {
    match class_grant(schema, home)? {
        Some(entity) => Err(Error::CoDisclosedGrant { entity }),
        None => Ok(()),
    }
}
