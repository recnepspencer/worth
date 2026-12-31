//! A home's branches keep the protection they were recorded with, so a
//! policy that later asks for approvals finds its branch recorded open to
//! direct writes. Every door then treats the branch as closed: a session
//! is refused wherever `can` says it may not commit.

use worth_query_decl::{
    worth_program, Ability, ApprovalRule, ApprovalTrigger, BranchAuthorization, BranchPolicyDecl,
    EntityId, QuorumExpr, RebacPolicy, WorthBranch, WorthBranchPolicy, WorthProgram,
};
use worth_query_host::{Error, GrantTarget, Home, RefusalKind, MAIN};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};

use super::fixture::{clock, principal, Doc, HOME, OWNER};

const REVIEWED: ApprovalRule = ApprovalRule::new(
    "drafts.reviewed",
    ApprovalTrigger::Always,
    QuorumExpr::AtLeast {
        count: std::num::NonZeroU8::MIN,
        ability: Ability::Approve,
        distinct_from_authors: true,
    },
);

pub struct Ungated;

impl WorthBranchPolicy for Ungated {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("drafts.main", &[], &[]);
}

pub struct Approved;

impl WorthBranchPolicy for Approved {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new("drafts.main", &[], &[REVIEWED]);
}

#[derive(WorthBranch)]
#[worth(name = "main", policy = Ungated)]
pub struct OpenMain;

#[derive(WorthBranch)]
#[worth(name = "main", policy = Approved, forbid_direct_writes)]
pub struct ClosedMain;

worth_program! {
    pub struct Before;
    name: "drafts", entities: [Doc],
    branches: [OpenMain], policies: [Ungated],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    pub struct After;
    name: "drafts", entities: [Doc],
    branches: [ClosedMain], policies: [Approved],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn opened<P: WorthProgram>(disk: &RamDisk) -> Home<P> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    worth_query_open::HomeBuilder::new(RamMedia::new(disk), config)
        .open()
        .unwrap()
        .0
}

/// Whether `owner` may commit to main, by what `can` says and by every
/// door that would change it without a merge, which must all agree.
fn may_commit<P: WorthProgram>(home: &Home<P>, owner: EntityId) -> bool {
    let session = home.session(owner).unwrap();
    let main = GrantTarget::Branch(MAIN);
    let may = session.can(Ability::Commit, main).unwrap();
    let decided = |refused: Option<Error>| match refused {
        None => assert!(may, "a door opened onto a closed branch"),
        Some(refused) => {
            assert!(!may, "refused what `can` allows: {refused}");
            assert_eq!(refused.kind(), RefusalKind::Protection, "{refused}");
        }
    };
    decided(session.begin_gesture().and_then(|g| g.cancel()).err());
    let undo = &session;
    decided(
        undo.history()
            .bookmark(worth_query_host::BookmarkOp::Create("new"))
            .err(),
    );
    decided(
        undo.history()
            .bookmark(worth_query_host::BookmarkOp::Goto("kept"))
            .err(),
    );
    session.branches().switch(MAIN).unwrap();
    decided(
        undo.history()
            .bookmark(worth_query_host::BookmarkOp::Remove("kept"))
            .err(),
    );
    for protection in [
        worth_query_ops::OpsHome::new(home)
            .governance()
            .protection(MAIN),
        session.branches().protection(MAIN),
    ] {
        assert_eq!(protection.unwrap().forbids_direct_writes(), !may);
    }
    let held = undo.history().bookmarks().unwrap();
    assert_eq!(held.iter().any(|mark| mark.name() == "kept"), !may);
    assert_eq!(held.iter().any(|mark| mark.name() == "new"), may);
    may
}

#[test]
fn every_door_onto_a_branch_closes_once_its_policy_asks_for_approvals() {
    for later in [false, true] {
        let disk = RamDisk::new();
        let home = opened::<Before>(&disk);
        let owner = principal(&home, "owner", OWNER);
        home.session(owner)
            .unwrap()
            .history()
            .bookmark(worth_query_host::BookmarkOp::Create("kept"))
            .unwrap();
        drop(home);
        // Reopened as declared, then with the approval rule declared since.
        let may = match later {
            false => may_commit(&opened::<Before>(&disk), owner),
            true => may_commit(&opened::<After>(&disk), owner),
        };
        assert_eq!(may, !later);
    }
}
