//! Moving an entity between partitions needs the write right in the one it
//! leaves and in the one it enters, for a direct write and for a merge.

use worth_authz::Ability;
use worth_id::{EntityId, ScopeKey};
use worth_relational::{CommitOutcome, Error, Home, Tx, MAIN};
use worth_value::Value;

use super::fixture::{
    admit, as_actor, home, on, principal, shared_main_with_fork, text, LABEL, NODE, SCOPE,
};

/// A partition no actor here holds a grant on.
const FORBIDDEN: ScopeKey = ScopeKey::new(2);

/// Deletes `node` and re-creates it, labelled, in `scope`.
fn move_to(tx: &mut Tx, node: EntityId, scope: ScopeKey) -> Result<(), Error> {
    tx.delete(node)?;
    tx.insert(node, 0, scope)?;
    tx.put(node, LABEL, vec![text("moved"), Value::Int(1)])
}

fn label_on_main(home: &Home, node: EntityId) -> Option<Vec<Value>> {
    home.begin(MAIN, None).unwrap().get(node, LABEL).unwrap()
}

#[test]
fn a_write_cannot_move_an_entity_out_of_a_forbidden_partition() {
    let home = home();
    let writer = principal(60);
    admit(&home, writer, SCOPE, &[Ability::Read, Ability::Write]);
    let node = home
        .act(MAIN, |tx| tx.create(NODE, 0, FORBIDDEN))
        .unwrap()
        .0;
    let mut tx = home.begin(MAIN, Some(writer)).unwrap();
    move_to(&mut tx, node, SCOPE).unwrap();
    let outcome = home.commit(tx, None);
    assert!(
        matches!(outcome, CommitOutcome::ProvenNoEffect(Error::Authz(_))),
        "{outcome:?}"
    );
    assert_eq!(label_on_main(&home, node), None);
    let mut own = home.begin(MAIN, Some(writer)).unwrap();
    let mine = own.create(NODE, 0, SCOPE).unwrap();
    move_to(&mut own, mine, SCOPE).unwrap();
    assert!(
        home.commit(own, None).is_committed(),
        "a move within the writer's partition is admitted"
    );
}

#[test]
fn a_merge_cannot_move_an_entity_into_a_forbidden_partition() {
    // Unmoved, `MAIN` fast-forwards; moved, the merge is a merge commit.
    for target_moved in [false, true] {
        let home = home();
        let node = on(&home, MAIN, "kept");
        let fork = shared_main_with_fork(&home);
        if target_moved {
            on(&home, MAIN, "ours");
        }
        home.act(fork, |tx| move_to(tx, node, FORBIDDEN)).unwrap();
        let refused = home.merge_branch(MAIN, fork, &as_actor(), None);
        assert!(
            matches!(refused, Err(Error::Authz(_))),
            "target moved: {target_moved}: {refused:?}"
        );
        assert_eq!(
            label_on_main(&home, node),
            Some(vec![text("kept"), Value::Int(1)])
        );
    }
}
