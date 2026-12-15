//! What the row layout costs: every branch aspect of an entity shares one
//! tree entry beside its placement, a diff between two heads enters
//! O(k log N) tree nodes for `k` changed rows of `N` whatever the rows they
//! share, and taking a head allocates nothing while an edit to an
//! unindexed aspect allocates alike however many entities its cluster
//! holds. (An arena-indexed aspect also rewrites its cluster's arena; that
//! cost is the index's.) Run with `--release --nocapture` to read the
//! numbers.

use std::sync::atomic::AtomicUsize;
use std::sync::Arc;

use cad_graph_court::{
    allocations_during, clock, config, reader, schema, POINT, READER, READING, SCOPE, VERTEX,
};
use worth_home::Home;
use worth_id::EntityId;
use worth_relational::{ReadView, MAIN};
use worth_store::{RamDisk, RamMedia};
use worth_value::Value;

fn home() -> Home {
    let clock = clock();
    let home = Home::open(
        RamMedia::new(&RamDisk::new()),
        schema(Arc::new(AtomicUsize::new(0))),
        config(&clock),
    )
    .unwrap()
    .0;
    home.act(MAIN, reader).unwrap();
    home
}

fn head(home: &Home) -> ReadView {
    home.view(MAIN, READER, None).unwrap()
}

/// Creates `count` vertices in `cluster`, each with a point and a reading.
fn vertices(home: &Home, cluster: u64, count: i64) -> Vec<EntityId> {
    home.act(MAIN, |tx| {
        (0..count)
            .map(|at| {
                let vertex = tx.create(VERTEX, cluster, SCOPE)?;
                let point = vec![Value::Int(at), Value::Int(0), Value::Int(0)];
                tx.put(vertex, POINT, point)?;
                tx.put(vertex, READING, vec![Value::Int(at), Value::Int(1)])?;
                Ok(vertex)
            })
            .collect()
    })
    .unwrap()
    .0
}

/// Moves the point of each of `moved`, in one commit.
fn move_points(home: &Home, moved: &[EntityId], to: i64) {
    home.act(MAIN, |tx| {
        for vertex in moved {
            tx.put(
                *vertex,
                POINT,
                vec![Value::Int(to), Value::Int(2), Value::Int(3)],
            )?;
        }
        Ok(())
    })
    .unwrap();
}

#[test]
fn every_branch_aspect_of_an_entity_shares_one_tree_entry() {
    let home = home();
    let before = head(&home).row_entries();
    vertices(&home, 0, 1_000);
    let entries = head(&home).row_entries() - before;
    println!("tree entries for 1,000 vertices of three aspects each: {entries}");
    assert_eq!(
        entries, 2_000,
        "one bundle (presence, point, reading) and one placement per vertex"
    );
}

#[test]
fn a_diff_enters_logarithmically_many_nodes_whatever_the_rows_its_heads_share() {
    let home = home();
    let mut entered = Vec::new();
    for (cluster, count) in [(0, 1_000), (1, 15_000)] {
        let made = vertices(&home, cluster, count);
        for moved in [1_i64, 64] {
            let before = head(&home);
            let at = made.len() / 2;
            move_points(&home, &made[at..at + moved as usize], -moved);
            let view = head(&home);
            assert_eq!(view.diff_from(&before).unwrap().len() as i64, moved);
            entered.push((view.row_entries(), moved, view.nodes_entered()));
        }
    }
    println!("(tree entries, rows changed, nodes entered): {entered:?}");
    let [(_, _, small_one), _, (_, _, large_one), (_, _, large_many)] = entered[..] else {
        unreachable!("two sizes, two edits each")
    };
    assert!(
        large_one <= small_one + 4 && large_one <= 16,
        "one changed row of 32,000 entries enters one path down each tree: {entered:?}"
    );
    assert!(
        large_many <= 64 * large_one,
        "64 changed rows enter at most 64 such paths, never the tree: {entered:?}"
    );
}

#[test]
fn taking_a_head_allocates_nothing_and_an_edit_allocates_alike_at_any_size() {
    let home = home();
    let mut spent = Vec::new();
    for (cluster, count) in [(0, 15_000), (1, 1_000), (2, 1)] {
        let made = vertices(&home, cluster, count);
        let edited = made[made.len() / 2];
        move_points(&home, &[edited], 0);
        let view = head(&home);
        let (_, cloned) = allocations_during(|| view.revision(view.commit()).unwrap());
        let ((), edit) = allocations_during(|| move_points(&home, &[edited], 1));
        spent.push((count, cloned.count, edit.count));
    }
    println!("(cluster size, head clone allocations, edit allocations): {spent:?}");
    let [(_, large_clone, large), (_, _, _), (_, small_clone, small)] = spent[..] else {
        unreachable!("three sizes")
    };
    assert_eq!(
        (large_clone, small_clone),
        (0, 0),
        "a head is shared, not copied"
    );
    assert!(
        large <= small + 16,
        "an edit in a cluster of 15,000 allocates as one in a cluster of one: {spent:?}"
    );
}
