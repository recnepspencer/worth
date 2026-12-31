//! A QMS release changes a stored revision under a two-of-three QA quorum.

mod authors;
mod currentness;

use std::num::NonZeroU8;
use std::sync::Barrier;

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy,
    WorthAbilities, WorthAction, WorthProducer, WorthSchema,
};
use worth_query_host::{
    Acted, ActionPlan, ApprovalDiscard, ApprovalOutcome, ApprovalProgress, CursorKey, Error,
    GateReadiness, GrantTarget, Home, HomeConfig, RamDisk, RamMedia, RefusalKind, Run, RunKey,
    Session, SnapshotRead, MAIN,
};

use super::fixture::{clock, grant, issuer, principal, EDITOR, HOME, VIEWER};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(abilities = "qms.abilities")]
pub enum Role {
    Qa,
    Override,
}

#[derive(WorthSchema)]
#[worth(entity = "qms.eco")]
pub struct Eco {
    pub revision: i64,
    pub released: i64,
}

#[derive(WorthSchema)]
#[worth(entity = "qms.restricted")]
pub struct Restricted {
    #[worth(sensitive)]
    pub revision: i64,
}

#[derive(WorthAction)]
#[worth(action = "qms.edit", writes(Eco, Restricted))]
pub struct Edit {}

const QA: Ability = Role::Qa.ability();
const TWO: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::new(2).unwrap(),
    ability: QA,
    distinct_from_authors: true,
};

#[derive(WorthSchema)]
#[worth(entity = "qms.basis")]
pub struct Revision {
    #[worth(sensitive)]
    revision: i64,
}

#[derive(WorthProducer)]
#[worth(producer = "qms.revision", case = Revision, required, evaluation = fresh, reads(Eco::REVISION, Restricted::REVISION))]
pub struct RevisionOf;

#[derive(WorthAction, Clone, Copy)]
#[worth(action(name = "qms.release", version = 2, writes(Eco), quorum = TWO, approves = RevisionOf))]
pub struct ReleaseEco {
    pub revision: i64,
}

#[derive(WorthAction)]
#[worth(action = "qms.override", writes(Eco), quorum = TWO, approves = RevisionOf, bypassable_by = Role::Override)]
pub struct Override {}

#[derive(WorthAction)]
#[worth(action = "qms.certify", writes(Eco::RELEASED, Eco::REVISION), quorum = TWO, approves = RevisionOf,
        fresh_auth(max_age_secs = 60, single_use))]
pub struct Certify {}

const INPUT: ReleaseEco = ReleaseEco { revision: 7 };
const KEYED: Run = Run::Keyed {
    key: RunKey::unbounded([5; 32]),
    request: [3; 32],
};

worth_program! {
    pub struct Qms;
    name: "qms", entities: [Eco, Restricted], actions: [Edit, ReleaseEco, Override, Certify], abilities: [Role],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Qms> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    configured(disk, config)
}

fn configured(disk: &RamDisk, config: HomeConfig) -> Home<Qms> {
    Home::<Qms>::builder(
        RamMedia::new(disk),
        config.action_issuer::<Certify, _>(issuer()),
    )
    .approval_case::<Certify>(|reads, id, _| revision(reads, id))
    .approval_case::<ReleaseEco>(|reads, id, _| revision(reads, id))
    .approval_case::<Override>(|reads, id, _| revision(reads, id))
    .open()
    .unwrap()
    .0
}

fn revision<'read>(
    reads: &worth_query_host::Confined<'read, Qms, RevisionOf>,
    id: worth_query_decl::EntityId,
) -> Result<worth_query_host::CaseOutput<'read, Revision>, Error> {
    let value = if let Ok(eco) = EntityRef::<Eco>::new(id) {
        reads.field(eco, Eco::REVISION)?
    } else {
        reads.field(EntityRef::<Restricted>::new(id)?, Restricted::REVISION)?
    };
    let revision = value.present().ok_or(Error::NotFound(id))?;
    Ok(reads.case(Revision { revision }))
}

struct Review {
    home: Home<Qms>,
    author: Session<Qms>,
    qa: [Session<Qms>; 3],
    eco: EntityRef<Eco>,
    plan: ActionPlan<ReleaseEco>,
}

impl Review {
    fn new(disk: &RamDisk) -> Self {
        Self::on(open(disk))
    }

