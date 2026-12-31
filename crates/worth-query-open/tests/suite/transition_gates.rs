//! Gates that judge a movement itself, over only the rows it changes: an
//! approved document never returns to draft, nor is deleted, on a commit
//! or a merge, yet a revert or an undo may take its approval back; and a
//! document is
//! approved only by another principal than the one its own row names as
//! its submitter. Twin worlds that differ only in sensitive data refuse
//! alike, including any declared rule tag (S8).

use worth_query_decl::lowering::{
    BranchGateDecl, BranchPolicyDecl, InvariantScope, WorthBranchPolicy, WorthGate,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, Landing, Principal,
    RebacPolicy, RefMove, Scope, ScopeRows, Violation, WorthBranch, WorthEntity,
};
use worth_query_host::{
    Acted, Draft, Error, GrantTarget, Home, InstalledAction, RefusalKind, Run, Session,
    SnapshotRead, MAIN,
};
use worth_query_ops::OpsSessionBranchesExt;

use super::fixture::{config, grant, text, SCOPE};

#[derive(WorthEntity)]
#[worth(name = "review.doc")]
pub struct Doc {
    pub title: BoundedString<32>,
    pub state: i64,
    pub submitted_by: Principal,
    #[worth(sensitive)]
    pub budget: i64,
}

const SUBMITTED: i64 = 1;
const APPROVED: i64 = 2;
const DRAFT: i64 = 0;

/// An approved document stays approved, and stands, unless a revert or an
/// undo takes the approval back.
pub struct StaysApproved;

impl WorthGate for StaysApproved {
    const NAME: &'static str = "review.stays_approved";
    const REASONS: &'static [&'static str] = &["reopen", "delete"];
    type Entity = Doc;

    fn prepare_scope(_: &Landing) -> Scope<Doc> {
        Scope::changed()
    }

    fn check(landing: &Landing, _: &Scope<Doc>, docs: ScopeRows<'_, Doc>) -> Result<(), Violation> {
        if matches!(landing.movement, RefMove::Revert | RefMove::Rewind) {
            return Ok(());
        }
        for doc in docs.iter() {
            let was = doc.before()?.map(|was| was.get(Doc::STATE)).transpose()?;
            let now = doc.exists().then(|| doc.get(Doc::STATE)).transpose()?;
            if was == Some(APPROVED) && now != Some(APPROVED) {
                let rule = if now.is_some() { "reopen" } else { "delete" };
                return Err(Violation::new("an approved document stays approved").with_reason(rule));
            }
        }
        Ok(())
    }
}

/// No principal approves a document it submitted.
pub struct FourEyes;

impl WorthGate for FourEyes {
    const NAME: &'static str = "review.four_eyes";
    const REASONS: &'static [&'static str] = &["budget"];
    type Entity = Doc;

    fn prepare_scope(_: &Landing) -> Scope<Doc> {
        Scope::changed()
    }

    fn check(landing: &Landing, _: &Scope<Doc>, docs: ScopeRows<'_, Doc>) -> Result<(), Violation> {
        // A deletion approves nothing.
        for doc in docs.iter().filter(|doc| doc.exists()) {
            let was = doc.before()?.map(|was| was.get(Doc::STATE)).transpose()?;
            if doc.get(Doc::STATE)? == 3 && doc.get(Doc::BUDGET)? > 0 {
                return Err(Violation::with_subject("budget", doc.id()));
            }
            let approves = doc.get(Doc::STATE)? == APPROVED && was != Some(APPROVED);
            if approves && landing.actor == Some(doc.get(Doc::SUBMITTED_BY)?) {
                return Err(
                    Violation::new("its submitter approves a document").with_reason("unlisted")
                );
            }
        }
        Ok(())
    }
}

const STAYS: BranchGateDecl = BranchGateDecl::of::<StaysApproved>();
const FOUR_EYES: BranchGateDecl = BranchGateDecl::of::<FourEyes>();

fn changed(_: &Landing) -> InvariantScope {
    InvariantScope::Changed
}

/// Every document a movement leaves has a known state; one it deletes
/// stands nowhere to hold one.
const KNOWN: BranchGateDecl =
    BranchGateDecl::expression::<Doc>("review.known_state", changed, "state >= 0");

pub struct Reviewed;

