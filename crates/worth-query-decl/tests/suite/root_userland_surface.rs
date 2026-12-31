//! Every public root authoring contract works from `worth_query_decl` root
//! imports alone: zero `lowering::` or `__macro` imports and zero raw `Value`,
//! `ValueKind`, `FieldShape`, `EntityDecl`, `IndexProbe`, or `validate_summary`.

use std::num::NonZeroU8;
use worth_query_decl::{
    worth_program, Ability, ApprovalClause, AuthChallengePolicy, BoundedString,
    BranchAuthorization, Detailed, EntityRef, Error, ExactSum, ExpressionProfile, FollowPath,
    FormulaField, Hop, Landing, PathRule, ProducerRefusal, ProgramDecl, PublicationEdit,
    QuorumExpr, RebacPolicy, ReductionLeaf, Rights, RuleId, ScopeRows, SpatialBox, Violation,
    WorthAction, WorthApprovalCase, WorthBinaryValue, WorthBoundInvariant, WorthBoundRule,
    WorthBranch, WorthEffect, WorthEntity, WorthExtractor, WorthIndex, WorthPolicy, WorthProducer,
    WorthQuery, WorthReduction, WorthRelation, WorthScalar, WorthShared, WorthSummary,
};

#[derive(Clone, Debug, Eq, PartialEq, ProducerRefusal)]
#[worth(name = "userland.unpriced")]
#[repr(u8)]
pub enum Unpriced {
    #[worth(say = "price feed unavailable")]
    MissingFeed = 1,
}

fn doc_code_rule(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, WorthScalar)]
#[worth(name = "userland.doc_code", max = 32, check = doc_code_rule)]
pub struct DocCode(BoundedString<32>);

#[derive(WorthEntity)]
#[worth(name = "userland.doc")]
pub struct Doc {
    #[worth(index(ordered, name = "userland.doc_by_code", handle = DocByCode))]
    pub code: DocCode,
    pub title: BoundedString<64>,
    #[worth(public_projection)]
    pub ready: bool,
    pub score: i64,
    pub fee_formula: FormulaField<i64>,
    #[worth(index(spatial, name = "userland.doc_boxes", handle = DocBoxes))]
    pub bounds: SpatialBox<2>,
}

#[derive(WorthEntity)]
#[worth(name = "userland.review")]
pub struct Review {
    #[worth(fk(name = "userland.covers", on_delete = block, handle = Covers))]
    pub doc: EntityRef<Doc>,
    #[worth(public_projection)]
    pub approved: bool,
}

#[derive(WorthEntity)]
#[worth(name = "userland.note", disclosed_with = Doc)]
pub struct Note {
    pub doc: EntityRef<Doc>,
    pub score: i64,
}

#[derive(WorthEntity)]
#[worth(name = "userland.tag")]
pub struct Tag {
    pub label: BoundedString<32>,
}

#[derive(WorthRelation)]
#[worth(name = "userland.tagged", from = Doc, to = Tag)]
pub struct Tagged;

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

#[derive(Clone, Debug, WorthBinaryValue, WorthEffect)]
#[worth(name = "userland.audit_ping", destination = 7, operation = 1)]
pub struct AuditPing {
    pub ticket: u64,
}

#[derive(Clone, Debug, WorthBinaryValue, WorthShared)]
#[worth(name = "userland.shared_score", output = Option<u64>, version = 1)]
pub struct SharedScore {
    pub scores: Vec<u64>,
}

#[derive(WorthProducer)]
#[worth(
    name = "userland.doc_rating",
    subject = Doc,
    output = u64,
    shares(SharedScore),
    reads(Doc::SCORE)
)]
pub struct DocRating;

#[derive(WorthBoundRule)]
#[worth(name = "userland.review_reads_doc", watch(Review), reads(Doc))]
pub struct ReviewReadRule;

const REVIEW_TO_TAG: FollowPath<Review, Tag> =
    FollowPath::targets::<Covers>().then_targets::<Tagged>();

#[derive(WorthBoundInvariant)]
#[worth(
    name = "userland.bound_doc_cap",
    on = Doc,
    scope = table,
    follows(sources(Covers))
)]
pub struct BoundDocCap;

#[worth_query_decl::invariant(
    name = "userland.nonneg_score",
    on = Doc,
    scope = changed,
    follows(sources(Covers), path(sources(Covers), targets(Covers)))
)]
pub fn nonneg_score(rows: ScopeRows<'_, Doc>) -> Result<(), Violation> {
    let incoming = FollowPath::sources::<Covers>();
    let roundtrip = FollowPath::sources::<Covers>().then_targets::<Covers>();
    for row in rows.iter() {
        if row.exists() && row.get(Doc::SCORE)? < 0 {
            return Err(Violation::new("score must be non-negative"));
        }
        let _ = row.reached(incoming)?;
        let _ = row.reached(roundtrip)?;
    }
    Ok(())
}

#[worth_query_decl::invariant(
    name = "userland.review_tags",
    on = Review,
    scope = own_row,
    follows(path = REVIEW_TO_TAG)
)]
pub fn review_tags(rows: ScopeRows<'_, Review>) -> Result<(), Violation> {
    for row in rows.iter() {
        let _ = row.reached(REVIEW_TO_TAG)?;
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "userland.max_note")]
pub struct MaxNote {
    pub present: bool,
    pub best: i64,
}

impl WorthSummary for MaxNote {
    const MAX_WIRE_BYTES: usize = 16;

    fn empty() -> Self {
        Self {
            present: false,
            best: i64::MIN,
        }
    }

