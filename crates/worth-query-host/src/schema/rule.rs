//! A declared [`WorthInvariant`](worth_query_decl::WorthInvariant) lowered
//! onto the spine: the rows it reads are the entity's field aspects, its
//! scopes are the spine's, its owner edge lets the spine name a changed
//! row's parent and load a parent's children, and each path it follows
//! becomes a spine follow, hop for hop, reading the field aspects of the
//! rows it reaches. The spine decides it on every movement and re-decides a
//! row when an edge of a path it follows or a row it reaches moves; the
//! host only translates rows.

use super::lookups::Lookups;
use std::collections::BTreeMap;

use worth_id::TableId;
use worth_query_decl::{
    EntityDecl, FollowDirection, KeyChange, LinkChange, ProgramDecl, RuleCheck, ScopeSelect,
    StoredRow, Watch,
};
use worth_relational::{
    ChangeInputs, ChangedRow, FollowHop, InvariantChanges, InvariantDecl, InvariantFollow,
    InvariantRefusal, InvariantScope, OwnerEdge, ScopedRow, WalkDirection,
};

// A path the declaration admits is one the spine decides.
const _: () = assert!(worth_query_decl::MAX_FOLLOW_HOPS == worth_relational::MAX_FOLLOW_HOPS);

use super::EntityLayout;
use crate::Error;