impl ::worth_query_decl::__macro::WorthDeclaration for Reviewed {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Reviewed {
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("review.reviewed", &[STAYS, FOUR_EYES, KNOWN], &[]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Reviewed)]
pub struct Main;

#[worth_query_host::action(name = "review.insert_doc", writes(Doc))]
pub fn insert_doc(
    w: &mut Draft<'_, Reviews, InsertDoc>,
    title: BoundedString<32>,
    state: i64,
    submitted_by: Principal,
    budget: i64,
) -> Result<EntityRef<Doc>, Error> {
    w.insert(Doc {
        title,
        state,
        submitted_by,
        budget,
    })
}

#[worth_query_host::action(name = "review.set_doc_state", writes(Doc))]
pub fn set_doc_state(
    w: &mut Draft<'_, Reviews, SetDocState>,
    doc: EntityRef<Doc>,
    state: i64,
) -> Result<(), Error> {
    w.set(doc, Doc::STATE, state)
}

#[worth_query_host::action(name = "review.set_doc_title", writes(Doc))]
pub fn set_doc_title(
    w: &mut Draft<'_, Reviews, SetDocTitle>,
    doc: EntityRef<Doc>,
    title: BoundedString<32>,
) -> Result<(), Error> {
    w.set(doc, Doc::TITLE, title)
}

#[worth_query_host::action(name = "review.delete_doc", writes(Doc))]
pub fn delete_doc(w: &mut Draft<'_, Reviews, DeleteDoc>, doc: EntityRef<Doc>) -> Result<(), Error> {
    w.delete(doc)
}

worth_program! {
    pub struct Reviews;
    name: "review",


    declare: [Reviewed, Main, Doc, InsertDoc, SetDocState, SetDocTitle, DeleteDoc],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Writes rows and merges, but never reads a sensitive field.
const AUTHOR: &[Ability] = &[Ability::Read, Ability::Write, Ability::Merge];
const AUDITOR: &[Ability] = &[Ability::Read, Ability::ReadSensitive, Ability::Write];

fn home() -> Home<Reviews> {
    let media = worth_query_open::RamMedia::new(&worth_query_open::RamDisk::new());
    worth_query_open::HomeBuilder::<Reviews>::new(media, config())
        .open()
        .unwrap()
        .0
}

fn member(home: &Home<Reviews>, name: &str, abilities: &[Ability]) -> Session<Reviews> {
    let who = home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))
        .unwrap()
        .0;
    grant(home, (name, who), abilities, GrantTarget::Scope(SCOPE));
    let main = format!("{name}@main");
    grant(home, (&main, who), abilities, GrantTarget::Branch(MAIN));
    home.session(who).unwrap()
}

fn act<A>(session: &Session<Reviews>, input: A) -> Result<A::Output, Error>
where
    Reviews: worth_query_decl::lowering::Declares<worth_query_decl::lowering::Action, A>,
    A: InstalledAction<Reviews, Refusal = Error>
        + worth_query_decl::lowering::WorthAction<Basis = worth_query_decl::lowering::Latest>,
{
    session
        .act(Run::fresh(input))
        .and_then(Acted::executed)
        .map(|(answer, _)| answer)
}

/// A document `session` submits, with a sensitive budget the author
/// never reads.
fn submit(session: &Session<Reviews>, budget: i64) -> EntityRef<Doc> {
    let submitted_by = Principal::new(session.principal()).unwrap();
    act(
        session,
        InsertDoc {
            title: text("spec"),
            state: SUBMITTED,
            submitted_by,
            budget,
        },
    )
    .unwrap()
}

fn set_state(session: &Session<Reviews>, doc: EntityRef<Doc>, state: i64) -> Result<(), Error> {
    act(session, SetDocState { doc, state })
}

/// The complete public refusal, including any declared reason.
fn refused_by<T: std::fmt::Debug>(outcome: Result<T, Error>, gate: BranchGateDecl) -> String {
    let refusal = outcome.map(drop).unwrap_err();
    assert_eq!(
        (refusal.kind(), refusal.gate().map(|g| g.gate())),
        (RefusalKind::Gate, Some(gate.id())),
        "{refusal:?}"
    );
    let spec = refusal.spec();
    assert_eq!(spec.code, "REL_GATE_REFUSED");
    if gate.id() == FOUR_EYES.id() {
        assert_eq!(spec.gate_reason, None);
    }
    format!("{refusal} | {refusal:?} | {spec:?}")
}

#[test]
fn an_approval_is_taken_back_only_by_a_revert_or_an_undo() {
    let home = home();
    let (alice, bob) = (member(&home, "alice", AUTHOR), member(&home, "bob", AUTHOR));
    let doc = submit(&alice, 10);
    set_state(&bob, doc, APPROVED).unwrap();
    let approval = bob.pin().unwrap().commit();
    let reopen = set_state(&alice, doc, DRAFT).unwrap_err();
    assert_eq!(reopen.gate().map(|g| g.gate()), Some(STAYS.id()));
    assert_eq!(reopen.spec().gate_reason, Some("reopen"));
    // A title edit leaves the state as it stood: the gate lets it land.
    act(
        &alice,
        SetDocTitle {
            doc,
            title: text("spec v2"),
        },
    )
    .unwrap();
    let feature = alice.branches().create("feature").unwrap();
    alice.branches().switch(feature).unwrap();
    set_state(&alice, doc, DRAFT).unwrap();
    alice.branches().switch(MAIN).unwrap();
    let merged = (alice.branches()).merge_branch(feature, None, None);
    refused_by(merged, STAYS);
    let b = alice.branches();
    let original = alice.pin().unwrap().commit();
    let policy = b.protection(feature).unwrap();
    let merged = b
        .ref_transaction()
        .unwrap()
        .pin(
            "release",
            worth_query_decl::lowering::RefOrigin::LandedCommit,
        )
        .tag(1, None, worth_query_decl::lowering::RefOrigin::LandedCommit)
        .protect(
            feature,
            worth_query_decl::BranchProtection::open().forbid_direct_writes(),
        )
        .merge(feature, None, None);
    refused_by(merged, STAYS);
    assert_eq!(original, alice.pin().unwrap().commit());
    assert!(b.lookup("release").is_err());
    assert_eq!(b.tag(MAIN, 1).unwrap(), None);
    assert_eq!(b.protection(feature).unwrap(), policy);
    alice.branches().revert_commit(approval).unwrap();
    assert_eq!(alice.pin().unwrap().view(doc).unwrap().state, SUBMITTED);
    set_state(&bob, doc, APPROVED).unwrap();
    bob.history().undo(&bob.branch_head().unwrap()).unwrap();
    assert_eq!(bob.pin().unwrap().view(doc).unwrap().state, SUBMITTED);
}

