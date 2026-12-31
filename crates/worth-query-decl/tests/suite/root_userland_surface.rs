//! Every public root authoring contract works from `worth_query_decl` root
//! imports alone: zero `lowering::` imports and zero raw `Value`, `ValueKind`,
//! `FieldShape`, `EntityDecl`, `IndexProbe`, or `validate_summary`.

use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, Error, ExactSum, Hop,
    Landing, PathRule, ProgramDecl, RebacPolicy, Rights, ScopeRows, SpatialBox, Violation,
    WorthAction, WorthBoundRule, WorthBranch, WorthEntity, WorthExtractor, WorthIndex, WorthPolicy,
    WorthQuery, WorthReduction,
};

#[derive(WorthEntity)]
#[worth(name = "userland.doc")]
pub struct Doc {
    pub title: BoundedString<64>,
    #[worth(public_projection)]
    pub ready: bool,
    pub score: i64,
    #[worth(index(spatial, name = "userland.doc_boxes", handle = DocBoxes))]
    pub bounds: SpatialBox<2>,
}

#[derive(WorthEntity)]
#[worth(name = "userland.review")]
pub struct Review {
    #[worth(fk(name = "userland.covers", on_delete = block, handle = Covers))]
    pub doc: EntityRef<Doc>,
}

#[derive(WorthEntity)]
#[worth(name = "userland.note", disclosed_with = Doc)]
pub struct Note {
    pub doc: EntityRef<Doc>,
    pub score: i64,
}

#[derive(WorthIndex)]
#[worth(name = "userland.doc_by_score", on = Doc, ordered(score))]
pub struct DocByScore;

pub struct LowerWords;

impl WorthExtractor for LowerWords {
    const NAME: &'static str = "userland.lower_words";
    const VERSION: u16 = 1;
    type Key = BoundedString<64>;

    fn extract(content: &[u8]) -> Result<Vec<Self::Key>, Error> {
        let text = String::from_utf8_lossy(content).to_lowercase();
        text.split_whitespace().map(BoundedString::new).collect()
    }
}

#[derive(WorthIndex)]
#[worth(name = "userland.doc_terms", on = Doc, postings(title), extract = LowerWords)]
pub struct DocTerms;

#[derive(WorthBoundRule)]
#[worth(name = "userland.review_reads_doc", watch(Review), reads(Doc))]
pub struct ReviewReadRule;

#[worth_query_decl::invariant(name = "userland.nonneg_score", on = Doc, scope = changed)]
pub fn nonneg_score(rows: ScopeRows<'_, Doc>) -> Result<(), Violation> {
    for row in rows.iter() {
        if row.exists() && row.get(Doc::SCORE)? < 0 {
            return Err(Violation::new("score must be non-negative"));
        }
    }
    Ok(())
}

#[derive(WorthReduction)]
#[worth(name = "userland.total_note_score", on = Note, by = owner, leaf(SCORE), summary = ExactSum<i64>)]
pub struct TotalNoteScore;

#[worth_query_decl::gate(
    name = "userland.release_gate",
    on = Doc,
    scope = changed,
    reasons("not_ready")
)]
pub fn release_gate(_landing: &Landing, rows: ScopeRows<'_, Doc>) -> Result<(), Violation> {
    for row in rows.iter() {
        if row.exists() && !row.get(Doc::READY)? {
            return Err(Violation::new("doc is not ready").with_reason("not_ready"));
        }
    }
    Ok(())
}

#[derive(WorthPolicy)]
#[worth(name = "userland.release", gates(ReleaseGate))]
pub struct ReleasePolicy;

#[derive(WorthBranch)]
#[worth(name = "main", policy = ReleasePolicy)]
pub struct MainBranch;

#[derive(WorthAction)]
#[worth(name = "userland.write_doc", writes(Doc, Review, Note))]
pub struct WriteDoc;

#[derive(WorthQuery)]
#[worth(name = "userland.ready_docs", from = Doc, public, filter = "score >= 0")]
pub struct ReadyDocs;

worth_program! {
    pub struct UserlandApp;
    name: "userland.app",
    declare: [
        Doc, Review, Note,
        DocByScore, DocTerms, TotalNoteScore,
        ReadyDocs, WriteDoc,
        ReviewReadRule, NonnegScore,
        MainBranch, ReleasePolicy,
    ],
    authorization: BranchAuthorization::all_from(
        RebacPolicy::new()
            .inherit_through::<Covers>()
            .path(
                PathRule::allow(Rights::of(&[Ability::Read]))
                    .hop(Hop::out::<Covers>().when_eq(Doc::READY, true)),
            ),
    ),
}

#[test]
fn root_authoring_contracts_compile_and_validate_without_lowering_imports() {
    // ProgramDecl::of automatically validates MaxScore's summary laws.
    let program = ProgramDecl::of::<UserlandApp>().expect("root-only program assembles");
    assert!(program.entity("userland.doc").is_some());
    assert!(program.query_filter("userland.ready_docs").is_some());

    let tokens = LowerWords::extract(b"Hello WORTH").expect("typed extractor runs");
    assert_eq!(
        tokens,
        vec![
            BoundedString::new("hello").expect("bounded"),
            BoundedString::new("worth").expect("bounded"),
        ]
    );

    // Typed probes compile cleanly with zero raw Value or IndexProbe.
    let _exact = DocByScore::exact(42);
    let _pred = DocByScore::pred(10);
    let _succ = DocByScore::succ(10);
    let _terms = DocTerms::any([BoundedString::new("worth").expect("bounded")]);
    let _area = DocBoxes::overlapping(SpatialBox::new([0.0, 0.0], [1.0, 1.0]).expect("box"));
}
