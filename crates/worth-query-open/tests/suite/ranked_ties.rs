//! A BM25 index whose equal scores break by a declared field decides which
//! of the rows tied at its limit make the cut by that field, never by the
//! order the ranking happened to visit them in. A zero limit is refused
//! with or without a tie-break.

use worth_query_decl::lowering::{WorthIndex, WorthRow};
use worth_query_decl::{
    lowering::IndexDecl, lowering::IndexKind, lowering::RankOrder, worth_program, BoundedString,
    BranchAuthorization, RebacPolicy, WorthEntity,
};
use worth_query_host::{Acted, Draft, Error, Run, Session, SnapshotRead};
use worth_query_open::{RamDisk, RamMedia};

use super::fixture::{config, principal, text, EDITOR};

#[derive(WorthEntity)]
#[worth(name = "tie.note")]
pub struct Note {
    pub body: BoundedString<32>,
    pub priority: i64,
}

/// BM25 over `body`; equal scores by `priority`, ascending.
pub struct ByRelevanceThenPriority;

impl worth_query_decl::__macro::WorthDeclaration for ByRelevanceThenPriority {
    type Kind = worth_query_decl::lowering::Index;
    type Binding = worth_query_decl::__macro::ManualBound;
    const ENTRY: worth_query_decl::__macro::ProgramEntry =
        worth_query_decl::__macro::ProgramEntry::Index(<Self as WorthIndex>::INDEX);
}

impl WorthIndex for ByRelevanceThenPriority {
    type On = Note;
    type Probe = worth_query_decl::lowering::NoProbe;
    const INDEX: IndexDecl = IndexDecl::new(
        "tie.by_relevance_then_priority",
        <Note as WorthRow>::ROW_NAME,
        IndexKind::Bm25 {
            fields: &[0],
            extractor: None,
            rank: RankOrder::RelevanceThen { field: 1 },
        },
    );
    fn lower_probe(
        probe: Self::Probe,
    ) -> Result<worth_query_decl::lowering::RawIndexProbe, worth_query_decl::Error> {
        match probe {}
    }
}

/// BM25 over `body`, by relevance alone.
pub struct ByRelevance;

impl worth_query_decl::__macro::WorthDeclaration for ByRelevance {
    type Kind = worth_query_decl::lowering::Index;
    type Binding = worth_query_decl::__macro::ManualBound;
    const ENTRY: worth_query_decl::__macro::ProgramEntry =
        worth_query_decl::__macro::ProgramEntry::Index(<Self as WorthIndex>::INDEX);
}

impl WorthIndex for ByRelevance {
    type On = Note;
    type Probe = worth_query_decl::lowering::NoProbe;
    const INDEX: IndexDecl = IndexDecl::new(
        "tie.by_relevance",
        <Note as WorthRow>::ROW_NAME,
        IndexKind::Bm25 {
            fields: &[0],
            extractor: None,
            rank: RankOrder::Relevance,
        },
    );
    fn lower_probe(
        probe: Self::Probe,
    ) -> Result<worth_query_decl::lowering::RawIndexProbe, worth_query_decl::Error> {
        match probe {}
    }
}

#[worth_query_host::action(name = "tie.jot", writes(Note))]
pub fn jot_notes(
    w: &mut Draft<'_, Ties, JotNotes>,
    priorities: worth_query_decl::BoundedVec<i64, 4096>,
) -> Result<(), Error> {
    for priority in priorities.as_slice().iter().cloned() {
        w.insert(Note {
            body: text("gear"),
            priority,
        })?;
    }
    Ok(())
}

worth_program! {
    pub struct Ties;
    name: "tie.core",


    declare: [ByRelevanceThenPriority, ByRelevance, Note, JotNotes],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// An editor who wrote equally relevant notes of `priorities`, in order.
fn noted(priorities: &[i64]) -> Session<Ties> {
    let home = worth_query_open::HomeBuilder::<Ties>::new(RamMedia::new(&RamDisk::new()), config())
        .open()
        .unwrap()
        .0;
    let editor = home.session(principal(&home, "editor", EDITOR)).unwrap();
    editor
        .act(Run::fresh(JotNotes {
            priorities: worth_query_decl::BoundedVec::new(priorities.to_vec()).unwrap(),
        }))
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
}

#[test]
fn a_zero_limit_is_refused_alike_with_or_without_a_tie_break() {
    let editor = noted(&[3, 1]);
    let pin = editor.pin().unwrap();
    let code = |refused: worth_query_host::Error| refused.spec().code;
    let tied = pin.search::<ByRelevanceThenPriority>(&["gear"], 0);
    let plain = pin.search::<ByRelevance>(&["gear"], 0);
    let (tied, plain) = (tied.map(|_| ()), plain.map(|_| ()));
    assert!(plain.is_err(), "{plain:?}");
    assert_eq!(tied.map_err(code), plain.map_err(code));
}
