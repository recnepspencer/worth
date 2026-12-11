//! A declared [`WorthInvariant`](worth_query_decl::WorthInvariant) lowered
//! onto the spine: the rows it reads are the entity's field aspects, its
//! scopes are the spine's, its owner edge lets the spine name a changed
//! row's parent and load a parent's children, and each path it follows
//! becomes a spine follow, hop for hop, reading the field aspects of the
//! rows it reaches. The spine decides it on every movement and re-decides a
//! row when an edge of a path it follows or a row it reaches moves; the
//! host only translates rows.

use std::collections::BTreeMap;
use std::sync::Arc;

use worth_id::{SchemaAspectId, TableId};
use worth_query_decl::{FollowDirection, KeyChange, RuleDecl, ScopeSelect, StoredRow};
use worth_relational::{
    ChangedRow, FollowHop, InvariantDecl, InvariantFollow, InvariantRefusal, InvariantScope,
    OwnerEdge, ScopedRow, WalkDirection,
};

// A path the declaration admits is one the spine decides.
const _: () = assert!(worth_query_decl::MAX_FOLLOW_HOPS == worth_relational::MAX_FOLLOW_HOPS);

use super::EntityLayout;
use crate::Error;

/// The layout a check reads one table's rows through, and the aspects of
/// each row it is handed, in order.
type Reading = (EntityLayout, Vec<SchemaAspectId>);

/// `rule` over the rows its entity's layout stores, following each
/// relation it lists by the kind `kinds` lowered it to.
pub(super) fn lower_rule(
    rule: RuleDecl,
    layouts: &BTreeMap<TableId, EntityLayout>,
    kinds: &BTreeMap<&'static str, u32>,
) -> Result<InvariantDecl, Error> {
    let layout = (layouts.get(&rule.table())).ok_or(Error::unsupported(
        rule.name(),
        "an invariant is declared over a branch entity's rows",
    ))?;
    let mut follows = Vec::new();
    let mut followed = Vec::new();
    for follow in rule.follows() {
        let mut hops = Vec::with_capacity(follow.depth());
        for hop in follow.hops() {
            let relation = (kinds.get(hop.relation())).ok_or(Error::Undeclared {
                name: hop.relation(),
            })?;
            let reached = (layouts.get(&hop.neighbor_table())).ok_or(Error::unsupported(
                rule.name(),
                "an invariant follows relations into branch rows only",
            ))?;
            hops.push(FollowHop {
                relation: *relation,
                direction: match hop.direction() {
                    FollowDirection::Targets => WalkDirection::Out,
                    FollowDirection::Sources => WalkDirection::In,
                },
                table: reached.table,
            });
        }
        let neighbor = (layouts.get(&follow.neighbor_table())).ok_or(Error::unsupported(
            rule.name(),
            "an invariant follows relations into branch rows only",
        ))?;
        let read = reading(neighbor);
        follows.push(InvariantFollow {
            hops,
            reads: read.1.clone(),
        });
        followed.push(read);
    }
    let own = reading(layout);
    let reads = own.1.clone();
    let readings = Arc::new((own, followed));
    let lowered = InvariantDecl::new(
        (rule.name(), layout.table),
        &reads,
        move |changed| prepare(rule, changed),
        move |scope, scoped| check(rule, &readings, scope, scoped),
    );
    let lowered = follows.into_iter().fold(lowered, InvariantDecl::follows);
    Ok(match layout.owner {
        Some(owner) => lowered.owned(OwnerEdge {
            relation: owner.relation,
            parent: owner.aspect,
        }),
        None => lowered,
    })
}

/// How a check reads rows of `layout`: each field's aspect, in order.
fn reading(layout: &EntityLayout) -> Reading {
    (layout.clone(), layout.field_aspects())
}

fn prepare(rule: RuleDecl, changed: ChangedRow) -> Result<InvariantScope, InvariantRefusal> {
    let key = KeyChange::new(changed.entity, changed.scope);
    let key = changed.parent.map_or(key, |parent| key.with_parent(parent));
    Ok(spine_scope(rule.prepare(&key).map_err(refusal)?))
}

/// A declared scope as the spine loads it.
pub(super) fn spine_scope(select: ScopeSelect) -> InvariantScope {
    match select {
        ScopeSelect::Row(entity) => InvariantScope::Row(entity),
        ScopeSelect::ChildrenOf(parent) => InvariantScope::ChildrenOf(parent),
        ScopeSelect::Partition(scope) => InvariantScope::Partition(scope),
        ScopeSelect::Table => InvariantScope::Table,
        ScopeSelect::Changed => InvariantScope::Changed,
    }
}

/// A spine scope as a declared check reads it.
pub(super) fn declared_scope(scope: InvariantScope) -> ScopeSelect {
    match scope {
        InvariantScope::Row(entity) => ScopeSelect::Row(entity),
        InvariantScope::ChildrenOf(parent) => ScopeSelect::ChildrenOf(parent),
        InvariantScope::Partition(scope) => ScopeSelect::Partition(scope),
        InvariantScope::Table => ScopeSelect::Table,
        InvariantScope::Changed => ScopeSelect::Changed,
    }
}

/// Decides one scope: `readings` holds the subject's reading, then one per
/// followed relation, in the order each row carries its neighbours.
fn check(
    rule: RuleDecl,
    readings: &(Reading, Vec<Reading>),
    scope: InvariantScope,
    scoped: &[ScopedRow],
) -> Result<(), InvariantRefusal> {
    let rows = (scoped.iter())
        .map(|row| subject(readings, row))
        .collect::<Result<Vec<_>, Error>>()
        .map_err(|error| InvariantRefusal(error.to_string()))?;
    rule.check(declared_scope(scope), &rows).map_err(refusal)
}

/// One scoped row with its neighbours, each read through its own layout.
fn subject(
    ((layout, reads), followed): &(Reading, Vec<Reading>),
    row: &ScopedRow,
) -> Result<StoredRow, Error> {
    let mut neighbors = Vec::with_capacity(row.neighbors.len());
    for ((layout, reads), reached) in followed.iter().zip(&row.neighbors) {
        let reached = (reached.iter()).map(|neighbor| stored(layout, reads, neighbor));
        neighbors.push(reached.collect::<Result<Vec<_>, Error>>()?);
    }
    Ok(stored(layout, reads, row)?.with_neighbors(neighbors))
}

/// One scoped row as a rule check reads it: one slot per declared field.
pub(super) fn stored(
    layout: &EntityLayout,
    reads: &[SchemaAspectId],
    row: &ScopedRow,
) -> Result<StoredRow, Error> {
    let slots = layout.slots(|aspect| {
        let at = reads.iter().position(|read| *read == aspect);
        Ok(at.and_then(|at| row.aspects.get(at)).cloned().flatten())
    })?;
    Ok(StoredRow::new(row.entity, row.scope, slots))
}

/// A rule's refusal as the spine carries it: the violation's message, or
/// the declaration error that stopped the check.
pub(super) fn refusal(error: worth_query_decl::Error) -> InvariantRefusal {
    if let worth_query_decl::Error::RuleViolated { message, .. } = error {
        return InvariantRefusal(message);
    }
    InvariantRefusal(error.to_string())
}
