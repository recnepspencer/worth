//! Reviewing a governed merge: an approver holding `Approve` but not
//! `Merge` previews exactly the plan it approves, disclosed to it alone;
//! readiness names every approval it does not count and why, for the
//! requester or for another lander whose approval the requester may see;
//! a landing answers the receipt with the plan it landed; and two branches
//! report how they diverged.

use std::num::NonZeroU8;

use worth_query_decl::{
    worth_program, Ability, ApprovalRule, ApprovalTrigger, BoundedString, BranchAuthorization,
    BranchPolicyDecl, EntityRef, QuorumExpr, RebacPolicy, WorthAction, WorthBranch,
    WorthBranchPolicy, WorthSchema,
};
use worth_query_host::{
    Acted, ApprovalDiscard, BranchId, CursorKey, Error, GrantTarget, Home, HomeConfig,
    LandingOutcome, LandingRequest, MergePlanDigest, RamDisk, RamMedia, RefusalKind, Resolutions,
    Run, ScopeKey, Session, MAIN,
};

use super::fixture::{clock, grant, seeded, text, HOME};

#[derive(WorthSchema)]
#[worth(entity = "desk.ticket")]
pub struct Ticket {
    pub title: BoundedString<32>,
}

#[derive(WorthAction)]
#[worth(action = "desk.file", writes(Ticket))]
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

impl WorthBranchPolicy for Triage {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("desk.triage", &[], &[REVIEWED]);
}

#[derive(WorthBranch)]
#[worth(branch = "main", policy = Triage, forbid_direct_writes)]
pub struct Main;

worth_program! {
    pub struct Desk;
    name: "desk", entities: [Ticket], actions: [File], branches: [Main], policies: [Triage],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

const ROWS: GrantTarget = GrantTarget::Scope(ScopeKey::new(0));
const PRIVATE: ScopeKey = ScopeKey::new(1);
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
            .governance()
            .register_principal(name.as_bytes())
            .unwrap();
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
    let acted = session.act::<File, _>(Run::Fresh, session.principal(), None, |w| {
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
        file(session, ScopeKey::new(0), title);
    }
    session.branches().switch(MAIN).unwrap();
    feature
}

fn reasons(session: &Session<Desk>, source: BranchId) -> Vec<ApprovalDiscard> {
    let review = session
        .branches()
        .preview_merge(source, &Resolutions::new())
        .unwrap();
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
    let none = Resolutions::new();
    let landing = desks.alice.branches().preview_merge(source, &none).unwrap();
    let approving = desks.bob.branches().preview_merge(source, &none).unwrap();
    assert_eq!(approving.digest(), landing.digest());
    // Each sees only what it may read: the private ticket is Alice's alone.
    assert_eq!(landing.landed_of::<Ticket>().unwrap().len(), 2);
    assert_eq!(approving.landed_of::<Ticket>().unwrap().len(), 1);
    let reading = desks.carol.branches().preview_merge(source, &none);
    assert_eq!(reading.unwrap_err().kind(), RefusalKind::Authz);
    let refused = desks
        .carol
        .branches()
        .merge_branch(source, &none, None, None);
    assert_eq!(refused.unwrap_err().kind(), RefusalKind::Authz);
}

#[test]
fn readiness_names_each_discarded_approval_with_its_reason() {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam"]);
    let digest = desks
        .alice
        .branches()
        .preview_merge(source, &Resolutions::new());
    let digest = digest.unwrap().digest();
    desks
        .alice
        .branches()
        .approve(MAIN, source, digest)
        .unwrap();
    assert_eq!(reasons(&desks.alice, source), [ApprovalDiscard::Lander]);
    assert_eq!(
        reasons(&desks.auditor, source),
        [ApprovalDiscard::AuthorCannotApprove]
    );
    // A digest carried as text through a review UI round-trips.
    let carried: MergePlanDigest = digest.to_string().parse().unwrap();
    desks.bob.branches().approve(MAIN, source, carried).unwrap();
    desks.alice.branches().switch(source).unwrap();
    file(&desks.alice, ScopeKey::new(0), "toner low");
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
    let none = Resolutions::new();
    let digest = desks
        .alice
        .branches()
        .preview_merge(source, &none)
        .unwrap()
        .digest();
    desks.bob.branches().approve(MAIN, source, digest).unwrap();
    let auditing = desks.auditor.branches();
    let for_alice = auditing
        .readiness_for(source, &none, desks.alice.principal())
        .unwrap();
    assert!(for_alice.approvals[0].1.met, "{for_alice:?}");
    let for_bob = auditing
        .readiness_for(source, &none, desks.bob.principal())
        .unwrap();
    let (_, progress) = &for_bob.approvals[0];
    assert!(
        !progress.met && progress.approvers.is_empty(),
        "{for_bob:?}"
    );
    assert_eq!(progress.discarded[0].1, ApprovalDiscard::Lander);
    // Alice may not see who approved, so she may ask only for herself.
    let probing = desks
        .alice
        .branches()
        .readiness_for(source, &none, desks.bob.principal());
    assert_eq!(probing.unwrap_err().kind(), RefusalKind::Authz);
    let own = desks
        .alice
        .branches()
        .readiness_for(source, &none, desks.alice.principal());
    assert!(own.unwrap().approvals[0].1.met);
}

#[test]
fn a_landing_answers_its_receipt_with_the_plan_it_landed() {
    let desks = desks();
    let source = feature(&desks.alice, "feature", &["printer jam", "toner low"]);
    let none = Resolutions::new();
    let digest = desks
        .alice
        .branches()
        .preview_merge(source, &none)
        .unwrap()
        .digest();
    desks.bob.branches().approve(MAIN, source, digest).unwrap();
    let request = LandingRequest {
        source,
        resolutions: none,
    };
    let outcome = desks.alice.branches().try_land(&request).unwrap();
    let LandingOutcome::Landed { receipt, review } = outcome else {
        panic!("the approved merge lands: {outcome:?}");
    };
    assert_eq!(review.digest(), digest);
    assert_eq!(receipt.commit(), Some(desks.alice.pin().unwrap().commit()));
    assert_eq!(review.landed_of::<Ticket>().unwrap().len(), 2);
}

#[test]
fn divergence_counts_each_sides_commits_since_their_merge_base() {
    let desks = desks();
    let base = desks.alice.pin().unwrap().commit();
    let source = feature(&desks.alice, "feature", &["printer jam", "toner low"]);
    seeded(&desks.home, || {
        file(&desks.alice, ScopeKey::new(0), "on main")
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
        .governance()
        .register_principal(b"stranger")
        .unwrap();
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
