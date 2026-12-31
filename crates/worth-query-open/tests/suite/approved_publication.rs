//! A release of two independently authored records under two teams.
use super::fixture::{clock, issuer, principal, seeded, Interlude, HOME, OWNER};
use std::{
    num::NonZeroU8,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use worth_query_decl::lowering::{
    ApprovalRule, ApprovalTrigger, BranchPolicyDecl, WorthBranchPolicy,
};
use worth_query_decl::AuthChallengePolicy;
use worth_query_decl::RuleId;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, BranchProtection, EntityId, EntityRef, QuorumExpr,
    RebacPolicy, WorthBranch, WorthEntity,
};
use worth_query_host::{
    Acted, ApprovalDigest, ApprovalDiscard, ApprovalProposal, BranchId, BranchIntent, Error,
    ExtraClauses, FreshAuthProof, GrantTarget, Home, IntentDigest, Receipt, RefTransaction, Run,
    Session, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
use worth_query_ops::OpsReadinessExt;
use worth_query_ops::RefOrigin::LandedCommit;
use worth_query_ops::{OpsGovernanceWriteExt, OpsSessionBranchesExt};

#[derive(WorthEntity)]
#[worth(name = "release.entry")]
pub struct Entry {
    pub amount: i64,
}
#[derive(worth_query_decl::WorthRelation)]
#[worth(name = "release.cites", from = Entry, to = Entry)]
pub struct Cites;
#[derive(Clone)]
pub struct ReleaseHooks {
    pub sign_pause: Interlude,
    pub panic_if_sign_runs: Arc<AtomicBool>,
}

impl Default for ReleaseHooks {
    fn default() -> Self {
        Self {
            sign_pause: Interlude::blocking(),
            panic_if_sign_runs: Arc::default(),
        }
    }
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue)]
#[worth(name = "release.sign_op")]
#[repr(u8)]
pub enum SignOp {
    CheckAmount {
        row: EntityRef<Entry>,
        expected: i64,
    } = 1,
    SetAmount {
        row: EntityRef<Entry>,
        amount: i64,
    } = 2,
    RelateCites {
        from: EntityRef<Entry>,
        to: EntityRef<Entry>,
    } = 3,
}

#[worth_query_host::action(name = "release.edit", writes(Entry))]
pub fn edit(
    d: &mut worth_query_host::Draft<'_, Program, Edit>,
) -> Result<[EntityRef<Entry>; 2], Error> {
    Ok([
        d.insert(Entry { amount: 10 })?,
        d.insert(Entry { amount: 20 })?,
    ])
}

#[worth_query_host::action(
    name = "release.sign",
    subject = anchor,
    writes(Entry, Cites),
    branch_quorum = TEAM,
    fresh_auth(max_age_secs = 60, single_use),
    with = ReleaseHooks
)]
pub fn sign(
    d: &mut worth_query_host::Draft<'_, Program, Sign>,
    hooks: &ReleaseHooks,
    anchor: EntityRef<Entry>,
    value: i64,
    extra: worth_query_decl::BoundedVec<SignOp, 4096>,
    pause: bool,
) -> Result<(), Error> {
    if hooks.panic_if_sign_runs.load(Ordering::SeqCst) {
        panic!("invalid sign action ran");
    }
    if pause {
        hooks.sign_pause.pause();
    }
    for op in extra.as_slice().iter().cloned() {
        match op {
            SignOp::CheckAmount { row, expected } => {
                assert_eq!(d.get_row(row)?.unwrap().amount, expected);
            }
            SignOp::SetAmount { row, amount } => {
                d.set(row, Entry::AMOUNT, amount)?;
            }
            SignOp::RelateCites { from, to } => {
                d.relate::<Cites>(from, to)?;
            }
        }
    }
    d.set(anchor, Entry::AMOUNT, value)
}