    fn combine(&self, other: &Self) -> Self {
        match (self.present, other.present) {
            (false, _) => other.clone(),
            (_, false) => self.clone(),
            (true, true) => Self {
                present: true,
                best: self.best.max(other.best),
            },
        }
    }

    fn samples() -> Vec<Self> {
        vec![
            Self::empty(),
            Self {
                present: true,
                best: -5,
            },
            Self {
                present: true,
                best: 12,
            },
        ]
    }
}

impl ReductionLeaf<i64> for MaxNote {
    fn leaf(value: i64) -> Self {
        Self {
            present: true,
            best: value,
        }
    }
}

#[derive(WorthReduction)]
#[worth(name = "userland.total_note_score", on = Note, by = owner, leaf(SCORE), summary = ExactSum<i64>)]
pub struct TotalNoteScore;

#[derive(WorthReduction)]
#[worth(name = "userland.max_note_score", on = Note, by = owner, leaf(SCORE), summary = MaxNote)]
pub struct MaxNoteScore;

#[worth_query_decl::gate(
    name = "userland.release_gate",
    on = Doc,
    scope = changed,
    reasons("not_ready"),
    follows(sources(Covers))
)]
pub fn release_gate(landing: &Landing, rows: ScopeRows<'_, Doc>) -> Result<(), Violation> {
    let reviews = FollowPath::sources::<Covers>();
    for edit in landing.edits.iter() {
        match edit {
            PublicationEdit::Pin { .. }
            | PublicationEdit::Tag { .. }
            | PublicationEdit::Share { .. }
            | PublicationEdit::CloseMergedSource { .. } => {}
        }
    }
    for row in rows.iter() {
        if row.exists() && !row.get(Doc::READY)? {
            return Err(Violation::new("doc is not ready").with_reason("not_ready"));
        }
        let _ = row.projected(reviews)?;
    }
    Ok(())
}

#[derive(WorthPolicy)]
#[worth(name = "userland.release", gates(ReleaseGate))]
pub struct ReleasePolicy;

#[derive(WorthBranch)]
#[worth(name = "main", policy = ReleasePolicy)]
pub struct MainBranch;

const DUAL_QUORUM: QuorumExpr = QuorumExpr::AllDistinct(&[
    ApprovalClause::ability(NonZeroU8::MIN, Ability::Approve, true),
    ApprovalClause::ability(NonZeroU8::MIN, Ability::Write, true),
]);

#[derive(WorthEntity)]
#[worth(name = "userland.write_doc_case_row")]
pub struct WriteDocCaseRow {
    pub score: i64,
}

#[derive(WorthApprovalCase)]
#[worth(
    name = "userland.write_doc_case",
    subject = Doc,
    reads(Doc::SCORE),
    output = WriteDocCaseRow
)]
pub struct WriteDocCase;

#[derive(WorthAction)]
#[worth(
    name = "userland.write_doc",
    subject = doc,
    writes(Doc, Review, Note, Tag),
    quorum = DUAL_QUORUM,
    approves = WriteDocCase
)]
pub struct WriteDoc {
    pub doc: EntityRef<Doc>,
}

const ENGINEERING: ExpressionProfile = ExpressionProfile::engineering();

#[derive(WorthQuery)]
#[worth(
    name = "userland.ready_docs",
    from = Doc,
    public,
    filter = "score >= 0",
    filter_profile = ENGINEERING
)]
pub struct ReadyDocs;

worth_program! {
    pub struct UserlandApp;
    name: "userland.app",
    declare: [
        Doc, Review, Note, Tag, Tagged, WriteDocCaseRow,
        DocByScore, DocTerms, TotalNoteScore, MaxNoteScore,
        AuditPing, SharedScore, DocRating,
        ReadyDocs, WriteDoc,
        ReviewReadRule, BoundDocCap, NonnegScore, ReviewTags,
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
    // ProgramDecl::of automatically validates both ExactSum and MaxNote summary laws.
    let program = ProgramDecl::of::<UserlandApp>().expect("root-only program assembles");
    assert!(program.entity("userland.doc").is_some());
    assert!(program.query_filter("userland.ready_docs").is_some());
    assert_eq!(RuleId::new(73), RuleId::new(73));

    // Restored root consumer contract types: AuthChallengePolicy, FormulaField, Detailed.
    let _fresh_auth = AuthChallengePolicy::new(60_000_000).single_use();
    let formula: FormulaField<i64> = FormulaField::new("score * 2");
    assert_eq!(formula.source(), "score * 2");
    let computed: Detailed<i64, Unpriced> = Detailed::Computed(42);
    let failed: Detailed<i64, Unpriced> = Detailed::Failed(Unpriced::MissingFeed);
    assert_ne!(computed, failed);

    let tokens = LowerWords::extract(b"Hello WORTH").expect("typed extractor runs");
    assert_eq!(
        tokens,
        vec![
            BoundedString::new("hello").expect("bounded"),
            BoundedString::new("worth").expect("bounded"),
        ]
    );

    // Typed probes compile cleanly with zero raw Value or IndexProbe.
    let _by_code = DocByCode::exact(DocCode::new("DOC-01").expect("valid doc code"));
    let _exact = DocByScore::exact(42);
    let _pred = DocByScore::pred(10);
    let _succ = DocByScore::succ(10);
    let _terms = DocTerms::any([BoundedString::new("worth").expect("bounded")]);
    let _area = DocBoxes::overlapping(SpatialBox::new([0.0, 0.0], [1.0, 1.0]).expect("box"));
}
