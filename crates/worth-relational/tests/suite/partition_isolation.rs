//! An isolated aspect's entity references stay in their row's partition:
//! a reference to an entity the branch does not place is refused, moving
//! or deleting a referenced entity re-checks the rows naming it, and a
//! branch written before the aspect was isolated is checked when it
//! reconciles.

use worth_authz::FieldPolicy;
use worth_id::{EntityId, SchemaAspectId, ScopeKey};
use worth_relational::{AspectDecl, Error, Home, Schema, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::{GraphBreach, Value};

use super::fixture::{clock, config, NODE};

/// A node's reference to another node.
const REF: SchemaAspectId = SchemaAspectId::new(1);
const NORTH: ScopeKey = ScopeKey::new(1);
const SOUTH: ScopeKey = ScopeKey::new(2);

fn program(isolated: bool) -> Schema {
    let reference = AspectDecl::field(REF, NODE, FieldPolicy::Open);
    let reference = if isolated {
        reference.isolated()
    } else {
        reference
    };
    (Schema::builder().table(NODE).aspect(reference))
        .build()
        .unwrap()
}

fn open(disk: &RamDisk, isolated: bool) -> Home {
    let media = RamMedia::new(disk);
    Home::open(media, program(isolated), config(&clock()))
        .unwrap()
        .0
}

/// A node in `scope`, then one in `from` naming it.
fn referred(home: &Home, (scope, from): (ScopeKey, ScopeKey)) -> (EntityId, EntityId) {
    home.act(MAIN, |tx| {
        let target = tx.create(NODE, 0, scope)?;
        let source = tx.create(NODE, 0, from)?;
        tx.put(source, REF, vec![Value::Entity(target)])?;
        Ok((target, source))
    })
    .unwrap()
    .0
}

fn crosses(refused: &Result<impl std::fmt::Debug, Error>) -> bool {
    matches!(
        refused,
        Err(Error::Law {
            law: GraphBreach::CrossContext,
            ..
        })
    )
}

#[test]
fn a_reference_to_an_entity_the_branch_does_not_place_is_refused() {
    let home = open(&RamDisk::new(), true);
    let target = home.act(MAIN, |tx| tx.create(NODE, 0, NORTH)).unwrap().0;
    home.act(MAIN, |tx| tx.delete(target)).unwrap();
    let refused = home.act(MAIN, |tx| {
        let source = tx.create(NODE, 0, NORTH)?;
        tx.put(source, REF, vec![Value::Entity(target)])
    });
    assert!(crosses(&refused), "{refused:?}");
}

#[test]
fn deleting_a_referenced_entity_is_refused_unless_its_referrer_goes_too() {
    let home = open(&RamDisk::new(), true);
    let (target, source) = referred(&home, (NORTH, NORTH));
    let refused = home.act(MAIN, |tx| tx.delete(target));
    assert!(crosses(&refused), "{refused:?}");
    let scope = home.act(MAIN, |tx| tx.scope_of(target)).unwrap().0;
    assert_eq!(scope, Some(NORTH));
    home.act(MAIN, |tx| {
        tx.delete(source)?;
        tx.delete(target)
    })
    .unwrap();
}

#[test]
fn moving_a_referenced_entity_to_another_partition_is_refused() {
    let home = open(&RamDisk::new(), true);
    let (target, _) = referred(&home, (NORTH, NORTH));
    let moved = home.act(MAIN, |tx| {
        tx.delete(target)?;
        tx.insert(target, 0, SOUTH)
    });
    assert!(crosses(&moved), "{moved:?}");
    let scope = home.act(MAIN, |tx| tx.scope_of(target)).unwrap().0;
    assert_eq!(scope, Some(NORTH));
}

#[test]
fn moving_an_unreferenced_entity_to_another_partition_is_lawful() {
    let home = open(&RamDisk::new(), true);
    let (_, source) = referred(&home, (NORTH, NORTH));
    home.act(MAIN, |tx| {
        tx.delete(source)?;
        tx.insert(source, 0, SOUTH)
    })
    .unwrap();
    let scope = home.act(MAIN, |tx| tx.scope_of(source)).unwrap().0;
    assert_eq!(scope, Some(SOUTH));
}

#[test]
fn a_branch_written_before_isolation_is_checked_when_it_reconciles() {
    let disk = RamDisk::new();
    let home = open(&disk, false);
    referred(&home, (SOUTH, NORTH));
    home.close(worth_relational::no_record).unwrap();
    drop(home);
    let home = open(&disk, true);
    let pending = home.reconciliation_status().unwrap().pending;
    assert_eq!(pending, vec![MAIN], "isolating an aspect is a new row rule");
    let refused = home.reconcile_branch(MAIN);
    assert!(crosses(&refused), "{refused:?}");
}
