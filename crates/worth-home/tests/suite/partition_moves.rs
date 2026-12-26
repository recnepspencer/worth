//! Moving an entity between partitions needs the write right in the one it
//! leaves and in the one it enters, for a direct write and for a merge.

use worth_authz::{Ability, RebacPolicy, RowRef};
use worth_home::{CommitOutcome, Home};
use worth_id::{EntityId, ScopeKey};
use worth_relational::{Error, Tx, WatchFootprint, MAIN};
use worth_value::Value;

use super::fixture::{
    admit, as_actor, clock, home, on, open, principal, schema_under, shared_main_with_fork, text,
    told, LABEL, NODE, SCOPE,
};

/// A partition no actor here holds a grant on.
const FORBIDDEN: ScopeKey = ScopeKey::__from_raw_storage(2);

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
    let mut tx = home.begin(MAIN, Some(writer.into())).unwrap();
    move_to(&mut tx, node, SCOPE).unwrap();
    let outcome = home.commit(tx);
    assert!(
        matches!(outcome, CommitOutcome::ProvenNoEffect(Error::Authz(_))),
        "{outcome:?}"
    );
    assert_eq!(label_on_main(&home, node), None);
    let mut own = home.begin(MAIN, Some(writer.into())).unwrap();
    let mine = own.create(NODE, 0, SCOPE).unwrap();
    move_to(&mut own, mine, SCOPE).unwrap();
    assert!(
        home.commit(own).is_committed(),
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

#[test]
fn a_scope_move_tells_only_the_visible_reference_once_even_with_no_cell_edit() {
    let home = open(
        &worth_store::RamDisk::new(),
        schema_under(RebacPolicy::new()),
        &clock(),
    );
    let reader = principal(61);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let node = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
    relabel_in(&home, node, SCOPE, "same");
    let whole = home.subscribe(MAIN, reader).unwrap();
    let presence = home.subscribe(MAIN, reader).unwrap();
    presence.narrow(WatchFootprint::new().table(NODE)).unwrap();
    let hits = home
        .subscribe_range(MAIN, reader, LABEL, 1, (1, 1))
        .unwrap();
    let misses = home
        .subscribe_range(MAIN, reader, LABEL, 1, (2, 2))
        .unwrap();
    for scope in [FORBIDDEN, ScopeKey::__from_raw_storage(3), SCOPE] {
        relabel_in(&home, node, scope, "same");
        for watch in [&whole, &presence, &hits] {
            let (changes, lag) = told(watch);
            assert_eq!(lag, 0);
            if scope == ScopeKey::__from_raw_storage(3) {
                assert!(changes.is_empty());
            } else {
                assert_eq!(changes.len(), 1);
                assert_eq!(changes[0].rows, [RowRef::new(node, SCOPE)]);
            }
        }
        assert_eq!(told(&misses), (Vec::new(), 0));
    }
}

/// What a reader of `SCOPE` sees change of `node`'s label from `before` to
/// the head: `(was shown, is shown)` per diff.
fn label_diff(
    home: &Home,
    reader: EntityId,
    before: &worth_relational::ReadView,
    node: EntityId,
) -> Vec<(Option<Vec<Value>>, Option<Vec<Value>>)> {
    let now = home.view(MAIN, reader, None).unwrap();
    let shown = |row: Option<worth_authz::DisclosedRow>| {
        row.map(|row| {
            (row.fields().iter())
                .map(|field| match field {
                    worth_authz::DisclosedField::Value(value) => value.clone(),
                    other => panic!("an open label field is shown whole, not {other:?}"),
                })
                .collect()
        })
    };
    (now.diff_from(before).unwrap().into_iter())
        .filter(|diff| diff.entity == node && diff.aspect == LABEL)
        .map(|diff| (shown(diff.before), shown(diff.after)))
        .collect()
}

fn relabel_in(home: &Home, node: EntityId, scope: ScopeKey, label: &str) {
    home.act(MAIN, |tx| {
        tx.delete(node)?;
        tx.insert(node, 0, scope)?;
        tx.put(node, LABEL, vec![text(label), Value::Int(1)])
    })
    .unwrap();
}

#[test]
fn a_diff_never_shows_a_row_from_the_partition_it_left_under_the_one_it_entered() {
    let home = home();
    let reader = principal(61);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let node = home
        .act(MAIN, |tx| tx.create(NODE, 0, FORBIDDEN))
        .unwrap()
        .0;
    relabel_in(&home, node, FORBIDDEN, "classified");
    let before = home.view(MAIN, reader, None).unwrap();
    relabel_in(&home, node, SCOPE, "declassified");
    assert_eq!(
        label_diff(&home, reader, &before, node),
        [(None, Some(vec![text("declassified"), Value::Int(1)]))],
        "the label it held where the reader may not look is never told"
    );
}

#[test]
fn a_diff_tells_a_row_that_moved_out_of_sight_as_gone() {
    let home = home();
    let reader = principal(61);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let node = home.act(MAIN, |tx| tx.create(NODE, 0, SCOPE)).unwrap().0;
    relabel_in(&home, node, SCOPE, "open");
    let before = home.view(MAIN, reader, None).unwrap();
    relabel_in(&home, node, FORBIDDEN, "open");
    assert_eq!(
        label_diff(&home, reader, &before, node),
        [(Some(vec![text("open"), Value::Int(1)]), None)],
    );
}

#[test]
fn a_diff_tells_an_unchanged_row_that_moved_into_sight_as_new() {
    let home = home();
    let reader = principal(61);
    admit(&home, reader, SCOPE, &[Ability::Read]);
    let node = home
        .act(MAIN, |tx| tx.create(NODE, 0, FORBIDDEN))
        .unwrap()
        .0;
    relabel_in(&home, node, FORBIDDEN, "same");
    let before = home.view(MAIN, reader, None).unwrap();
    relabel_in(&home, node, SCOPE, "same");
    assert_eq!(
        label_diff(&home, reader, &before, node),
        [(None, Some(vec![text("same"), Value::Int(1)]))],
    );
}