impl Sign {
    pub fn simple(anchor: EntityRef<Entry>, value: i64) -> Self {
        Self {
            anchor,
            value,
            extra: worth_query_decl::BoundedVec::new(Vec::new()).unwrap(),
            pause: false,
        }
    }
}
mod actions;
mod disclosure;
const TEAM: QuorumExpr = QuorumExpr::BranchGroups {
    distinct_signers: true,
    distinct_from_authors: true,
};
pub struct Review;
impl ::worth_query_decl::__macro::WorthDeclaration for Review {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Review {
    const POLICY: BranchPolicyDecl = BranchPolicyDecl::new(
        "release.policy",
        &[],
        &[ApprovalRule::new(
            "release.review",
            ApprovalTrigger::Always,
            TEAM,
        )],
    );
}
pub struct Secure;
impl ::worth_query_decl::__macro::WorthDeclaration for Secure {
    type Kind = ::worth_query_decl::lowering::Policy;
    type Binding = ::worth_query_decl::__macro::ManualBound;
    const ENTRY: ::worth_query_decl::__macro::ProgramEntry =
        ::worth_query_decl::__macro::ProgramEntry::Policy(
            <Self as ::worth_query_decl::lowering::WorthBranchPolicy>::POLICY,
        );
}
impl WorthBranchPolicy for Secure {
    const POLICY: BranchPolicyDecl =
        BranchPolicyDecl::new("release.secure", &[], &[]).require_fresh_auth();
}
#[derive(WorthBranch)]
#[worth(name="main",policy=Review,forbid_direct_writes)]
pub struct Main;
#[derive(WorthBranch)]
#[worth(name="secure",policy=Secure)]
pub struct Protected;
#[worth_query_host::action(name = "release.set_entry_amount", writes(Entry::AMOUNT))]
pub fn set_entry_amount(
    d: &mut worth_query_host::Draft<'_, Program, SetEntryAmount>,
    row: worth_query_decl::EntityRef<Entry>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Entry::AMOUNT, value)
}

#[worth_query_host::action(name = "release.act_new", writes(Entry))]
pub fn act_new(
    d: &mut worth_query_host::Draft<'_, Program, ActNew>,
) -> Result<[worth_query_decl::EntityRef<Entry>; 3], worth_query_host::Error> {
    Ok([
        d.insert(Entry { amount: 0 })?,
        d.insert(Entry { amount: 0 })?,
        d.insert(Entry { amount: 0 })?,
    ])
}

worth_program! {
    pub struct Program;
    name:"release",
    resources: [ReleaseHooks],
    declare: [Review,Secure, Main,Protected, Entry, Edit,Sign, Cites, SetEntryAmount, ActNew],
    authorization:BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk, time: Arc<ManualClock>) -> Home<Program> {
    open_with_hooks(disk, time, ReleaseHooks::default())
}

fn open_with_hooks(disk: &RamDisk, time: Arc<ManualClock>, hooks: ReleaseHooks) -> Home<Program> {
    let policy = AuthChallengePolicy::new(20).single_use().trusting(issuer());
    let config = HomeConfig::new(HOME, time, CursorKey::new([1; 32]))
        .fresh_auth(policy)
        .action_issuer::<Sign, _>(issuer());
    worth_query_open::HomeBuilder::new(RamMedia::new(disk), config)
        .provide(hooks)
        .open()
        .unwrap()
        .0
}

fn change(s: &Session<Program>, row: EntityRef<Entry>, value: i64) {
    s.act(Run::fresh(SetEntryAmount { row, value }))
        .and_then(Acted::executed)
        .unwrap();
}

struct Release {
    disk: RamDisk,
    time: Arc<ManualClock>,
    hooks: ReleaseHooks,
    home: Home<Program>,
    actor: Session<Program>,
    writers: [Session<Program>; 2],
    reviewer: Session<Program>,
    second: Session<Program>,
    source: BranchId,
    rows: [EntityRef<Entry>; 3],
    intent: BranchIntent,
}

