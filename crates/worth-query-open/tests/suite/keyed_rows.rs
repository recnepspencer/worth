//! A row inserted under a caller key has the identity its table, scope and
//! key derive: a reader reaches it by its key without a lookup, a second
//! insert of the key refuses instead of overwriting, and writers racing
//! for one key land one row.

mod disclosure;
mod lifecycle;

use std::sync::Barrier;

use worth_query_decl::{EntityRef, ScopeKey};
use worth_query_host::{Acted, Draft, Error, Run, Session, SnapshotRead};
use worth_relational::Error as Rel;
use worth_value::GraphBreach;

use super::fixture::{
    editor_home, part, principal, text, Cad, Edit, Hole, Part, PartsAtX, Supplier,
    EDITED_ELSEWHERE, EDITOR, SCOPE,
};

/// Runs `write` as one committed edit of `session`'s principal.
pub(super) fn edit<R>(
    session: &Session<Cad>,
    mut write: impl FnMut(&mut Draft<'_, Cad, Edit>) -> Result<R, Error>,
) -> Result<R, Error> {
    (session.act(Run::fresh(session.principal(), Edit {}), |draft, _| {
        write(draft)
    }))
    .and_then(Acted::executed)
    .map(|(answer, _)| answer)
}

/// `write` refused because the key it inserts names `entity` already, a
/// row its writer sees.
pub(super) fn taken<R: std::fmt::Debug>(write: Result<R, Error>, entity: EntityRef<Part>) {
    assert!(
        matches!(write.as_ref().map_err(worth_query_runtime::error_inner), Err(worth_query_runtime::ErrorInner::Relational(error))
            if matches!(**error, Rel::Law { law: GraphBreach::Uniqueness, entity: id } if id == entity.id())),
        "{write:?}"
    );
}

#[test]
fn a_keyed_row_is_the_one_its_key_names_and_readers_reach_it_by_key() {
    let (_home, editor) = editor_home();
    let bolt = edit(&editor, |w| w.insert_keyed(b"bolt", part("bolt", 7, 1))).unwrap();
    assert_eq!(bolt, EntityRef::<Part>::keyed(SCOPE, b"bolt"));
    let pin = editor.pin().unwrap();
    assert_eq!(
        pin.view(EntityRef::<Part>::keyed(SCOPE, b"bolt"))
            .unwrap()
            .x,
        7
    );
    assert_eq!(pin.query(PartsAtX { x: 7 }).unwrap().rows().len(), 1);
    let never = EntityRef::<Part>::keyed(SCOPE, b"nut");
    assert!(matches!(pin.view(never), Err(ref __e) if __e.not_found() == Some(never.id())));
}

#[test]
fn one_key_names_another_row_in_each_scope_and_each_key_another_row() {
    let (_home, editor) = editor_home();
    let [one, two] = EDITED_ELSEWHERE;
    let rows = edit(&editor, |w| {
        let first = w.in_scope(one).insert_keyed(b"bolt", part("bolt", 1, 0))?;
        let second = w.in_scope(two).insert_keyed(b"bolt", part("bolt", 2, 0))?;
        let other = w
            .in_scope(one)
            .insert_keyed(b"bolt2", part("bolt2", 3, 0))?;
        Ok([first, second, other])
    })
    .unwrap();
    let keys: [(ScopeKey, &[u8]); 3] = [(one, b"bolt"), (two, b"bolt"), (one, b"bolt2")];
    let pin = editor.pin().unwrap();
    for ((row, (scope, key)), x) in rows.iter().zip(keys).zip(1..) {
        assert_eq!(*row, EntityRef::keyed(scope, key));
        assert_eq!(pin.view(*row).unwrap().x, x);
    }
    assert!(rows[0] != rows[1] && rows[0] != rows[2] && rows[1] != rows[2]);
}

#[test]
fn a_taken_key_refuses_a_second_insert_and_keeps_its_row() {
    let (_home, editor) = editor_home();
    let bolt = edit(&editor, |w| w.insert_keyed(b"bolt", part("bolt", 1, 0))).unwrap();
    let head = editor.pin().unwrap().commit();
    taken(
        edit(&editor, |w| w.insert_keyed(b"bolt", part("bolt", 2, 0))),
        bolt,
    );
    // The attempt's own insert takes the key for the rest of the attempt.
    let twice = edit(&editor, |w| {
        w.insert_keyed(b"nut", part("nut", 3, 0))?;
        w.insert_keyed(b"nut", part("nut", 4, 0))
    });
    taken(twice, EntityRef::keyed(SCOPE, b"nut"));
    let pin = editor.pin().unwrap();
    assert_eq!(pin.commit(), head, "a refused insert commits nothing");
    assert_eq!(pin.view(bolt).unwrap().x, 1);
}

#[test]
fn an_ordered_stage_inserts_by_key_as_its_draft_does() {
    let (_home, editor) = editor_home();
    let rows = edit(&editor, |w| {
        let mut rows = Vec::new();
        w.edit_ordered(
            &[1_i64, 2],
            |_, x| Ok::<_, Error>(*x),
            |stage, x| {
                let key = format!("bolt{x}");
                rows.push(stage.insert_keyed(key.as_bytes(), part(&key, x, 0))?);
                Ok(())
            },
        )?;
        Ok(rows)
    })
    .unwrap();
    assert_eq!(
        rows,
        [b"bolt1", b"bolt2"].map(|key| EntityRef::keyed(SCOPE, key))
    );
    assert_eq!(editor.pin().unwrap().view(rows[1]).unwrap().x, 2);
}

#[test]
fn owned_principal_and_home_rows_are_never_inserted_by_key() {
    let (_home, editor) = editor_home();
    let owned = edit(&editor, |w| {
        w.insert_keyed(b"h", Hole { slot: 1, depth: 2 })
    });
    assert!(
        matches!(owned, Err(ref e) if e.code() == "HOST_UNSUPPORTED"),
        "{owned:?}"
    );
    let home_row = edit(&editor, |w| {
        w.insert_keyed(b"acme", Supplier { name: text("acme") })
    });
    assert!(home_row.is_err(), "{home_row:?}");
    let chart = super::fixture::org::chart();
    let principal_row = super::fixture::org::organize(&chart.hr, |w| {
        w.insert_keyed(b"eve", super::fixture::org::Employee { name: text("eve") })
    });
    assert!(
        matches!(principal_row, Err(ref e) if e.code() == "HOST_UNSUPPORTED"),
        "{principal_row:?}"
    );
}

#[test]
fn writers_racing_for_one_key_land_one_row() {
    let (home, editor) = editor_home();
    let rival = home.session(principal(&home, "rival", EDITOR)).unwrap();
    let barrier = Barrier::new(2);
    let race = |session: &Session<Cad>, x: i64| {
        let mut first = true;
        edit(session, |w| {
            let row = w.insert_keyed(b"bolt", part("bolt", x, 0))?;
            if std::mem::take(&mut first) {
                barrier.wait();
            }
            Ok(row)
        })
    };
    let results = std::thread::scope(|scope| {
        let other = scope.spawn(|| race(&rival, 2));
        [race(&editor, 1), other.join().unwrap()]
    });
    let bolt = EntityRef::<Part>::keyed(SCOPE, b"bolt");
    let landed: Vec<_> = results.iter().filter(|result| result.is_ok()).collect();
    assert_eq!(landed.len(), 1, "{results:?}");
    let [lost] = results
        .into_iter()
        .filter(Result::is_err)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    taken(lost, bolt);
    let x = editor.pin().unwrap().view(bolt).unwrap().x;
    assert!(x == 1 || x == 2);
}
