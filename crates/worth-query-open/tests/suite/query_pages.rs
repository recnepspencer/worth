//! Declared queries choose their index, page by authenticated keyset
//! cursors, refuse forged, tampered and foreign cursors, and disclose
//! every page afresh.

use worth_query_host::{Acted, Cursor, CursorRefusal, Error, GrantTarget, Run, SnapshotRead};
use worth_query_ops::OpsQueryPageExt;

use worth_query_ops::PinnedSnapshotOpsExt;
use worth_query_ops::QueryPlan;

use super::fixture::{
    editor_home, entrant, grant, text, CadOp, CadOps, Costly, EditCad, PartsAtX, PartsByName,
    SCOPE, VIEWER,
};

fn names<E>(page: &worth_query_host::QueryPage<E>) -> Vec<i64>
where
    E: worth_query_decl::lowering::WorthRow,
{
    page.rows()
        .iter()
        .map(|row| row.entity().slot() as i64)
        .collect()
}

#[test]
fn equality_parameter_on_an_indexed_field_runs_on_the_index() {
    let (_home, session) = editor_home();
    session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: [("a", 1, 3), ("b", 1, 1), ("c", 2, 2), ("d", 1, 2)]
                    .into_iter()
                    .map(|(name, x, y)| CadOp::InsertPart {
                        scope: None,
                        name: text(name),
                        x,
                        y,
                        cost: None,
                        notes: None,
                    })
                    .collect(),
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let first = session.pin().unwrap().query(PartsAtX { x: 1 }).unwrap();
    assert_eq!(
        first.plan(),
        QueryPlan::Ordered {
            index: "cad.parts_by_x"
        }
    );
    let ys: Vec<i64> = first
        .rows()
        .iter()
        .map(|row| {
            row.value(super::fixture::Part::Y)
                .unwrap()
                .present()
                .unwrap()
        })
        .collect();
    assert_eq!(ys, [1, 2]);
    let second = session
        .pin()
        .unwrap()
        .query_with(
            PartsAtX { x: 1 },
            worth_query_host::QueryOptions::After(first.next().expect("a second page")),
        )
        .unwrap();
    let ys: Vec<i64> = second
        .rows()
        .iter()
        .map(|row| {
            row.value(super::fixture::Part::Y)
                .unwrap()
                .present()
                .unwrap()
        })
        .collect();
    assert_eq!(ys, [3]);
    assert!(second.next().is_none());
    let scanned = session
        .pin()
        .unwrap()
        .query(Costly { at_least: 20 })
        .unwrap();
    assert_eq!(scanned.plan(), QueryPlan::Scan);
    assert_eq!(scanned.rows().len(), 1);
    let _ = names(&scanned);
}

#[test]
fn forged_tampered_and_foreign_cursors_are_refused() {
    let (_home, session) = editor_home();
    session
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: ["a", "b", "c"]
                    .into_iter()
                    .map(|name| CadOp::InsertPart {
                        scope: None,
                        name: text(name),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    })
                    .collect(),
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let page = session.pin().unwrap().query(PartsAtX { x: 1 }).unwrap();
    let cursor = page.next().unwrap().clone();
    let mut tampered = cursor.as_bytes().to_vec();
    tampered[40] ^= 1;
    let refusal = |result: Result<worth_query_host::QueryPage<_>, Error>| match result {
        Err(ref e) if e.cursor_refusal().is_some() => e.cursor_refusal().unwrap(),
        other => panic!("expected a cursor refusal, got {:?}", other.map(|_| ())),
    };
    assert_eq!(
        refusal(session.pin().unwrap().query_with(
            PartsAtX { x: 1 },
            worth_query_host::QueryOptions::After(&Cursor::from_bytes(tampered))
        )),
        CursorRefusal::Forged
    );
    assert_eq!(
        refusal(session.pin().unwrap().query_with(
            PartsAtX { x: 1 },
            worth_query_host::QueryOptions::After(&Cursor::from_bytes(vec![1, 2, 3]))
        )),
        CursorRefusal::Malformed
    );
    assert_eq!(
        refusal(session.pin().unwrap().query_with(
            PartsAtX { x: 2 },
            worth_query_host::QueryOptions::After(&cursor)
        )),
        CursorRefusal::Foreign
    );
    assert_eq!(
        refusal(
            session
                .pin()
                .unwrap()
                .query_with(PartsByName, worth_query_host::QueryOptions::After(&cursor))
        ),
        CursorRefusal::Foreign
    );
}

