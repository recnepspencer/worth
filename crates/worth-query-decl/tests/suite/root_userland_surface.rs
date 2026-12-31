//! Every public root authoring contract works from `worth_query_decl` root
//! imports alone, without reaching into `worth_query_decl::lowering`.

use worth_query_decl::{
    validate_summary, worth_program, BoundedString, BranchAuthorization, BranchGateDecl,
    BranchPolicyDecl, EntityDecl, EntityRef, Error, ExpressionProfile, FieldShape, Follow,
    FollowPath, IndexProbe, InvariantScope, Landing, ProgramDecl, ProjectedRow, PublicationEdit,
    PublicationEdits, RebacPolicy, RefOrigin, RuleDecl, Scope, ScopeRows, Value, ValueKind,
    Violation, Watch, WorthAction, WorthBinaryValue, WorthBoundChangeRule, WorthBranch,
    WorthBranchPolicy, WorthEntity, WorthExtractor, WorthGate, WorthManagedIndex,
    WorthMultikeyIndex, WorthQuery, WorthRelation, WorthRule, WorthSummary,
};

#[derive(WorthEntity)]
#[worth(name = "userland.doc")]
pub struct Doc {
    pub title: BoundedString<64>,
    #[worth(public_projection)]
    pub ready: bool,
    pub score: i64,
}

#[derive(WorthEntity)]
#[worth(name = "userland.review")]
pub struct Review {
    #[worth(link = Covers)]
    pub doc: EntityRef<Doc>,
}

#[derive(WorthRelation)]
#[worth(name = "userland.covers", from = Review, to = Doc, max_out = 1, on_delete = block)]
pub struct Covers;

#[derive(WorthManagedIndex)]
#[worth(name = "userland.doc_by_score", on = Doc, ordered(score))]
pub struct DocByScore;

pub struct LowerWords;

impl WorthExtractor for LowerWords {
    const NAME: &'static str = "userland.lower_words";
    const VERSION: u16 = 1;
    const KEY: FieldShape = FieldShape::stored(ValueKind::Text);

    fn extract(content: &[u8]) -> Result<Vec<Value>, Error> {
        let text = String::from_utf8_lossy(content).to_lowercase();
        Ok(text
            .split_whitespace()
            .map(|word| Value::text(word.to_owned()))
            .collect())
    }
}

#[derive(WorthMultikeyIndex)]
#[worth(name = "userland.doc_terms", on = Doc, postings(title), extract = LowerWords)]
pub struct DocTerms;

pub struct ReviewReadRule;

impl WorthBoundChangeRule for ReviewReadRule {
    const NAME: &'static str = "userland.review_reads_doc";
    const WATCH: &'static [Watch] = &[Watch::rows::<Review>()];
    const READS: &'static [EntityDecl] = &[Doc::ENTITY];
}

impl WorthRule for ReviewReadRule {
    const RULE: RuleDecl = RuleDecl::bound_changes::<Self>();
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "userland.max_score", version = 1)]
pub struct MaxScore(i64);

impl WorthSummary for MaxScore {
    const MAX_WIRE_BYTES: usize = 16;

    fn empty() -> Self {
        Self(i64::MIN)
    }

    fn combine(&self, later: &Self) -> Self {
        Self(self.0.max(later.0))
    }

    fn samples() -> Vec<Self> {
        vec![Self(i64::MIN), Self(-1), Self(0), Self(7), Self(i64::MAX)]
    }
}

fn whole_table(_: &Landing) -> InvariantScope {
    InvariantScope::Table
}

fn projected_ready(doc: &ProjectedRow<'_, Doc>) -> Result<bool, Error> {
    doc.get(Doc::READY)
}

fn has_release_pin(edits: &PublicationEdits) -> bool {
    edits.iter().any(|edit| {
        matches!(
            edit,
            PublicationEdit::Pin {
                origin: RefOrigin::LandedCommit,
                ..
            }
        )
    })
}

