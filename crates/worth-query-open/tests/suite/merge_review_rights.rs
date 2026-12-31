//! Reviewing a governed merge: an approver holding `Approve` but not
//! `Merge` previews exactly the plan it approves, disclosed to it alone;
//! readiness names every approval it does not count and why, for the
//! requester or for another lander whose approval the requester may see;
//! a landing answers the receipt with the plan it landed; and two branches
//! report how they diverged.

use std::num::NonZeroU8;
use worth_query_ops::OpsReadinessExt;
use worth_query_ops::{OpsConflictReviewExt, OpsSessionBranchesExt};

use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, WorthBranchPolicy,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy,
    ScopeKey, WorthBranch, WorthEntity,
};
use worth_query_host::{
    Acted, ApprovalDigest, ApprovalDiscard, BranchId, Draft, Error, GrantTarget, Home,
    LandingOutcome, RefusalKind, Run, Session, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::fixture::{clock, grant, seeded, text, HOME};

#[derive(WorthEntity)]
#[worth(name = "desk.ticket")]
pub struct Ticket {
    pub title: BoundedString<32>,
}

#[worth_query_host::action(name = "desk.file", writes(Ticket))]
pub fn file_ticket(
    w: &mut Draft<'_, Desk, FileTicket>,
    scope: ScopeKey,
    title: BoundedString<32>,
) -> Result<EntityRef<Ticket>, Error> {
    w.in_scope(scope).insert(Ticket { title })
}

const REVIEWED: ApprovalRule = ApprovalRule::new(
    "desk.reviewed",
    ApprovalTrigger::Always,
    QuorumExpr::AtLeast {
        count: NonZeroU8::MIN,
        ability: Ability::Approve,
        distinct_from_authors: true,
    },
);

pub struct Triage;

impl ::worth_query_decl::__macro::WorthDeclaration for Triage {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Triage {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("desk.triage", &[], &[REVIEWED]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Triage, forbid_direct_writes)]
pub struct Main;

worth_program! {
    pub struct Desk;
    name: "desk",

    declare: [Triage, Main, Ticket, FileTicket],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const ROWS: GrantTarget = GrantTarget::Scope(ScopeKey::DEFAULT);
const PRIVATE: ScopeKey = ScopeKey::__from_raw_storage(1);
const LANDER: &[Ability] = &[
    Ability::Read,
    Ability::Write,
    Ability::Merge,
    Ability::Approve,
];
const APPROVER: &[Ability] = &[Ability::Read, Ability::Approve];
const AUDITOR: &[Ability] = &[Ability::Read, Ability::ReadSensitive, Ability::Approve];

/// The desk's principals, registered before any fork so every fork
/// carries their grants: Alice files and lands, Bob only approves, Carol
/// only reads, and the auditor approves and reads who approved.
pub(super) struct Desks {
    pub(super) home: Home<Desk>,
    pub(super) alice: Session<Desk>,
    pub(super) bob: Session<Desk>,
    carol: Session<Desk>,
    pub(super) auditor: Session<Desk>,
}

pub(super) fn desks() -> Desks {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    let home = worth_query_open::HomeBuilder::<Desk>::new(RamMedia::new(&RamDisk::new()), config)
        .open()
        .unwrap()
        .0;
    let member = |name: &str, abilities: &[Ability]| {
        let who = home
            .govern(|tx| tx.set_principal(name.as_bytes(), true))
            .unwrap()
            .0;
        grant(&home, (name, who), abilities, ROWS);
        grant(
            &home,
            (&format!("{name}@main"), who),
            abilities,
            GrantTarget::Branch(MAIN),
        );
        home.session(who).unwrap()
    };
    let alice = member("alice", LANDER);
    grant(
        &home,
        ("alice@private", alice.principal()),
        LANDER,
        GrantTarget::Scope(PRIVATE),
    );
    let (bob, carol) = (member("bob", APPROVER), member("carol", &[Ability::Read]));
    let auditor = member("auditor", AUDITOR);
    Desks {
        home,
        alice,
        bob,
        carol,
        auditor,
    }
}

pub(super) fn file(session: &Session<Desk>, scope: ScopeKey, title: &str) -> EntityRef<Ticket> {
    let acted = session.act(Run::fresh(FileTicket {
        scope,
        title: text(title),
    }));
    acted.and_then(Acted::executed).unwrap().0
}

/// A branch `session` forks from main and files `titles` on, one commit
/// each; the session ends back on main.
pub(super) fn feature(session: &Session<Desk>, name: &str, titles: &[&str]) -> BranchId {
    let feature = session.branches().create(name).unwrap();
    session.branches().switch(feature).unwrap();
    for title in titles {
        file(session, ScopeKey::DEFAULT, title);
    }
    session.branches().switch(MAIN).unwrap();
    feature
}

fn reasons(session: &Session<Desk>, source: BranchId) -> Vec<ApprovalDiscard> {
    let review = session
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let (_, progress) = &review.readiness().unwrap().details().approvals[0];
    progress.discarded.iter().map(|(_, why)| *why).collect()
}

#[test]
fn an_approver_without_merge_previews_the_plan_it_approves() {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam"]);
    desks.alice.branches().switch(source).unwrap();
    file(&desks.alice, PRIVATE, "salary review");
    desks.alice.branches().switch(MAIN).unwrap();
    use worth_query_decl::lowering::WorthRow;
    use worth_query_ops::OpsReadExt;
    let alice_before = desks.alice.pin().unwrap();
    let bob_before = desks.bob.pin().unwrap();
    let landing = desks
        .alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let mut approving = desks
        .bob
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let open = approving.refresh().unwrap();
    assert!(open.is_empty());
    assert_eq!(approving.digest().unwrap(), landing.digest().unwrap());
    // Each sees only what it may read: the private ticket is Alice's alone.
    let alice_tickets = landing
        .with_candidate(|p| p.diff_from(&alice_before))
        .unwrap()
        .into_iter()
        .filter(|r| r.row == Ticket::ROW_NAME)
        .count();
    let bob_tickets = approving
        .with_candidate(|p| p.diff_from(&bob_before))
        .unwrap()
        .into_iter()
        .filter(|r| r.row == Ticket::ROW_NAME)
        .count();
    assert_eq!(alice_tickets, 2);
    assert_eq!(bob_tickets, 1);
    let reading = desks
        .carol
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source));
    assert_eq!(reading.unwrap_err().kind(), RefusalKind::Authz);
    let refused = desks.carol.branches().merge_branch(source, None, None);
    assert_eq!(refused.unwrap_err().kind(), RefusalKind::Authz);
}

#[test]
fn readiness_names_each_discarded_approval_with_its_reason() {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam"]);
    let digest = desks
        .alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source));
    let plan = digest.unwrap();
    let digest = plan.digest().unwrap();
    desks
        .alice
        .branches()
        .approve(plan.proposal().unwrap())
        .unwrap();
    assert_eq!(reasons(&desks.alice, source), [ApprovalDiscard::Lander]);
    assert_eq!(
        reasons(&desks.auditor, source),
        [ApprovalDiscard::AuthorCannotApprove]
    );
    // A digest carried as text through a review UI round-trips.
    let carried: ApprovalDigest = digest.to_string().parse().unwrap();
    assert_eq!(carried, plan.digest().unwrap());
    desks
        .bob
        .branches()
        .approve(plan.proposal().unwrap())
        .unwrap();
    desks.alice.branches().switch(source).unwrap();
    file(&desks.alice, ScopeKey::DEFAULT, "toner low");
    desks.alice.branches().switch(MAIN).unwrap();
    // Alice is told of her own approval only: Bob's is hidden from her.
    let moved = [ApprovalDiscard::PlanChanged];
    assert_eq!(reasons(&desks.alice, source), moved);
    let both = [ApprovalDiscard::PlanChanged, ApprovalDiscard::PlanChanged];
    assert_eq!(reasons(&desks.auditor, source), both);
}