#[test]
fn revocation_between_pages_applies_to_the_next_page() {
    let (home, editor) = editor_home();
    editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: ["a", "b", "c", "d"]
                    .into_iter()
                    .map(|name| CadOp::InsertPart {
                        scope: None,
                        name: text(name),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    })
                    .collect(),
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    // Rows, and entry to the branch: the public query needs no other
    // right on the branch itself.
    let who = entrant(&home, "viewer");
    grant(&home, ("viewer", who), VIEWER, GrantTarget::Scope(SCOPE));
    let viewer = home.session(who).unwrap();
    let first = viewer.pin().unwrap().query(PartsByName).unwrap();
    assert_eq!(first.rows().len(), 2);
    (home
        .govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"viewer"),
            )
        })
        .map(|_| ()))
    .unwrap();
    let second = viewer
        .pin()
        .unwrap()
        .query_with(
            PartsByName,
            worth_query_host::QueryOptions::After(first.next().unwrap()),
        )
        .unwrap();
    assert!(
        second.rows().is_empty(),
        "a revoked reader sees no further rows"
    );
    assert!(second.next().is_none());
}

#[test]
fn bm25_search_ranks_only_rows_the_reader_may_see() {
    let (home, editor) = editor_home();
    editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: vec![
                    CadOp::InsertPart {
                        scope: None,
                        name: text("gear"),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: Some(text("gear gear tooth")),
                    },
                    CadOp::InsertPart {
                        scope: None,
                        name: text("rail"),
                        x: 2,
                        y: 2,
                        cost: None,
                        notes: None,
                    },
                ],
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let hits = editor
        .pin()
        .unwrap()
        .search::<super::fixture::PartNotes>(&["gear"], 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(
        hits[0]
            .row()
            .value(super::fixture::Part::NAME)
            .unwrap()
            .present()
            .unwrap()
            .as_str(),
        "gear"
    );
    let steel = editor
        .pin()
        .unwrap()
        .search::<super::fixture::PartNotes>(&["steel"], 10)
        .unwrap();
    assert_eq!(steel.len(), 1, "the gear's notes no longer mention steel");
    let stranger = home.session(entrant(&home, "stranger")).unwrap();
    assert!(stranger
        .pin()
        .unwrap()
        .search::<super::fixture::PartNotes>(&["gear"], 10)
        .unwrap()
        .is_empty());
}

#[test]
fn a_scan_and_a_ranked_search_each_project_three_matches_once() {
    let (_home, editor) = editor_home();
    editor
        .act(Run::fresh(EditCad {
            batch: CadOps {
                ops: ["a", "b", "c"]
                    .into_iter()
                    .map(|name| CadOp::InsertPart {
                        scope: None,
                        name: text(name),
                        x: 1,
                        y: 1,
                        cost: None,
                        notes: None,
                    })
                    .collect(),
            },
        }))
        .and_then(Acted::executed)
        .unwrap();
    let scan = editor.pin().unwrap();
    let page = scan.query(Costly { at_least: 10 }).unwrap();
    assert_eq!(page.plan(), QueryPlan::Scan);
    assert_eq!((page.rows().len(), scan.rows_projected()), (3, 3));

    let search = editor.pin().unwrap();
    let hits = search
        .search::<super::fixture::PartNotes>(&["steel"], 3)
        .unwrap();
    assert_eq!((hits.len(), search.rows_projected()), (3, 3));
}