    fn on(home: Home<Qms>) -> Self {
        let author = home.session(principal(&home, "author", EDITOR)).unwrap();
        let reviewer = |name| {
            let id = principal(&home, name, VIEWER);
            grant(
                &home,
                (&format!("{name}.qa"), id),
                &[QA],
                GrantTarget::Branch(MAIN),
            );
            home.session(id).unwrap()
        };
        let qa = ["one", "two", "three"].map(reviewer);
        let (eco, _) = author
            .act::<Edit, _>(Run::Fresh, author.principal(), None, |w| {
                w.insert(Eco {
                    revision: 7,
                    released: 0,
                })
            })
            .and_then(Acted::executed)
            .unwrap();
        let plan = author.preview_action(eco.id(), INPUT).unwrap();
        Self {
            home,
            author,
            qa,
            eco,
            plan,
        }
    }

    fn approve(&self, index: usize) {
        self.qa[index]
            .branches()
            .approve(self.plan.proposal())
            .map(|vote| vote.outcome())
            .unwrap();
    }

    fn approve_pair(&self) {
        self.approve(0);
        self.approve(1);
    }

    fn readiness(&self) -> ApprovalProgress {
        self.author
            .approval_readiness(self.plan.proposal())
            .unwrap()
            .approvals
            .remove(0)
            .1
    }

    fn release(&self, run: Run) -> Result<Acted<()>, Error> {
        self.author.act_approved(run, &self.plan, None, |w, input| {
            w.set(self.eco, Eco::RELEASED, input.revision)
        })
    }

    fn revoke(&self) {
        self.home
            .govern(|tx| {
                tx.revoke(
                    GrantTarget::Branch(MAIN),
                    worth_query_host::grant_named(b"two.qa"),
                )
            })
            .unwrap();
    }
}

#[test]
fn two_distinct_qa_principals_release_the_approved_revision_once() {
    let r = Review::new(&RamDisk::new());
    let id = r.eco.id();
    let direct = r
        .author
        .act::<ReleaseEco, _>(Run::Fresh, id, None, |_| Ok(()));
    assert_eq!(direct.unwrap_err().kind(), RefusalKind::Approval);
    assert!(r
        .author
        .branches()
        .approve(r.plan.proposal())
        .map(|vote| vote.outcome())
        .is_err());
    grant(
        &r.home,
        ("author.qa", r.author.principal()),
        &[QA],
        GrantTarget::Branch(MAIN),
    );
    assert_eq!(
        r.author
            .branches()
            .approve(r.plan.proposal())
            .map(|vote| vote.outcome())
            .unwrap(),
        ApprovalOutcome::Discarded(ApprovalDiscard::AuthorCannotApprove)
    );
    assert_eq!(
        r.qa[0]
            .branches()
            .approve(r.plan.proposal())
            .map(|vote| vote.outcome())
            .unwrap(),
        ApprovalOutcome::Counted
    );
    assert_eq!(
        r.qa[0]
            .branches()
            .approve(r.plan.proposal())
            .map(|vote| vote.outcome())
            .unwrap(),
        ApprovalOutcome::AlreadyCounted
    );
    let readiness = r.readiness();
    assert_eq!(readiness.approvers.len(), 1);
    assert_eq!(
        readiness.discarded[0].1,
        ApprovalDiscard::AuthorCannotApprove
    );
    assert_eq!(readiness.verdict, GateReadiness::Fail);
    assert_eq!(r.release(KEYED).unwrap_err().kind(), RefusalKind::Approval);
    r.approve(1);
    assert_eq!(r.readiness().verdict, GateReadiness::Pass);
    assert!(matches!(r.release(KEYED).unwrap(), Acted::Executed(..)));
    assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 7);
    let log = r.author.commit_log(None, 1).unwrap();
    assert_eq!(log.records()[0].approvers().len(), 2);
    assert!(matches!(r.release(KEYED).unwrap(), Acted::Replayed { .. }));
    let changed_plan = r
        .author
        .preview_action(id, ReleaseEco { revision: 8 })
        .unwrap();
    let changed = r
        .author
        .act_approved(KEYED, &changed_plan, None, |_, _| Ok(()));
    assert!(matches!(changed.unwrap(), Acted::Conflict));
    r.author.undo(&r.author.branch_head().unwrap()).unwrap();
    assert_eq!(
        r.author.preview_action(id, INPUT).unwrap().digest(),
        r.plan.digest()
    );
    assert_eq!(
        r.release(Run::Fresh).unwrap_err().kind(),
        RefusalKind::Approval
    );
}

