//! The placement door of a class: an owner gets a cluster of its own, and
//! a child is placed in its owner's cluster and scope and related to it
//! in the same step, so rows made through it always meet the class laws.

use worth_relational::{Error, MAIN};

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