#[test]
fn readiness_for_another_lander_discards_that_landers_own_approval() {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam"]);
    let plan = desks
        .alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    desks
        .bob
        .branches()
        .approve(plan.proposal().unwrap())
        .unwrap();
    let auditing = desks.auditor.branches();
    let audit = auditing
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    let for_alice = auditing
        .readiness_for(&audit, desks.alice.principal())
        .unwrap();
    assert!(for_alice.details().approvals[0].1.met(), "{for_alice:?}");
    let for_bob = auditing
        .readiness_for(&audit, desks.bob.principal())
        .unwrap();
    let (_, progress) = &for_bob.details().approvals[0];
    assert!(
        !progress.met() && progress.approvers.is_empty(),
        "{for_bob:?}"
    );
    assert_eq!(progress.discarded[0].1, ApprovalDiscard::Lander);
    // Alice may not see who approved, so she may ask only for herself.
    let probing = desks
        .alice
        .branches()
        .readiness_for(&plan, desks.bob.principal());
    assert_eq!(probing.unwrap_err().kind(), RefusalKind::Authz);
    let own = desks
        .alice
        .branches()
        .readiness_for(&plan, desks.alice.principal());
    assert_eq!(
        own.unwrap().details().approvals[0].1.verdict,
        worth_query_ops::GateReadiness::Unknown
    );
}

