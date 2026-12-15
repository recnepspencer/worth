//! The placement door of a class: an owner gets a cluster of its own, and
//! a child is placed in its owner's cluster and scope and related to it
//! in the same step, so rows made through it always meet the class laws.

use worth_id::EntityId;
use worth_relational::{Error, MAIN};
use worth_value::GraphBreach;

use super::co_disclosure_world::{World, CELL, LOOSE, SHEET, VALUE};
use super::fixture::SCOPE;

#[test]
fn owners_get_clusters_of_their_own_and_children_join_them() {
    let world = World::new();
    // Many sheets at once: were two to share a cluster, the class laws
    // would refuse the commit.
    let sheets = world.act(|tx| {
        let mut sheets = Vec::new();
        for value in 0..32 {
            let sheet = tx.create_owner(SHEET, SCOPE)?;
            let cell = tx.create_child(CELL, sheet)?;
            tx.put(cell, VALUE, vec![worth_value::Value::Int(value)])?;
            sheets.push(sheet);
        }
        Ok(sheets)
    });
    let present = world.home.act(MAIN, |tx| {
        let present = (sheets.iter()).map(|sheet| tx.exists(*sheet));
        present.collect::<Result<Vec<_>, _>>()
    });
    assert!(present.unwrap().0.into_iter().all(|present| present));
}

#[test]
fn the_placement_door_refuses_rows_of_no_class_and_children_of_another_table() {
    let world = World::new();
    let sheet = world.act(|tx| tx.create_owner(SHEET, SCOPE));
    let refused = |action: &dyn Fn(&mut worth_relational::Tx) -> Result<(), Error>| {
        let acted = world.home.act(MAIN, |tx| action(tx));
        matches!(acted, Err(Error::Schema(_)))
    };
    assert!(refused(&|tx| tx.create_owner(LOOSE, SCOPE).map(drop)));
    assert!(refused(&|tx| tx.create_owner(CELL, SCOPE).map(drop)));
    assert!(refused(&|tx| tx.create_child(SHEET, sheet).map(drop)));
    assert!(refused(&|tx| tx.create_child(LOOSE, sheet).map(drop)));
}

#[test]
fn the_class_move_bound_includes_the_last_child_and_refuses_one_more_atomically() {
    use super::co_disclosure_world::HIDDEN;
    let world = World::new();
    let (owner, mut children) = world.act(|tx| {
        let owner = tx.create_owner(SHEET, SCOPE)?;
        let children = (0..512)
            .map(|_| tx.create_child(CELL, owner))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((owner, children))
    });
    world.act(|tx| tx.move_scope(owner, HIDDEN));
    children.push(world.act(|tx| tx.create_child(CELL, owner)));
    world.act(|tx| {
        assert!(matches!(
            tx.move_scope(owner, SCOPE),
            Err(Error::Law { law: worth_value::GraphBreach::Cardinality, entity }) if entity == owner
        ));
        for member in children.into_iter().chain([owner]) {
            assert_eq!(tx.scope_of(member)?, Some(HIDDEN));
        }
        Ok(())
    });
}

#[test]
fn a_key_inserted_again_without_an_audience_refuses_as_taken() {
    let world = World::new();
    let sheet = world.act(|tx| tx.insert_keyed(SHEET, SCOPE, b"plan"));
    assert_eq!(sheet, EntityId::keyed(SHEET, SCOPE, b"plan"));
    // A keyed owner takes the cluster its identity derives, as any owner.
    world.act(|tx| tx.create_child(CELL, sheet).map(drop));
    let loose = world.act(|tx| tx.insert_keyed(LOOSE, SCOPE, b"plan"));
    for (table, entity) in [(SHEET, sheet), (LOOSE, loose)] {
        let again = world
            .home
            .act(MAIN, |tx| tx.insert_keyed(table, SCOPE, b"plan"));
        assert!(
            matches!(again, Err(Error::Law { law: GraphBreach::Uniqueness, entity: id }) if id == entity),
            "{again:?}"
        );
    }
    let child = world
        .home
        .act(MAIN, |tx| tx.insert_keyed(CELL, SCOPE, b"plan"));
    assert!(matches!(child, Err(Error::Schema(_))), "{child:?}");
}
