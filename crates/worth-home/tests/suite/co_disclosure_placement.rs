//! The placement door of a class: an owner gets a cluster of its own, and
//! a child is placed in its owner's cluster and scope and related to it
//! in the same step, so rows made through it always meet the class laws.

use worth_id::EntityId;
use worth_relational::{Error, MAIN};
use worth_value::GraphBreach;

use super::co_disclosure_world::{World, CELL, LOOSE, SHEET, VALUE};
use super::fixture::SCOPE;

#[test]
fn mixed_authority_writes_reset_live_readers_once_for_both_new_and_newly_visible_children() {
    use super::co_disclosure_world::{int, HIDDEN};
    use super::fixture::{admit, principal};
    use worth_authz::{Ability, Grant, GrantTarget, Rights};

    let observe = |hidden_before: bool| {
        let world = World::new();
        let home = &world.home;
        let readers = [principal(1), principal(2)];
        for reader in readers {
            admit(home, reader, SCOPE, &[Ability::Read]);
        }
        let place = |tx: &mut worth_relational::Tx, scope| {
            let owner = tx.create_owner(SHEET, scope)?;
            let child = tx.create_child(CELL, owner)?;
            tx.put(child, VALUE, int(7))?;
            Ok::<_, Error>(owner)
        };
        let existing = hidden_before.then(|| world.act(|tx| place(tx, HIDDEN)));
        let streams = readers.map(|reader| home.subscribe(MAIN, reader).unwrap());
        let mut tx = home.begin(MAIN, None).unwrap();
        if let Some(owner) = existing {
            tx.move_scope(owner, SCOPE).unwrap();
        } else {
            place(&mut tx, SCOPE).unwrap();
        }
        // The first reader is outside the authority write's lanes. The
        // second already needs an interrupt for the grant itself.
        tx.set_principal(principal(3), true).unwrap();
        tx.grant(&Grant::allow(
            EntityId::new(worth_id::TableId::new(91), 900, 0),
            readers[1],
            Rights::of(&[Ability::ReadSensitive]),
            GrantTarget::Scope(SCOPE),
        ))
        .unwrap();
        home.commit(tx).into_result().unwrap();
        streams.map(|stream| {
            let continuous = stream.continuous_posture().unwrap().is_some();
            let frame = stream.poll().unwrap();
            (frame.lagged, frame.changes.len(), continuous)
        })
    };
    let moved = observe(true);
    assert_eq!(moved, [(1, 0, false); 2]);
    assert_eq!(observe(false), moved);
}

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
            Err(Error::ClassMoveLimit { entity, limit: 512 }) if entity == owner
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

#[test]
fn configured_class_and_ancestry_limits_refuse_before_returning_partial_results() {
    use super::co_disclosure_world::{tables, CELLS, HIDDEN};
    use super::fixture::{clock, config};
    use worth_relational::RelationalLimits;
    use worth_store::{RamDisk, RamMedia};

    let limits = RelationalLimits {
        history_visits: 0,
        class_move_children: 1,
        ..Default::default()
    };
    let schema = CELLS
        .declare(tables())
        .policy(CELLS.inherited(worth_authz::RebacPolicy::new()))
        .build()
        .unwrap();
    let home = worth_home::Home::open(
        RamMedia::new(&RamDisk::new()),
        schema,
        config(&clock()).relational_limits(limits),
    )
    .unwrap()
    .0;
    let start = home.branch(MAIN).unwrap().head();
    let (owner, _) = home
        .act(MAIN, |tx| {
            let owner = tx.create_owner(SHEET, SCOPE)?;
            tx.create_child(CELL, owner)?;
            tx.create_child(CELL, owner)?;
            Ok(owner)
        })
        .unwrap();
    home.checkpoint().unwrap();
    let mut tx = home.begin(MAIN, None).unwrap();
    assert!(
        matches!(tx.move_scope(owner, HIDDEN), Err(Error::ClassMoveLimit { limit: 1, entity }) if entity == owner)
    );
    assert_eq!(tx.scope_of(owner).unwrap(), Some(SCOPE));
    let head = home.branch(MAIN).unwrap().head();
    let graph = &tx.opening_root().graph;
    for error in [
        graph.advance(start, head).err(),
        graph.exclusive(head, start).err(),
    ] {
        assert_eq!(error.unwrap().spec().code, "MERGE_WALK_BUDGET_EXHAUSTED");
    }
}