#[test]
fn a_landing_answers_its_receipt_with_the_plan_it_landed() {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam", "toner low"]);
    use worth_query_decl::lowering::WorthRow;
    use worth_query_ops::OpsReadExt;
    let before_pin = desks.alice.pin().unwrap();
    let plan = desks
        .alice
        .branches()
        .review(worth_query_host::ReviewTarget::Merge(source))
        .unwrap();
    desks
        .bob
        .branches()
        .approve(plan.proposal().unwrap())
        .unwrap();

    let outcome = plan.commit(None, None).unwrap();
    let LandingOutcome::Landed { receipt } = outcome else {
        panic!("the approved merge lands: {outcome:?}");
    };
    let after_pin = desks.alice.pin().unwrap();
    assert_eq!(receipt.commit(), Some(after_pin.commit()));
    let landed_tickets = after_pin
        .diff_from(&before_pin)
        .unwrap()
        .into_iter()
        .filter(|r| r.row == Ticket::ROW_NAME)
        .count();
    assert_eq!(landed_tickets, 2);
}

#[test]
fn divergence_counts_each_sides_commits_since_their_merge_base() {
    let desks = desks();
    let base = desks.alice.pin().unwrap().commit();
    let source = feature(&desks.alice, "feature", &["printer jam", "toner low"]);
    seeded(&desks.home, || {
        file(&desks.alice, ScopeKey::DEFAULT, "on main")
    });
    let diverged = desks.alice.branches().divergence(source).unwrap();
    assert_eq!((diverged.ahead, diverged.behind), (1, 2));
    assert_eq!(diverged.bases, [base]);
    desks.alice.branches().switch(source).unwrap();
    let mirrored = desks.alice.branches().divergence(MAIN).unwrap();
    assert_eq!((mirrored.ahead, mirrored.behind), (2, 1));
    // A branch the principal may not enter refuses as an absent one does.
    let stranger = desks
        .home
        .govern(|tx| tx.set_principal(b"stranger", true))
        .unwrap()
        .0;
    grant(
        &desks.home,
        ("stranger@main", stranger),
        &[Ability::Read],
        GrantTarget::Branch(MAIN),
    );
    let stranger = desks.home.session(stranger).unwrap();
    let entered = stranger.branches().divergence(MAIN).unwrap();
    assert_eq!((entered.ahead, entered.behind), (0, 0));
    let hidden = stranger.branches().divergence(source).unwrap_err();
    let absent = stranger
        .branches()
        .divergence(BranchId::new(999))
        .unwrap_err();
    assert!(matches!(
        (hidden.category(), absent.category()),
        (
            worth_query_host::ErrorKind::Unauthorized,
            worth_query_host::ErrorKind::Unauthorized
        )
    ));
    assert_eq!(
        (hidden.kind(), absent.kind()),
        (RefusalKind::Authz, RefusalKind::Authz)
    );
}