#[test]
fn a_changed_payload_or_stored_field_refuses_before_running_writes() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    let id = r.eco.id();
    let refused = |plan| {
        r.author
            .act_approved(Run::Fresh, plan, None, |_, _| -> Result<(), Error> {
                panic!("stale input reached the write")
            })
            .unwrap_err()
    };
    let changed = r
        .author
        .preview_action(id, ReleaseEco { revision: 8 })
        .unwrap();
    assert_ne!(changed.digest(), r.plan.digest());
    assert_eq!(refused(&changed).kind(), RefusalKind::Approval);
    r.author
        .act::<Edit, _>(Run::Fresh, id, None, |w| w.set(r.eco, Eco::REVISION, 8))
        .unwrap();
    assert_eq!(refused(&r.plan).kind(), RefusalKind::StalePlan);
    let current = r.author.preview_action(id, INPUT).unwrap();
    assert_ne!(current.digest(), r.plan.digest());
    assert_eq!(
        r.qa[2]
            .branches()
            .approve(r.plan.proposal())
            .map(|vote| vote.outcome())
            .unwrap_err()
            .kind(),
        RefusalKind::StalePlan
    );
    let progress = r
        .author
        .approval_readiness(current.proposal())
        .unwrap()
        .approvals
        .remove(0)
        .1;
    assert_eq!(progress.discarded.len(), 2);
    assert!(progress
        .discarded
        .iter()
        .all(|(_, why)| *why == ApprovalDiscard::PlanChanged));
}

#[test]
fn a_revocation_before_or_during_execution_removes_the_approval() {
    for concurrent in [false, true] {
        let r = Review::new(&RamDisk::new());
        r.approve_pair();
        if !concurrent {
            r.revoke();
        }
        let mut calls = 0;
        let refused = r.author.act_approved(Run::Fresh, &r.plan, None, |w, _| {
            calls += 1;
            if calls == 1 {
                r.revoke();
            }
            w.set(r.eco, Eco::RELEASED, 7)
        });
        assert_eq!(
            refused.unwrap_err().kind(),
            if concurrent {
                RefusalKind::Conflict
            } else {
                RefusalKind::Approval
            }
        );
        assert_eq!(calls, usize::from(concurrent));
        assert_eq!(
            r.release(Run::Fresh).unwrap_err().kind(),
            RefusalKind::Approval
        );
        assert_eq!(r.readiness().discarded[0].1, ApprovalDiscard::LacksAbility);
        assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 0);
        r.approve(2);
        r.release(Run::Fresh).unwrap();
    }
}

#[test]
fn concurrent_executors_spend_one_nonce_even_when_the_subject_is_unchanged() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    let other = r.home.session(principal(&r.home, "other", EDITOR)).unwrap();
    let barrier = Barrier::new(2);
    let execute = |session: &Session<Qms>| {
        let mut first = true;
        session.act_approved(Run::Fresh, &r.plan, None, |_, _| {
            if first {
                first = false;
                barrier.wait();
            }
            Ok(())
        })
    };
    let results = std::thread::scope(|scope| {
        let one = scope.spawn(|| execute(&other));
        [execute(&r.author), one.join().unwrap()]
    });
    assert_eq!(
        results
            .iter()
            .filter(|result| matches!(result, Ok(Acted::Executed(..))))
            .count(),
        1
    );
    assert!(matches!(
        results.into_iter().find_map(Result::err),
        Some(Error::HeadMoved { branch: MAIN })
    ));
    assert_eq!(
        r.release(Run::Fresh).unwrap_err().kind(),
        RefusalKind::Approval
    );
    assert_eq!(r.readiness().verdict, GateReadiness::Fail);
}

#[test]
fn rollback_preserves_approvals_and_recovery_preserves_the_spend() {
    let disk = RamDisk::new();
    let r = Review::new(&disk);
    r.approve_pair();
    let (id, plan, actor) = (r.eco.id(), r.plan, r.author.principal());
    let refused = r
        .author
        .act_approved(Run::Fresh, &plan, None, |_, _| -> Result<(), Error> {
            Err(Error::NotFound(id))
        });
    assert!(matches!(refused, Err(Error::NotFound(_))));
    r.home.checkpoint().unwrap();
    drop((r.home, r.qa, r.author));
    let home = open(&disk);
    let session = home.session(actor).unwrap();
    session
        .act_approved(Run::Fresh, &plan, None, |_, _| Ok(()))
        .unwrap();
    drop(session);
    drop(home);
    let home = open(&disk);
    let repeated =
        home.session(actor)
            .unwrap()
            .act_approved(Run::Fresh, &plan, None, |_, _| Ok(()));
    assert_eq!(repeated.unwrap_err().kind(), RefusalKind::Approval);
}