#[test]
fn an_approved_document_is_deleted_only_by_an_undo() {
    let home = home();
    let (alice, bob) = (member(&home, "alice", AUTHOR), member(&home, "bob", AUTHOR));
    let doc = submit(&alice, 10);
    set_state(&bob, doc, APPROVED).unwrap();
    let deletion = act(&alice, DeleteDoc { doc }).unwrap_err();
    assert_eq!(deletion.gate().map(|g| g.gate()), Some(STAYS.id()));
    assert_eq!(deletion.spec().gate_reason, Some("delete"));
    assert!(alice.pin().unwrap().exists(doc).unwrap());
    // A document never approved is deleted freely, by every gate.
    let unapproved = submit(&alice, 10);
    act(&alice, DeleteDoc { doc: unapproved }).unwrap();
    // Alice files a document Bob submitted, approved; her undo deletes it.
    let filed = act(
        &alice,
        InsertDoc {
            title: text("filed"),
            state: APPROVED,
            submitted_by: Principal::new(bob.principal()).unwrap(),
            budget: 0,
        },
    )
    .unwrap();
    alice.history().undo(&alice.branch_head().unwrap()).unwrap();
    assert!(!alice.pin().unwrap().exists(filed).unwrap());
}

#[test]
fn a_document_is_approved_only_by_another_than_its_submitter() {
    let home = home();
    let (alice, bob) = (member(&home, "alice", AUTHOR), member(&home, "bob", AUTHOR));
    let doc = submit(&alice, 10);
    refused_by(set_state(&alice, doc, APPROVED), FOUR_EYES);
    set_state(&bob, doc, APPROVED).unwrap();
    // Approved already: the submitter's later edit approves nothing.
    act(
        &alice,
        SetDocTitle {
            doc,
            title: text("spec v2"),
        },
    )
    .unwrap();
    // Bob's own submission, approved by alice, lands.
    let own = submit(&bob, 10);
    set_state(&alice, own, APPROVED).unwrap();
}

/// Alice's refused self-approval and refused reopen, in a world where an
/// auditor keeps an unrelated document of `budget` and hers of `own`.
fn refusals_beside(budget: i64, own: i64) -> (String, String) {
    let home = home();
    let auditor = member(&home, "auditor", AUDITOR);
    let (alice, bob) = (member(&home, "alice", AUTHOR), member(&home, "bob", AUTHOR));
    submit(&auditor, budget);
    let doc = submit(&alice, own);
    let approving = refused_by(set_state(&alice, doc, APPROVED), FOUR_EYES);
    set_state(&bob, doc, APPROVED).unwrap();
    let reopening = refused_by(set_state(&alice, doc, DRAFT), STAYS);
    (approving, reopening)
}

#[test]
fn twins_differing_only_in_sensitive_budgets_refuse_alike() {
    let (low, high) = (refusals_beside(3, 4), refusals_beside(9_876_543, 5_432_109));
    assert_eq!(low, high, "twin worlds refuse alike");
    let shown = format!("{} {}", high.0, high.1);
    for hidden in [
        "9876543",
        "5432109",
        "alice",
        "bob",
        "submitter approves",
        "unlisted",
        "an approved document stays approved",
    ] {
        assert!(!shown.contains(hidden), "`{hidden}` leaks into `{shown}`");
    }
}

#[test]
fn a_sensitive_field_alone_cannot_explain_a_visible_rows_refusal() {
    let home = home();
    let author = member(&home, "author", AUTHOR);
    let auditor = member(&home, "auditor", AUDITOR);
    let doc = submit(&author, 42);
    let hidden = set_state(&author, doc, 3).unwrap_err();
    assert!(
        matches!(worth_query_runtime::error_inner(&hidden), worth_query_runtime::ErrorInner::Authz(cause) if matches!(**cause,
            worth_authz::Error::RowsOutOfReach { ability: Ability::Read, unreachable: 1, .. }
        )),
        "{hidden:?}"
    );
    let shown = set_state(&auditor, doc, 3).unwrap_err().spec();
    assert_eq!(shown.gate_reason, Some("budget"));
    assert_eq!(shown.gate_subject, Some(doc.id()));
}