#[test]
fn a_revoked_field_and_an_absent_dispute_leave_the_same_open_questions() {
    use super::fixture::{Part, SCOPE};
    use super::merge_review_drafts::{carry_cases, diverged};
    use worth_query_host::Side;

    for [cost, own, pending, emitted] in carry_cases("twinCases") {
        let (home, actor, source, bolt) = diverged(&RamDisk::new(), cost);
        let branches = actor.branches();
        let old = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        let mut choices = old.clone_merge().unwrap();
        let hidden = old
            .conflicts()
            .iter()
            .find(|c| c.matches_field(Part::COST) == Some(bolt));
        assert_eq!(hidden.is_some(), cost != 1);
        let saved = hidden.map(|field| {
            choices.resolve(field, Side::Source).unwrap();
            let _ = branches.save_merge_review_choices(&choices).unwrap();
            branches.resume_merge_review(source).unwrap().unwrap()
        });
        let later = (own == 1).then(|| {
            let mut _r = choices.clone_merge().unwrap();
            _r.refresh().unwrap();
            _r
        });
        branches.switch(source).unwrap();
        let draft = branches.create("draft").unwrap();
        branches.switch(MAIN).unwrap();
        let mut fork = branches
            .review(worth_query_host::ReviewTarget::Merge(draft))
            .unwrap();
        let mut only_x = fork.clone_merge().unwrap();
        let mut settled = choices.clone_merge().unwrap();
        let x = old
            .conflicts()
            .iter()
            .find(|c| c.matches_field(Part::X) == Some(bolt))
            .unwrap();
        settled.resolve(x, Side::Target).unwrap();
        home.govern(|tx| {
            tx.revoke(
                GrantTarget::Scope(SCOPE),
                worth_query_host::grant_named(b"reviewer"),
            )
        })
        .unwrap();
        grant(
            &home,
            ("row", actor.principal()),
            &[Ability::Read],
            GrantTarget::Scope(SCOPE),
        );
        // The fork preview may still hold the revoked handle. Only x can
        // carry, exactly as in the world without a cost dispute.
        let carried = fork.carry_merge(&settled).unwrap();
        assert!(carried.is_empty());
        let current_x = fork
            .conflicts()
            .iter()
            .find(|c| c.matches_field(Part::X) == Some(bolt))
            .unwrap();
        only_x.resolve(current_x, Side::Target).unwrap();
        fork.refresh().unwrap();
        only_x.refresh().unwrap();
        assert_eq!(fork.digest().unwrap(), only_x.digest().unwrap());
        let now = branches
            .review(worth_query_host::ReviewTarget::Merge(source))
            .unwrap();
        for receiver in [&old, &now]
            .into_iter()
            .chain(saved.iter())
            .chain(later.iter())
        {
            let mut receiver = receiver.clone_merge().unwrap();
            let open = receiver.carry_merge(&choices).unwrap();
            assert_eq!(open.len(), usize::try_from(pending).unwrap());
            assert!(open
                .iter()
                .all(|c| matches!(c, worth_query_host::Conflict::Field { .. })));
            let selected = receiver
                .conflicts()
                .iter()
                .filter(|c| matches!(c, worth_query_host::Conflict::Field { .. }))
                .filter(|field| receiver.chosen(field).unwrap().is_some())
                .count();
            assert_eq!(selected, usize::try_from(emitted).unwrap());
            assert_eq!(open[0].matches_field(Part::X), Some(bolt));
            receiver.refresh().unwrap();
            assert_eq!(receiver.digest().unwrap(), now.digest().unwrap());
        }
    }
}