pub struct ReleaseGate;

impl WorthGate for ReleaseGate {
    const NAME: &'static str = "userland.release_gate";
    const REASONS: &'static [&'static str] = &["not_ready", "unpinned"];
    type Entity = Review;
    const FOLLOWS: &'static [Follow<Review>] = &[FollowPath::targets::<Covers>().follow()];

    fn prepare_scope(_: &Landing) -> Scope<Review> {
        Scope::changed()
    }

    fn check(
        landing: &Landing,
        scope: &Scope<Review>,
        rows: ScopeRows<'_, Review>,
    ) -> Result<(), Violation> {
        if scope.select() == InvariantScope::Changed && !has_release_pin(&landing.edits) {
            return Err(Violation::new("missing release pin").with_reason("unpinned"));
        }
        let path = FollowPath::targets::<Covers>();
        for row in rows.iter() {
            for doc in row.projected(path)?.iter() {
                if !projected_ready(&doc)? {
                    return Err(Violation::new("doc is not ready").with_reason("not_ready"));
                }
            }
        }
        Ok(())
    }
}

const POSITIVE_SCORE: BranchGateDecl =
    BranchGateDecl::expression::<Doc>("userland.positive_score", whole_table, "score >= 0");
const RELEASE_GATE: BranchGateDecl = BranchGateDecl::of::<ReleaseGate>();

pub struct ReleasePolicy;

impl WorthBranchPolicy for ReleasePolicy {
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("userland.release", &[POSITIVE_SCORE, RELEASE_GATE], &[]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = ReleasePolicy)]
pub struct MainBranch;

#[derive(WorthAction)]
#[worth(name = "userland.write_doc", writes(Doc, Review, Covers))]
pub struct WriteDoc {}

const BATCH: ExpressionProfile = ExpressionProfile::engineering();

#[derive(WorthQuery)]
#[worth(
    name = "userland.batch_docs",
    from = Doc,
    public,
    filter = "score >= 0",
    filter_profile = BATCH
)]
pub struct BatchDocs {}

#[derive(WorthQuery)]
#[worth(
    name = "userland.inline_profile_docs",
    from = Doc,
    public,
    filter = "score >= 0",
    filter_profile = ExpressionProfile::engineering()
)]
pub struct InlineProfileDocs {}

worth_program! {
    pub struct UserlandApp;
    name: "userland.app",
    entities: [Doc, Review],
    relations: [Covers],
    indexes: [DocByScore, DocTerms],
    queries: [BatchDocs, InlineProfileDocs],
    actions: [WriteDoc],
    rules: [ReviewReadRule],
    branches: [MainBranch],
    policies: [ReleasePolicy],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn root_authoring_contracts_compile_and_validate_without_lowering_imports() {
    let program = ProgramDecl::of::<UserlandApp>().expect("root-only program assembles");
    assert!(program.entity("userland.doc").is_some());
    assert!(program.query_filter("userland.batch_docs").is_some());
    assert!(program
        .query_filter("userland.inline_profile_docs")
        .is_some());

    assert_eq!(LowerWords::KEY.kind(), ValueKind::Text);
    let tokens = LowerWords::extract(b"Hello WORTH").expect("extractor runs");
    assert_eq!(tokens, vec![Value::text("hello"), Value::text("worth")]);

    let exact = IndexProbe::Exact(Value::Int(42));
    let pred = IndexProbe::pred(vec![Value::Int(10)]);
    let succ = IndexProbe::succ(vec![Value::Int(10)]);
    assert!(matches!(exact, IndexProbe::Exact(Value::Int(42))));
    assert!(matches!(pred, IndexProbe::Predecessor { .. }));
    assert!(matches!(succ, IndexProbe::Successor { .. }));

    assert_eq!(ReviewReadRule::READS, &[Doc::ENTITY]);
    validate_summary::<MaxScore>().expect("root-only summary validates");
}