/// `rule` over the rows its entity's layout stores, following each
/// relation it lists by the kind `kinds` lowered it to, decided as its
/// home decides it: by its declared check or the closure bound to it.
pub(super) fn lower_rule(
    rule: RuleCheck,
    program: &ProgramDecl,
    layouts: &BTreeMap<TableId, EntityLayout>,
    lookups: std::sync::Arc<Lookups>,
) -> Result<InvariantDecl, Error> {
    let kinds = &lookups.kinds;
    let indexes = &lookups.indexes;
    let decl = rule.rule();
    let layout = (layouts.get(&decl.table())).ok_or(Error::unsupported(
        decl.name(),
        "an invariant is declared over a branch entity's rows",
    ))?;
    match decl.input() {
        worth_query_decl::RuleInput::Rows { .. }
        | worth_query_decl::RuleInput::BoundRows { .. } => {}
        worth_query_decl::RuleInput::Changes { watch, reads, .. }
        | worth_query_decl::RuleInput::BoundChanges { watch, reads } => {
            return lower_changes(rule, program, layouts, watch, reads);
        }
        worth_query_decl::RuleInput::Nonnegative { index, owner } => {
            let Some(super::LoweredIndex {
                table,
                plan:
                    super::IndexPlan::GroupSum {
                        aspect,
                        owner: class,
                        ..
                    },
                ..
            }) = indexes.get(index.name())
            else {
                return Err(Error::unsupported(
                    decl.name(),
                    "expected a declared measured index",
                ));
            };
            // The group's owner is the program's own declaration, not a
            // same-named twin sharing its table.
            if *table != layout.table
                || *class != owner.table()
                || program.entity(owner.name()) != Some(&owner)
            {
                return Err(Error::unsupported(decl.name(), "foreign group class"));
            }
            return Ok(InvariantDecl::nonnegative(decl.name(), *table, *aspect));
        }
    }
    let mut follows = Vec::new();
    let mut followed = Vec::new();
    for follow in decl.follows() {
        let mut hops = Vec::with_capacity(follow.depth());
        for hop in follow.hops() {
            let relation = (kinds.get(hop.relation())).ok_or(Error::Undeclared {
                name: hop.relation(),
            })?;
            let reached = (layouts.get(&hop.neighbor_table())).ok_or(Error::unsupported(
                decl.name(),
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
            decl.name(),
            "an invariant follows relations into branch rows only",
        ))?;
        follows.push(InvariantFollow {
            hops,
            reads: neighbor.field_aspects(),
        });
        followed.push(neighbor.clone());
    }
    let readings = (layout.clone(), followed);
    let lowered = InvariantDecl::new(
        (decl.name(), layout.table),
        &layout.field_aspects(),
        move |changed| prepare(decl, changed),
        move |scope, scoped, reads| check(&rule, &readings, scope, scoped, &lookups, reads),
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

fn prepare(
    rule: worth_query_decl::RuleDecl,
    changed: ChangedRow,
) -> Result<InvariantScope, InvariantRefusal> {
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
    rule: &RuleCheck,
    readings: &(EntityLayout, Vec<EntityLayout>),
    scope: InvariantScope,
    scoped: &[ScopedRow],
    lookups: &Lookups,
    reads: Option<worth_relational::GateReads<'_>>,
) -> Result<(), InvariantRefusal> {
    let rows = (scoped.iter())
        .map(|row| subject(readings, row))
        .collect::<Result<Vec<_>, Error>>()
        .map_err(|error| InvariantRefusal(error.to_string()))?;
    lookups
        .decide(&readings.0, reads, |readers| {
            rule.check(declared_scope(scope), &rows, readers)
        })
        .ok_or_else(|| InvariantRefusal("unsupported rule lookup".into()))?
        .map_err(refusal)
}

/// One scoped row with its neighbours, each read through its own layout.
fn subject(
    (layout, followed): &(EntityLayout, Vec<EntityLayout>),
    row: &ScopedRow,
) -> Result<StoredRow, Error> {
    let mut neighbors = Vec::with_capacity(row.neighbors.len());
    for (layout, reached) in followed.iter().zip(&row.neighbors) {
        let reached = (reached.iter()).map(|neighbor| stored(layout, neighbor));
        neighbors.push(reached.collect::<Result<Vec<_>, Error>>()?);
    }
    Ok(super::lookups::subject(layout, row)?.with_neighbors(neighbors))
}

/// One scoped row as a rule check reads it: one slot per declared field.
pub(super) fn stored(layout: &EntityLayout, row: &ScopedRow) -> Result<StoredRow, Error> {
    // Both gates and invariants request field_aspects in declaration
    // order. Decode the borrowed cells directly, including clear slots.
    let mut slots = Vec::with_capacity(layout.slots.len());
    for (slot, cell) in layout.slots.iter().zip(&row.aspects) {
        slots.push(slot.value(cell.as_deref().unwrap_or_default())?);
    }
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

/// Admit the exact declarations, including a link's two endpoint types.
/// Only layouts used to decode row images or candidate reads are retained.
fn lower_changes(
    rule: RuleCheck,
    program: &ProgramDecl,
    layouts: &BTreeMap<TableId, EntityLayout>,
    watch: &[Watch],
    reads: &[EntityDecl],
) -> Result<InvariantDecl, Error> {
    let name = rule.rule().name();
    let mut inputs = ChangeInputs::default();
    let mut selected = BTreeMap::new();
    let layout = |entity: &EntityDecl| {
        let declared = program.entity(entity.name()).ok_or(Error::Undeclared {
            name: entity.name(),
        })?;
        layouts
            .get(&entity.table())
            .filter(|_| {
                declared == entity && declared.scope() == worth_query_decl::RowScope::Branch
            })
            .ok_or(Error::unsupported(
                name,
                "expected the declared branch entity",
            ))
    };
    for source in watch {
        let row = layout(source.entity())?;
        if let Some((relation, to)) = source.link() {
            if !program.parts().relations.contains(relation)
                || relation.from() != row.name
                || relation.to() != to.name()
            {
                return Err(Error::unsupported(
                    name,
                    "expected the declared relation and endpoints",
                ));
            }
            inputs
                .links
                .insert(relation.kind().get(), (row.table, layout(to)?.table));
        } else {
            inputs.watched.insert(row.table, row.field_aspects());
            selected.insert(row.table, row.clone());
        }
    }
    for entity in reads {
        let row = layout(entity)?;
        inputs.reads.insert(row.table, row.field_aspects());
        selected.entry(row.table).or_insert_with(|| row.clone());
    }
    Ok(InvariantDecl::changes(name, inputs, move |changes| {
        check_changes(&rule, &selected, changes)
    })?)
}

fn check_changes(
    rule: &RuleCheck,
    layouts: &BTreeMap<TableId, EntityLayout>,
    changes: &InvariantChanges<'_>,
) -> Result<(), InvariantRefusal> {
    let failed = |message: &str| worth_query_decl::Error::RuleViolated {
        rule: rule.rule().name(),
        message: message.into(),
    };
    let decode = |row: &ScopedRow| {
        let layout = layouts
            .get(&row.entity.table())
            .ok_or_else(|| failed("undeclared rule row"))?;
        stored(layout, row).map_err(|_| failed("invalid rule row"))
    };
    let rows = changes
        .rows()
        .iter()
        .map(|(before, after)| {
            Ok((
                before.as_ref().map(decode).transpose()?,
                after.as_ref().map(decode).transpose()?,
            ))
        })
        .collect::<Result<Vec<_>, worth_query_decl::Error>>()
        .map_err(refusal)?;
    let edges: Vec<_> = changes
        .links()
        .iter()
        .map(|&(kind, from, to, added)| {
            let change = if added {
                LinkChange::Added
            } else {
                LinkChange::Removed
            };
            (kind, from, to, change)
        })
        .collect();
    let lookup = |entity| {
        let row = changes
            .candidate(entity)
            .map_err(|_| failed("candidate read failed"))?;
        row.as_ref().map(decode).transpose()
    };
    let adjacent = |kind, direction, entity| {
        let direction = match direction {
            FollowDirection::Targets => WalkDirection::Out,
            FollowDirection::Sources => WalkDirection::In,
        };
        changes
            .neighbors(kind, direction, entity)
            .map_err(|_| failed("adjacency read failed"))
    };
    rule.check_changes(&rows, &edges, &lookup, &adjacent)
        .map_err(refusal)
}