#[test]
fn a_declared_bypass_requires_its_branch_ability_and_records_the_rule() {
    let r = Review::new(&RamDisk::new());
    let id = r.eco.id();
    let plan = r.author.preview_action(id, Override {}).unwrap();
    assert_ne!(plan.digest(), r.plan.digest());
    let run = || {
        r.author
            .act_approved(Run::Fresh, &plan, None, |_, _| Ok(()))
    };
    assert_eq!(run().unwrap_err().kind(), RefusalKind::Approval);
    grant(
        &r.home,
        ("override", r.author.principal()),
        &[Role::Override.ability()],
        GrantTarget::Branch(MAIN),
    );
    run().unwrap();
    assert_eq!(
        r.author.commit_log(None, 1).unwrap().records()[0]
            .bypassed()
            .len(),
        1
    );
}

#[test]
fn changed_case_precedes_step_up_and_preserves_the_single_use_proof() {
    let r = Review::new(&RamDisk::new());
    let id = r.eco.id();
    let plan = r.author.preview_action(id, Certify {}).unwrap();
    for voter in &r.qa[..2] {
        voter.branches().approve(plan.proposal()).unwrap();
    }
    let proof = issuer()
        .issue(
            &72,
            r.author.principal(),
            plan.proposal().intent(),
            [GrantTarget::Entity(id)],
        )
        .unwrap();
    let certify = |proof| {
        r.author.act_approved(Run::Fresh, &plan, proof, |d, _| {
            d.set(r.eco, Eco::RELEASED, 7)
        })
    };
    let revise = |revision| {
        r.author
            .act::<Edit, _>(Run::Fresh, id, None, |d| {
                d.set(r.eco, Eco::REVISION, revision)
            })
            .and_then(Acted::executed)
            .unwrap();
    };
    assert!(matches!(certify(None), Err(Error::StepUpRequired(_))));
    revise(8);
    for offered in [Some(&proof), None] {
        assert_eq!(certify(offered).unwrap_err().kind(), RefusalKind::StalePlan);
    }
    assert_eq!(r.author.pin().unwrap().row(r.eco).unwrap().released, 0);
    revise(7);
    certify(Some(&proof)).and_then(Acted::executed).unwrap();
    assert_eq!(r.author.pin().unwrap().row(r.eco).unwrap().released, 7);
    assert!(matches!(
        certify(Some(&proof)),
        Err(Error::StepUpRequired(_))
    ));
}

#[test]
fn a_keyed_retry_challenges_then_replays_when_the_action_changed_its_own_case() {
    let r = Review::new(&RamDisk::new());
    let id = r.eco.id();
    let plan = r.author.preview_action(id, Certify {}).unwrap();
    for voter in &r.qa[..2] {
        voter.branches().approve(plan.proposal()).unwrap();
    }
    let issue = |nonce| {
        issuer()
            .issue(
                &nonce,
                r.author.principal(),
                plan.proposal().intent(),
                [GrantTarget::Entity(id)],
            )
            .unwrap()
    };
    let original = issue(73);
    let fresh = issue(74);
    let mut calls = 0;
    let mut certify = |run, proof| {
        r.author.act_approved(run, &plan, proof, |d, _| {
            calls += 1;
            d.set(r.eco, Eco::REVISION, 8)
        })
    };
    let (_, committed) = certify(KEYED, Some(&original))
        .and_then(Acted::executed)
        .unwrap();
    assert_ne!(
        plan.digest(),
        r.author.preview_action(id, Certify {}).unwrap().digest()
    );
    let unused = Run::Keyed {
        key: RunKey::unbounded([6; 32]),
        request: [3; 32],
    };
    assert_eq!(
        certify(unused, None).unwrap_err().kind(),
        RefusalKind::StalePlan
    );
    let denied = certify(KEYED, Some(&original));
    assert!(
        matches!(denied, Err(Error::StepUpRequired(row)) if row == id),
        "{denied:?}"
    );
    assert!(matches!(
        certify(KEYED, Some(&fresh)),
        Ok(Acted::Replayed { stamp, .. }) if stamp == committed.stamp()
    ));
    assert_eq!(calls, 1);
}