impl Release {
    fn new() -> Self {
        let disk = RamDisk::new();
        let time = clock();
        let hooks = ReleaseHooks::default();
        let home = open_with_hooks(&disk, time.clone(), hooks.clone());
        let member = |name| {
            home.session(principal(
                &home,
                name,
                &[OWNER, &[Ability::Approve, Ability::Protect]].concat(),
            ))
            .unwrap()
        };
        let [actor, a, b, reviewer, second] =
            ["publisher", "a", "b", "reviewer", "second"].map(member);
        let required = home
            .govern(|tx| tx.set_principal(b"required", true))
            .unwrap()
            .0;
        let additional = home
            .govern(|tx| tx.set_principal(b"additional", true))
            .unwrap()
            .0;
        home.govern(|tx| tx.set_approval_group(MAIN, required, Some(NonZeroU8::MIN)))
            .unwrap();
        for signer in [&a, &b, &reviewer] {
            home.govern(|tx| tx.set_member(signer.principal(), required, true))
                .unwrap();
        }
        home.govern(|tx| tx.set_member(second.principal(), additional, true))
            .unwrap();
        let rows = seeded(&home, || {
            actor
                .act(Run::fresh(ActNew {}))
                .and_then(Acted::executed)
                .unwrap()
                .0
        });
        let source = actor.branches().create("feature").unwrap();
        for (s, row) in [&a, &b].into_iter().zip(rows) {
            s.branches().switch(source).unwrap();
            change(s, row, 1);
        }
        let mut extra =
            ExtraClauses::default().group(RuleId::new(73), additional, NonZeroU8::MIN, true);
        extra.require_fresh_auth = true;
        let intent = BranchIntent {
            source_pinned: true,
            extra,
            payload: Some(IntentDigest::new([9; 32])),
        };
        Self {
            disk,
            time,
            hooks,
            home,
            actor,
            writers: [a, b],
            reviewer,
            second,
            source,
            rows,
            intent,
        }
    }

    fn refs<'a>(&'a self, proof: Option<&'a FreshAuthProof>) -> RefTransaction<'a, Program> {
        self.actor
            .branches()
            .governed(self.intent.clone(), proof)
            .ref_transaction()
            .unwrap()
            .pin("release/revA", LandedCommit)
            .tag(7, None, LandedCommit)
            .protect(self.source, BranchProtection::open().forbid_delete())
    }
    fn plan(&self) -> ApprovalProposal {
        self.refs(None)
            .review(self.source)
            .unwrap()
            .proposal()
            .unwrap()
            .clone()
    }
    fn approved(&self) -> ApprovalProposal {
        let plan = self.plan();
        for signer in [&self.reviewer, &self.second] {
            signer.branches().approve(&plan).unwrap();
        }
        plan
    }
    fn proof(&self, who: EntityId, intent: IntentDigest) -> FreshAuthProof {
        issuer()
            .issue(&25, who, intent, [GrantTarget::Branch(MAIN)])
            .unwrap()
    }
    fn land(
        &self,
        digest: ApprovalDigest,
        proof: Option<&FreshAuthProof>,
    ) -> Result<Receipt, Error> {
        self.refs(proof).merge(self.source, Some(digest), None)
    }
    fn advance(&self, row: usize) -> u64 {
        let b = self.actor.branches();
        let other = b.create("other").unwrap();
        b.switch(other).unwrap();
        change(&self.actor, self.rows[row], 7);
        b.switch(MAIN).unwrap();
        let review = b
            .review(worth_query_host::ReviewTarget::Merge(other))
            .unwrap();
        self.reviewer
            .branches()
            .approve(review.proposal().unwrap())
            .unwrap();
        b.merge_branch(other, Some(review.digest().unwrap()), None)
            .unwrap()
            .lsn()
    }
    fn refused(&self, plan: &ApprovalProposal, proof: Option<&FreshAuthProof>) -> Error {
        let b = self.actor.branches();
        let before = self.actor.pin().unwrap().commit();
        let error = self.land(plan.digest(), proof).unwrap_err();
        assert_eq!(self.actor.pin().unwrap().commit(), before);
        assert!(b.lookup("release/revA").is_err());
        assert_eq!(b.tag(MAIN, 7).unwrap(), None);
        assert!(!b.protection(self.source).unwrap().forbids_delete());
        error
    }
}

