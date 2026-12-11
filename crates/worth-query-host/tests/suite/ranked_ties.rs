//! A BM25 index whose equal scores break by a declared field decides which
//! of the rows tied at its limit make the cut by that field, never by the
//! order the ranking happened to visit them in.

use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, IndexDecl, IndexKind, RankOrder,
    RebacPolicy, WorthAction, WorthIndex, WorthRow, WorthSchema,
};
use worth_query_host::{Acted, Home, RamDisk, RamMedia, Run, Session};

use super::fixture::{config, principal, text, EDITOR};

#[derive(WorthSchema)]
#[worth(entity = "tie.note")]
pub struct Note {
    pub body: BoundedString<32>,
    pub priority: i64,
}

/// BM25 over `body`; equal scores by `priority`, ascending.
pub struct ByRelevanceThenPriority;

impl WorthIndex for ByRelevanceThenPriority {
    type On = Note;
    const INDEX: IndexDecl = IndexDecl::new(
        "tie.by_relevance_then_priority",
        <Note as WorthRow>::NAME,
        IndexKind::Bm25 {
            fields: &[0],
            extractor: None,
            rank: RankOrder::RelevanceThen { field: 1 },
        },
    );
}

#[derive(WorthAction)]
#[worth(action = "tie.jot", writes(Note))]
pub struct Jot {}

worth_program! {
    pub struct Ties;
    name: "tie.core",
    entities: [Note],
    indexes: [ByRelevanceThenPriority],
    actions: [Jot],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// An editor who wrote equally relevant notes of `priorities`, in order.
fn noted(priorities: &[i64]) -> Session<Ties> {
    let home = Home::<Ties>::open(RamMedia::new(&RamDisk::new()), config())
        .unwrap()
        .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    editor
        .act::<Jot, _>(Run::Fresh, editor.principal(), None, |w| {
            for &priority in priorities {
                w.insert(Note {
                    body: text("gear"),
                    priority,
                })?;
            }
            Ok(())
        })
        .and_then(Acted::executed)
        .unwrap();
    editor
}

/// The priorities of the `limit` best notes for "gear".
fn best(editor: &Session<Ties>, limit: usize) -> Vec<i64> {
    let hits = editor
        .pin()
        .unwrap()
        .search::<ByRelevanceThenPriority>(&["gear"], limit)
        .unwrap();
    hits.iter()
        .map(|hit| hit.row().value(Note::PRIORITY).unwrap().present().unwrap())
        .collect()
}

#[test]
fn rows_tied_at_the_limit_make_the_cut_by_the_declared_field() {
    let editor = noted(&[3, 1, 4, 2]);
    assert_eq!(best(&editor, 1), [1]);
    assert_eq!(best(&editor, 2), [1, 2]);
    assert_eq!(best(&editor, 4), [1, 2, 3, 4]);
    assert_eq!(best(&editor, 9), [1, 2, 3, 4]);
    assert!(best(&editor, 0).is_empty());
}
