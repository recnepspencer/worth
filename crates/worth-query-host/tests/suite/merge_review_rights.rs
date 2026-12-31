//! Reviewing a governed merge: an approver holding `Approve` but not
//! `Merge` previews exactly the plan it approves, disclosed to it alone;
//! readiness names every approval it does not count and why, for the
//! requester or for another lander whose approval the requester may see;
//! a landing answers the receipt with the plan it landed; and two branches
//! report how they diverged.

use std::num::NonZeroU8;

use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, WorthBranchPolicy,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy,
    ScopeKey, WorthAction, WorthBranch, WorthEntity,
};
use worth_query_host::{
    Acted, ApprovalDigest, ApprovalDiscard, BranchId, CursorKey, Error, GrantTarget, Home,
    HomeConfig, LandingOutcome, RamDisk, RamMedia, RefusalKind, Run, Session, MAIN,
};

use super::fixture::{clock, grant, seeded, text, HOME};

#[derive(WorthEntity)]
#[worth(name = "desk.ticket")]
pub struct Ticket {
    pub title: BoundedString<32>,
}

#[derive(WorthAction)]
#[worth(name = "desk.file", writes(Ticket))]
pub struct File {}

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

    declare: [Triage, Main, Ticket, File],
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
    let home = Home::<Desk>::open(RamMedia::new(&RamDisk::new()), config)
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
    let ticket = || Ticket { title: text(title) };
    let acted = session.act(Run::fresh(session.principal(), File {}), |w, _| {
        w.in_scope(scope).insert(ticket())
    });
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
    let review = session.branches().review(source).unwrap();
    let (_, progress) = &review.readiness().approvals[0];
    progress.discarded.iter().map(|(_, why)| *why).collect()
}

#[test]
fn an_approver_without_merge_previews_the_plan_it_approves() {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam"]);
    desks.alice.branches().switch(source).unwrap();
    file(&desks.alice, PRIVATE, "salary review");
    desks.alice.branches().switch(MAIN).unwrap();
    let landing = desks.alice.branches().review(source).unwrap();
    let approving = desks.bob.branches().review(source).unwrap();
    let (approving, open) = approving.refresh().unwrap();
    assert!(open.fields.is_empty());
    assert_eq!(approving.digest(), landing.digest());
    // Each sees only what it may read: the private ticket is Alice's alone.
    assert_eq!(landing.landed_of::<Ticket>().unwrap().len(), 2);
    assert_eq!(approving.landed_of::<Ticket>().unwrap().len(), 1);
    let reading = desks.carol.branches().review(source);
    assert_eq!(reading.unwrap_err().kind(), RefusalKind::Authz);
    let refused = desks.carol.branches().merge_branch(source, None, None);
    assert_eq!(refused.unwrap_err().kind(), RefusalKind::Authz);
}

#[test]
fn readiness_names_each_discarded_approval_with_its_reason() {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam"]);
    let digest = desks.alice.branches().review(source);
    let plan = digest.unwrap();
    let digest = plan.digest();
    desks.alice.branches().approve(plan.proposal()).unwrap();
    assert_eq!(reasons(&desks.alice, source), [ApprovalDiscard::Lander]);
    assert_eq!(
        reasons(&desks.auditor, source),
        [ApprovalDiscard::AuthorCannotApprove]
    );
    // A digest carried as text through a review UI round-trips.
    let carried: ApprovalDigest = digest.to_string().parse().unwrap();
    assert_eq!(carried, plan.digest());
    desks.bob.branches().approve(plan.proposal()).unwrap();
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
    let plan = desks.alice.branches().review(source).unwrap();
    desks.bob.branches().approve(plan.proposal()).unwrap();
    let auditing = desks.auditor.branches();
    let audit = auditing.review(source).unwrap();
    let for_alice = auditing
        .readiness_for(&audit, desks.alice.principal())
        .unwrap();
    assert!(for_alice.approvals[0].1.met(), "{for_alice:?}");
    let for_bob = auditing
        .readiness_for(&audit, desks.bob.principal())
        .unwrap();
    let (_, progress) = &for_bob.approvals[0];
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
        own.unwrap().approvals[0].1.verdict,
        worth_query_host::GateReadiness::Unknown
    );
}

#[test]
fn a_landing_answers_its_receipt_with_the_plan_it_landed() {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam", "toner low"]);
    let plan = desks.alice.branches().review(source).unwrap();
    desks.bob.branches().approve(plan.proposal()).unwrap();

    let outcome = desks.alice.branches().land(plan.clone(), None).unwrap();
    let LandingOutcome::Landed { receipt, review } = outcome else {
        panic!("the approved merge lands: {outcome:?}");
    };
    assert_eq!(review.digest(), plan.digest());
    assert_eq!(receipt.commit(), Some(desks.alice.pin().unwrap().commit()));
    assert_eq!(review.landed_of::<Ticket>().unwrap().len(), 2);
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
        (&hidden, &absent),
        (Error::Authz(_), Error::Authz(_))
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
        let old = branches.review(source).unwrap();
        let mut choices = old.clone();
        let hidden = old
            .field_conflicts()
            .iter()
            .find(|c| c.is(Part::COST) == Some(bolt));
        assert_eq!(hidden.is_some(), cost != 1);
        let saved = hidden.map(|field| {
            choices.choose(field, Side::Source).unwrap();

            branches.save_merge_review_choices(&choices).unwrap()
        });
        let later = (own == 1).then(|| choices.clone().refresh().unwrap().0);
        branches.switch(source).unwrap();
        let draft = branches.create("draft").unwrap();
        branches.switch(MAIN).unwrap();
        let mut fork = branches.review(draft).unwrap();
        let mut only_x = fork.clone();
        let mut settled = choices.clone();
        let x = old
            .field_conflicts()
            .iter()
            .find(|c| c.is(Part::X) == Some(bolt))
            .unwrap();
        settled.choose(x, Side::Target).unwrap();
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
        let carried = fork.carry(&settled).unwrap();
        assert!(carried.fields.is_empty());
        let current_x = fork
            .field_conflicts()
            .iter()
            .find(|c| c.is(Part::X) == Some(bolt))
            .unwrap();
        only_x.choose(current_x, Side::Target).unwrap();
        assert_eq!(
            fork.refresh().unwrap().0.digest(),
            only_x.refresh().unwrap().0.digest()
        );
        let now = branches.review(source).unwrap();
        for receiver in [&old, &now]
            .into_iter()
            .chain(saved.iter())
            .chain(later.iter())
        {
            let mut receiver = receiver.clone();
            let open = receiver.carry(&choices).unwrap();
            assert_eq!(
                vec![
                    open.fields.len(),
                    open.edges.len(),
                    open.lifecycle.len(),
                    open.derived.len()
                ],
                [usize::try_from(pending).unwrap(), 0, 0, 0]
            );
            let selected = receiver
                .field_conflicts()
                .iter()
                .filter(|field| receiver.chosen(field).unwrap().is_some())
                .count();
            assert_eq!(selected, usize::try_from(emitted).unwrap());
            assert_eq!(open.fields[0].is(Part::X), Some(bolt));
            assert_eq!(receiver.refresh().unwrap().0.digest(), now.digest());
        }
    }
}