#[test]
fn every_source_writer_and_linked_principal_is_excluded() {
    let r = Release::new();
    let plan = r.plan();
    for writer in &r.writers {
        writer.branches().approve(&plan).unwrap();
    }
    r.second.branches().approve(&plan).unwrap();
    let proof = r.proof(r.actor.principal(), plan.intent());
    let check = |n| {
        let review = r.refs(None).review(r.source).unwrap();
        let progress = &review.readiness().unwrap().details().approvals[0].1;
        assert!(!progress.met());
        assert_eq!(
            progress
                .discarded
                .iter()
                .filter(|(_, why)| *why == ApprovalDiscard::AuthorCannotApprove)
                .count(),
            n
        );
        assert!(
            matches!(r.refused(&plan,Some(&proof)),ref __e if __e.code() == "AUTHZ_QUORUM_UNMET")
        );
    };
    check(2);
    r.reviewer.branches().approve(&plan).unwrap();
    r.home
        .govern(|tx| tx.link_principals(r.reviewer.principal(), r.writers[0].principal()))
        .unwrap();
    check(3);
}

#[test]
fn both_teams_are_required_even_with_a_valid_proof() {
    for first in [true, false] {
        let r = Release::new();
        let plan = r.plan();
        let signer = if first { &r.reviewer } else { &r.second };
        signer.branches().approve(&plan).unwrap();
        let proof = r.proof(r.actor.principal(), plan.intent());
        assert!(
            matches!(r.refused(&plan,Some(&proof)),ref __e if __e.code() == "AUTHZ_QUORUM_UNMET")
        );
    }
}

#[test]
fn pinned_cutover_survives_an_unrelated_landing_in_one_frame() {
    let r = Release::new();
    let plan = r.approved();
    let who = r.actor.principal();
    let proof = r.proof(who, plan.intent());
    let exact = || {
        r.actor
            .branches()
            .review(worth_query_host::ReviewTarget::Merge(r.source))
            .unwrap()
            .digest()
            .unwrap()
    };
    let old = exact();
    let before = r.advance(2);
    assert_ne!(exact(), old);
    assert_eq!(r.plan().digest(), plan.digest());
    let landed = r.land(plan.digest(), Some(&proof)).unwrap();
    assert_eq!(landed.lsn(), before + 1);
    let id = landed.commit().unwrap();
    let Release {
        disk, rows, source, ..
    } = r;
    drop((r.actor, r.writers, r.reviewer, r.second, r.home));
    let home = open(&disk, clock());
    let s = home.session(who).unwrap();
    assert_eq!(s.pin().unwrap().commit(), id);
    let b = s.branches();
    assert_eq!(b.tag(MAIN, 7).unwrap(), Some(id));
    assert!(b.protection(source).unwrap().forbids_delete());
    b.switch(b.lookup("release/revA").unwrap()).unwrap();
    let pin = s.pin().unwrap();
    assert_eq!(pin.commit(), id);
    assert_eq!(rows.map(|row| pin.row(row).unwrap().amount), [1, 1, 7]);
}

#[test]
fn source_movement_conflict_and_revocation_each_refuse_without_partial_edits() {
    for cause in 0..3 {
        let r = Release::new();
        let plan = r.approved();
        let proof = r.proof(r.actor.principal(), plan.intent());
        match cause {
            0 => {
                change(&r.writers[0], r.rows[2], 9);
            }
            1 => {
                r.advance(0);
            }
            _ => {
                r.home
                    .govern(|tx| {
                        tx.revoke(
                            GrantTarget::Branch(MAIN),
                            worth_query_host::grant_named(b"reviewer@main"),
                        )
                    })
                    .unwrap();
            }
        }
        let error = r.refused(&plan, Some(&proof));
        match cause {
            0 => assert!(matches!(error,ref __e if __e.code() == "REL_MERGE_PLAN_CHANGED")),
            1 => assert!(matches!(error,ref __e if __e.code() == "REL_MERGE_CONFLICTS")),
            _ => assert!(matches!(error,ref __e if __e.code() == "AUTHZ_QUORUM_UNMET")),
        }
    }
}

