//! A declared [`WorthInvariant`](worth_query_decl::WorthInvariant) lowered
//! onto the spine: the rows it reads are the entity's row aspect and its
//! side aspects, its scopes are the spine's, and its owner edge lets the
//! spine name a changed row's parent and load a parent's children. The
//! spine decides it on every movement; the host only translates rows.

use std::sync::Arc;

use worth_query_decl::{KeyChange, RuleDecl, ScopeSelect, StoredRow};
use worth_relational::{
    ChangedRow, InvariantDecl, InvariantRefusal, InvariantScope, OwnerEdge, ScopedRow,
};

use super::EntityLayout;
use crate::Error;

/// `rule` over the rows `layout` stores.
pub(crate) fn lower_rule(rule: RuleDecl, layout: &EntityLayout) -> InvariantDecl {
    let mut reads = vec![layout.row];
    reads.extend(layout.sides.iter().map(|(_, aspect)| *aspect));
    let rows = Arc::new((layout.clone(), reads.clone()));
    let lowered = InvariantDecl::new(
        (rule.name(), layout.table),
        &reads,
        move |changed| prepare(rule, changed),
        move |scope, scoped| check(rule, &rows, scope, scoped),
    );
    match layout.owner {
        Some(owner) => lowered.owned(OwnerEdge {
            relation: owner.relation,
            parent: owner.aspect,
        }),
        None => lowered,
    }
}

fn prepare(rule: RuleDecl, changed: ChangedRow) -> Result<InvariantScope, InvariantRefusal> {
    let key = KeyChange::new(changed.entity, changed.scope);
    let key = changed.parent.map_or(key, |parent| key.with_parent(parent));
    Ok(match rule.prepare(&key).map_err(refusal)? {
        ScopeSelect::Row(entity) => InvariantScope::Row(entity),
        ScopeSelect::ChildrenOf(parent) => InvariantScope::ChildrenOf(parent),
        ScopeSelect::Partition(scope) => InvariantScope::Partition(scope),
        ScopeSelect::Table => InvariantScope::Table,
    })
}

fn check(
    rule: RuleDecl,
    (layout, reads): &(EntityLayout, Vec<worth_id::SchemaAspectId>),
    scope: InvariantScope,
    scoped: &[ScopedRow],
) -> Result<(), InvariantRefusal> {
    let select = match scope {
        InvariantScope::Row(entity) => ScopeSelect::Row(entity),
        InvariantScope::ChildrenOf(parent) => ScopeSelect::ChildrenOf(parent),
        InvariantScope::Partition(scope) => ScopeSelect::Partition(scope),
        InvariantScope::Table => ScopeSelect::Table,
    };
    let rows = (scoped.iter())
        .map(|row| stored(layout, reads, row))
        .collect::<Result<Vec<_>, Error>>()
        .map_err(|error| InvariantRefusal(error.to_string()))?;
    rule.check(select, &rows).map_err(refusal)
}

/// One scoped row as a rule check reads it: one slot per declared field.
pub(super) fn stored(
    layout: &EntityLayout,
    reads: &[worth_id::SchemaAspectId],
    row: &ScopedRow,
) -> Result<StoredRow, Error> {
    let fields = row.aspects.first().cloned().flatten().unwrap_or_default();
    let slots = layout.slots(&fields, |aspect| {
        let at = reads.iter().position(|read| *read == aspect);
        let cell = at.and_then(|at| row.aspects.get(at)).cloned().flatten();
        Ok(cell.and_then(|mut cell| cell.pop()))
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
