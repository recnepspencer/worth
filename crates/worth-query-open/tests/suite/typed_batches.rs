//! Flat batches write typed rows, keep owned rows under their parent, add
//! to counters, enforce declared invariants and record each commit.

use worth_query_decl::lowering::DisclosedField;
use worth_query_decl::lowering::Value;
use worth_query_host::{Acted, Run, SnapshotRead};
use worth_query_ops::OpsSessionExt;

use super::fixture::{editor_home, part, text, Edit, Hole, Part, Vault, SCOPE};

#[test]
fn batch_inserts_updates_and_reads_back_typed_rows() {
    let (_home, session) = editor_home();
    let (bracket, committed) = session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.summary("add bracket");
            w.insert(part("bracket", 3, 4))
        })
        .and_then(Acted::executed)
        .unwrap();
    assert!(committed.commit().is_some());
    session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.set(bracket, Part::Y, 9)
        })
        .and_then(Acted::executed)
        .unwrap();
    session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.add(bracket, Part::REVISIONS, 2)
        })
        .and_then(Acted::executed)
        .unwrap();
    session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.add(bracket, Part::REVISIONS, 3)
        })
        .and_then(Acted::executed)
        .unwrap();
    let read = session.pin().unwrap().view(bracket).unwrap();
    assert_eq!(
        (read.name.as_str(), read.x, read.y, read.revisions.total()),
        ("bracket", 3, 9, 5)
    );
}

#[test]
fn owned_rows_are_checked_by_the_drill_budget_invariant() {
    let (_home, session) = editor_home();
    let (plate, _) = session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.insert(part("plate", 1, 1))
        })
        .and_then(Acted::executed)
        .unwrap();
    session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.insert_owned(plate, Hole { slot: 1, depth: 60 })
        })
        .and_then(Acted::executed)
        .unwrap();
    let refused = session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.insert_owned(plate, Hole { slot: 2, depth: 50 })
        })
        .and_then(Acted::executed);
    match refused {
        Err(ref e) if e.invariant().is_some() => {
            let v = e.invariant().unwrap();
            assert_eq!(v.rule(), "cad.drill_budget");
            assert!(v.message().contains("110"), "{}", v.message());
        }
        other => panic!(
            "expected the invariant to refuse, got {:?}",
            other.map(|_| ())
        ),
    }
    session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.insert_owned(plate, Hole { slot: 2, depth: 40 })
        })
        .and_then(Acted::executed)
        .unwrap();
}

#[test]
fn commit_info_reports_parent_timestamp_actor_and_summary() {
    let (home, session) = editor_home();
    let parent = session.pin().unwrap().commit();
    let (_, committed) = session
        .act(Run::fresh(session.principal(), Edit {}), |w, _| {
            w.summary("add bracket");
            w.insert(part("bracket", 3, 4))
        })
        .and_then(Acted::executed)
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
    assert_eq!(info.summary(), "add bracket");
}

#[test]
fn partition_and_table_invariants_read_every_row_of_their_real_scope() {
    let (_home, editor) = editor_home();
    let other = worth_query_decl::ScopeKey::__from_raw_storage(1);
    let vault = |scope, label: &str| {
        let row = || Vault {
            label: text(label),
            pin: None,
            drawing: None,
        };
        editor
            .act(Run::fresh(editor.principal(), Edit {}), |w, _| {
                w.in_scope(scope).insert(row())
            })
            .and_then(Acted::executed)
            .map(|_| ())
    };
    vault(SCOPE, "a").unwrap();
    vault(SCOPE, "b").unwrap();
    let crowded = vault(SCOPE, "c");
    assert!(
        matches!(
            &crowded,
            Err(__e) if __e.invariant().map(|v| v.rule()) == Some("cad.two_vaults_per_scope")
        ),
        "{crowded:?}"
    );
    vault(other, "c").unwrap();
    let over = vault(worth_query_decl::ScopeKey::__from_raw_storage(2), "d");
    assert!(
        matches!(
            &over,
            Err(__e) if __e.invariant().map(|v| v.rule()) == Some("cad.vault_ceiling")
        ),
        "{over:?}"
    );
}