#[test]
fn proof_binds_actor_edit_list_intent_and_deadline() {
    let r = Release::new();
    let plan = r.approved();
    let who = r.actor.principal();
    let wrong = r.proof(r.second.principal(), plan.intent());
    let different = r
        .refs(None)
        .tag(8, None, LandedCommit)
        .review(r.source)
        .unwrap();
    let changed = r.proof(who, different.proposal().unwrap().intent());
    let expired = r.proof(who, plan.intent());
    for proof in [None, Some(&wrong), Some(&changed), Some(&expired)] {
        if proof == Some(&expired) {
            r.time.advance(Duration::from_micros(21)).unwrap();
        }
        assert!(
            matches!(r.refused(&plan,proof),ref __e if __e.code() == "AUTHZ_FRESH_AUTH_REFUSED")
        );
    }
}

mod revert;
mod signed_merge;

#[test]
fn inspecting_a_pick_cannot_spend_a_merge_approval() {
    use worth_query_host::SnapshotRead;
    let w = Release::new();
    let b = w.actor.branches();
    let selected = w.writers[1].pin().unwrap().commit();
    let before = w.actor.branch_head().unwrap();
    let review = b
        .review(worth_query_host::ReviewTarget::Merge(w.source))
        .unwrap();
    w.reviewer
        .branches()
        .approve(review.proposal().unwrap())
        .unwrap();
    let review_pick = b
        .review(worth_query_host::ReviewTarget::CherryPick(selected))
        .unwrap();
    let values = review_pick
        .with_candidate(|v| Ok([v.view(w.rows[0])?.amount, v.view(w.rows[1])?.amount]))
        .unwrap();
    assert_eq!(values, [0, 1]);
    assert!(
        matches!(review_pick.commit(None, None), Err(ref __e) if __e.code() == "AUTHZ_DIRECT_WRITE_FORBIDDEN")
    );
    assert_eq!(w.actor.branch_head().unwrap(), before);
    b.merge_branch(w.source, Some(review.digest().unwrap()), None)
        .unwrap();
    let landed = w.actor.pin().unwrap();
    assert_eq!(landed.view(w.rows[0]).unwrap().amount, 1);
    assert_eq!(landed.view(w.rows[1]).unwrap().amount, 1);
}

#[test]
fn governed_review_commit_enforces_branch_intent_and_fresh_auth_proof() {
    use worth_query_host::{IntentDigest, LandingOutcome, ReviewTarget, SnapshotRead};

    let mut r = Release::new();
    r.intent.payload = Some(IntentDigest::new([7; 32]));
    r.intent.source_pinned = true;
    r.intent.extra.require_fresh_auth = true;

    let review = r
        .actor
        .branches()
        .governed(r.intent.clone(), None)
        .review(ReviewTarget::Merge(r.source))
        .unwrap();
    let proposal = review.proposal().unwrap().clone();
    for signer in [&r.reviewer, &r.second] {
        signer.branches().approve(&proposal).unwrap();
    }

    // Committing without a fresh-auth proof must be refused because the review
    // carried the governed BranchIntent (require_fresh_auth + payload + extra group + source_pinned).
    let without_proof = review
        .clone_merge()
        .unwrap()
        .commit(None, None)
        .unwrap_err();
    assert_eq!(without_proof.code(), "AUTHZ_FRESH_AUTH_REFUSED");

    // Committing with a valid step-up proof for the governed proposal lands cleanly.
    let proof = r.proof(r.actor.principal(), proposal.intent());
    let outcome = review.commit(None, Some(&proof)).unwrap();
    assert!(matches!(outcome, LandingOutcome::Landed { .. }));

    let landed = r.actor.pin().unwrap();
    assert_eq!(landed.view(r.rows[0]).unwrap().amount, 1);
    assert_eq!(landed.view(r.rows[1]).unwrap().amount, 1);
}
