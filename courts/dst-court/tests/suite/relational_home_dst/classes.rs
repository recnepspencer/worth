//! The court's co-disclosure classes: each cell owns the formulas and
//! stages created under it, placed in its scope and its own cluster and
//! deleted with it. A derived output reads its own row and the rows of its
//! class. A live target outside it must stop the commit. Formulas and
//! stages point within their class or across it, so a run checks real
//! propagation `cell -> formula -> stage` and refusal across
//! classes alike, through crashes, races and merges.

use worth_authz::{RebacPolicy, RelationKind};
use worth_id::{EntityId, TableId};
use worth_relational::{Error, RelationDecl, SchemaBuilder, Tx};
use worth_value::{DeleteRule, GraphLaw, Value};

use super::model::{entities, entity_of, int_of, Model, Rows, DIR};
use super::{landed, Crash, Receipt, Sim};
use super::{CELL, FORMULA, STAGE, TARGET, UPSTREAM, VALUE};

/// The model's row naming a child's owner: the class edge, no aspect.
pub(super) const OWNER: u32 = 1;
/// Formula -> its owner cell, and stage -> its owner cell.
const FORMULA_OF: u32 = 60;
const STAGE_OF: u32 = 61;
/// Cell `n` sits alone, with its children, in cluster `CELLS + n`.
const CELLS: u64 = 1 << 20;

fn via(table: TableId) -> Option<u32> {
    match table {
        FORMULA => Some(FORMULA_OF),
        STAGE => Some(STAGE_OF),
        _ => None,
    }
}

/// Declares both classes: at most one owner per child, in its scope and
/// cluster, deleting the children with their owner, which they inherit
/// their rights from.
pub(super) fn declare(schema: SchemaBuilder) -> SchemaBuilder {
    let laws = [
        GraphLaw::Cardinality {
            max_out: Some(1),
            max_in: None,
        },
        GraphLaw::SamePartition,
        GraphLaw::OnDelete(DeleteRule::Cascade),
    ];
    let mut policy = RebacPolicy::new();
    let mut schema = schema;
    for child in [FORMULA, STAGE] {
        let kind = via(child).expect("a child table");
        policy = policy.inherit_through(RelationKind::new(kind));
        schema = (schema.relation(RelationDecl::new(kind, child, CELL).laws(&laws)))
            .disclosed_with(child, CELL, kind);
    }
    schema.policy(policy)
}

/// The cluster `entity`, a child of `owner` if any, is placed in: its
/// cell's own, or its unclassed table's.
pub(super) fn cluster(entity: EntityId, owner: Option<EntityId>) -> u64 {
    match owner.or((entity.table() == CELL).then_some(entity)) {
        Some(cell) => CELLS + cell.slot(),
        None => u64::from(entity.table().get() - CELL.get()) + 1,
    }
}

/// Places `entity` under `owner` through its class edge.
pub(super) fn adopt(tx: &mut Tx, entity: EntityId, owner: EntityId) -> Result<(), Error> {
    let kind = via(entity.table()).expect("a child table");
    tx.relate(kind, entity, owner)
}

/// The owner every audience sees `entity` with: a cell itself, a child's
/// cell, nothing for an unclassed or deleted child.
fn discloser(rows: &Rows, entity: EntityId) -> Option<EntityId> {
    match entity.table() {
        CELL => Some(entity),
        _ => entity_of(rows.get(&(entity, OWNER))),
    }
}

/// Whether a derived output of `subject` reads `entity`: its own row, or a
/// row of its class.
pub(super) fn reads(rows: &Rows, subject: EntityId, entity: EntityId) -> bool {
    subject == entity
        || discloser(rows, subject).is_some_and(|o| discloser(rows, entity) == Some(o))
}

/// Only a live target in another class traps. A dangling pointer is a miss.
/// A refused edit leaves both the working branch and crash oracle unchanged.
pub(super) fn commit(
    sim: &mut Sim,
    tx: Tx,
    rows: &Rows,
    after: &Model,
) -> Result<Option<Receipt>, Crash> {
    let outside = |subject: EntityId| {
        let pointer = match subject.table() {
            FORMULA => TARGET,
            STAGE => UPSTREAM,
            _ => return false,
        };
        entity_of(rows.get(&(subject, pointer.get()))).is_some_and(|target| {
            rows.contains_key(&(target, DIR)) && !reads(rows, subject, target)
        })
    };
    let invalid = entities(rows).any(|(subject, _)| outside(subject));
    let outcome = sim.home().commit(tx);
    match landed(outcome, if invalid { &sim.model } else { after })? {
        Ok(receipt) => {
            assert!(!invalid, "a producer read a live row outside its class");
            Ok(Some(receipt))
        }
        Err(Error::ProducerDefect {
            subject,
            defect: worth_relational::ProducerDefect::OutsideClass,
            ..
        }) if invalid && outside(subject) => {
            sim.tally.note("outside class refused");
            Ok(None)
        }
        Err(error) => panic!("unexpected edit refusal: {error:?}"),
    }
}

/// The cold recomputation of a formula: `TARGET -> VALUE` within its
/// class, or 0.
pub(super) fn result_of(rows: &Rows, formula: EntityId) -> i64 {
    entity_of(rows.get(&(formula, TARGET.get())))
        .filter(|cell| reads(rows, formula, *cell) && rows.contains_key(&(*cell, DIR)))
        .and_then(|cell| int_of(rows.get(&(cell, VALUE.get())), 0))
        .unwrap_or(0)
}

/// The cold recomputation of a stage: its formula's result times 100 plus
/// one when the formula is live in its class, otherwise -1.
pub(super) fn staged_of(rows: &Rows, stage: EntityId) -> i64 {
    match entity_of(rows.get(&(stage, UPSTREAM.get()))) {
        Some(formula) if reads(rows, stage, formula) && rows.contains_key(&(formula, DIR)) => {
            result_of(rows, formula) * 100 + 1
        }
        _ => -1,
    }
}

/// Deletes `entity` from `rows`, with the children it owns.
pub(super) fn delete(rows: &mut Rows, entity: EntityId) {
    let owned = |found: &EntityId| entity_of(rows.get(&(*found, OWNER))) == Some(entity);
    let children: Vec<EntityId> = (rows.keys().map(|(found, _)| *found))
        .filter(|found| owned(found))
        .collect();
    rows.retain(|(found, _), _| *found != entity && !children.contains(found));
}

/// Children whose owner `rows` no longer holds: a merge that would leave
/// one refuses, as an aspect added to a deleted entity does.
pub(super) fn dangling(rows: &Rows) -> usize {
    let owners = rows.iter().filter(|((_, key), _)| *key == OWNER);
    owners
        .filter(|(_, fields)| match fields.first() {
            Some(Value::Entity(owner)) => !rows.contains_key(&(*owner, DIR)),
            _ => false,
        })
        .count()
}
