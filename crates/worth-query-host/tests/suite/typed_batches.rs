//! Flat batches write typed rows, keep owned rows under their parent, add
//! to counters, enforce declared invariants and record each commit.

use worth_query_host::{DisclosedField, Error, ReadAccess, Value};

use super::fixture::{editor_home, part, text, Hole, Part, Vault, SCOPE};

#[test]
fn batch_inserts_updates_and_reads_back_typed_rows() {
    let (_home, session) = editor_home();
    let (bracket, committed) = session
        .batch()
        .unwrap()
        .summary("add bracket")
        .run(|w| w.insert(part("bracket", 3, 4)))
        .unwrap();
    assert!(committed.commit().is_some());
    session
        .batch()
        .unwrap()
        .run(|w| w.set(bracket, Part::Y, 9))
        .unwrap();
    session
        .batch()
        .unwrap()
        .run(|w| w.add(bracket, Part::REVISIONS, 2))
        .unwrap();
    session
        .batch()
        .unwrap()
        .run(|w| w.add(bracket, Part::REVISIONS, 3))
        .unwrap();
    let read = session.get(bracket).unwrap();
    assert_eq!(
        (read.name.as_str(), read.x, read.y, read.revisions.total()),
        ("bracket", 3, 9, 5)
    );
}

#[test]
fn owned_rows_are_checked_by_the_drill_budget_invariant() {
    let (_home, session) = editor_home();
    let (plate, _) = session
        .batch()
        .unwrap()
        .run(|w| w.insert(part("plate", 1, 1)))
        .unwrap();
    session
        .batch()
        .unwrap()
        .run(|w| w.insert_owned(plate, Hole { slot: 1, depth: 60 }))
        .unwrap();
    let refused = session
        .batch()
        .unwrap()
        .run(|w| w.insert_owned(plate, Hole { slot: 2, depth: 50 }));
    match refused {
        Err(Error::Invariant { rule, message }) => {
            assert_eq!(rule, "cad.drill_budget");
            assert!(message.contains("110"), "{message}");
        }
        other => panic!(
            "expected the invariant to refuse, got {:?}",
            other.map(|_| ())
        ),
    }
    session
        .batch()
        .unwrap()
        .run(|w| w.insert_owned(plate, Hole { slot: 2, depth: 40 }))
        .unwrap();
}

#[test]
fn commit_info_reports_parent_timestamp_actor_and_summary() {
    let (home, session) = editor_home();
    let parent = session.pin().unwrap().commit();
    let (_, committed) = session
        .batch()
        .unwrap()
        .summary("add bracket")
        .run(|w| w.insert(part("bracket", 3, 4)))
        .unwrap();
    let info = session
        .commit_info(committed.commit().unwrap())
        .unwrap()
        .expect("the batch recorded its commit");
    assert_eq!(info.parents(), &[parent]);
    assert_eq!(info.timestamp(), home.clock().unwrap());
    assert_eq!(
        info.actor(),
        &DisclosedField::Value(Value::Entity(session.principal()))
    );
    assert_eq!(
        info.summary(),
        &DisclosedField::Value(Value::Text("add bracket".into()))
    );
}

#[test]
fn partition_and_table_invariants_read_every_row_of_their_real_scope() {
    let (_home, editor) = editor_home();
    let other = worth_query_host::ScopeKey::new(1);
    let vault = |scope, label: &str| {
        let row = || Vault {
            label: text(label),
            pin: None,
            drawing: None,
        };
        (editor.batch().unwrap())
            .run(|w| w.in_scope(scope).insert(row()))
            .map(|_| ())
    };
    vault(SCOPE, "a").unwrap();
    vault(SCOPE, "b").unwrap();
    let crowded = vault(SCOPE, "c");
    assert!(
        matches!(
            &crowded,
            Err(Error::Invariant {
                rule: "cad.two_vaults_per_scope",
                ..
            })
        ),
        "{crowded:?}"
    );
    vault(other, "c").unwrap();
    let over = vault(worth_query_host::ScopeKey::new(2), "d");
    assert!(
        matches!(
            &over,
            Err(Error::Invariant {
                rule: "cad.vault_ceiling",
                ..
            })
        ),
        "{over:?}"
    );
}
