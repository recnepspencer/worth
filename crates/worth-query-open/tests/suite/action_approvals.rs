//! A QMS release changes a stored revision under a two-of-three QA quorum.

use worth_query_ops::OpsReadinessExt;
use worth_query_ops::OpsSessionExt;
mod authors;
mod currentness;

use std::num::NonZeroU8;
use std::sync::Barrier;

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityRef, QuorumExpr, RebacPolicy,
    WorthAbilities, WorthAction, WorthEntity,
};
use worth_query_host::{
    Acted, ActionPlan, ApprovalDiscard, ApprovalOutcome, Error, GrantTarget, Home, RefusalKind,
    Run, RunKey, Session, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, RamDisk, RamMedia};
use worth_query_ops::{ApprovalProgress, GateReadiness};

use super::fixture::{clock, grant, issuer, principal, EDITOR, HOME, VIEWER};

#[derive(Clone, Copy, Debug, Eq, PartialEq, WorthAbilities)]
#[worth(name = "qms.abilities")]
pub enum Role {
    Qa,
    Override,
}

#[derive(WorthEntity)]
#[worth(name = "qms.eco")]
pub struct Eco {
    pub revision: i64,
    pub released: i64,
}

#[derive(WorthEntity)]
#[worth(name = "qms.restricted")]
pub struct Restricted {
    #[worth(sensitive)]
    pub revision: i64,
}

#[derive(WorthAction)]
#[worth(name = "qms.edit", writes(Eco, Restricted))]
pub struct Edit {}

const QA: Ability = Role::Qa.ability();
const TWO: QuorumExpr = QuorumExpr::AtLeast {
    count: NonZeroU8::new(2).unwrap(),
    ability: QA,
    distinct_from_authors: true,
};

#[derive(WorthEntity)]
#[worth(name = "qms.basis")]
pub struct Revision {
    #[worth(sensitive)]
    revision: i64,
}

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "qms.revision", subject = Eco, output = Revision, reads(Eco::REVISION))]
pub struct RevisionOf;

#[derive(worth_query_decl::WorthApprovalCase)]
#[worth(name = "qms.restricted_revision", subject = Restricted, output = Revision, reads(Restricted::REVISION))]
pub struct RestrictedRevisionOf;

#[derive(WorthAction, Clone, Copy)]
#[worth(name = "qms.release", version = 2, writes(Eco), quorum = TWO, approves = RevisionOf)]
pub struct ReleaseEco {
    pub revision: i64,
}

#[derive(WorthAction, Clone, Copy)]
#[worth(name = "qms.release_restricted", writes(Restricted), quorum = TWO, approves = RestrictedRevisionOf)]
pub struct ReleaseRestricted {
    pub revision: i64,
}

#[derive(WorthAction)]
#[worth(name = "qms.override", writes(Eco), quorum = TWO, approves = RevisionOf, bypassable_by = Role::Override)]
pub struct Override {}

#[derive(WorthAction)]
#[worth(name = "qms.certify", writes(Eco::RELEASED, Eco::REVISION), quorum = TWO, approves = RevisionOf,
        fresh_auth(max_age_secs = 60, single_use))]
pub struct Certify {}

const INPUT: ReleaseEco = ReleaseEco { revision: 7 };
const KEYED: Option<worth_query_host::RunKey> =
    Some(RunKey::unbounded([5; 32]).with_request([3; 32]));

worth_program! {
    pub struct Qms;
    name: "qms",

    declare: [Eco, Restricted, Role, Edit, ReleaseEco, ReleaseRestricted, Override, Certify],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> Home<Qms> {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    configured(disk, config)
}

fn configured(disk: &RamDisk, config: HomeConfig) -> Home<Qms> {
    worth_query_open::HomeBuilder::<Qms>::new(
        RamMedia::new(disk),
        config.action_issuer::<Certify, _>(issuer()),
    )
    .bind_case::<Certify>(|reads, id, _| revision(reads, id))
    .bind_case::<ReleaseEco>(|reads, id, _| revision(reads, id))
    .bind_case::<ReleaseRestricted>(|reads, id, _| {
        let revision = reads
            .field(id, Restricted::REVISION)?
            .present()
            .ok_or_else(|| worth_query_host::Error::not_found_entity(id.id()))?;
        Ok(reads.case(Revision { revision }))
    })
    .bind_case::<Override>(|reads, id, _| revision(reads, id))
    .open()
    .unwrap()
    .0
}

fn revision<'read>(
    reads: &worth_query_host::Confined<'read, Qms, RevisionOf>,
    eco: EntityRef<Eco>,
) -> Result<worth_query_host::CaseOutput<'read, Revision>, Error> {
    let revision = reads
        .field(eco, Eco::REVISION)?
        .present()
        .ok_or_else(|| worth_query_host::Error::not_found_entity(eco.id()))?;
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
            .act(Run::fresh(author.principal(), Edit {}), |w, _| {
                w.insert(Eco {
                    revision: 7,
                    released: 0,
                })
            })
            .and_then(Acted::executed)
            .unwrap();
        let plan = author.plan_action(eco, INPUT).unwrap();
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
            .branches()
            .approval_readiness(self.plan.proposal())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1
    }

    fn release(&self, run: Option<worth_query_host::RunKey>) -> Result<Acted<()>, Error> {
        self.author.act(
            {
                let request = Run::approved(&self.plan);
                match run {
                    Some(key) => request.with_request_key(key),
                    None => request,
                }
            },
            |w, input| w.set(self.eco, Eco::RELEASED, input.revision),
        )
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
    let direct = r.author.act(Run::fresh(id, INPUT), |_, _| Ok(()));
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
        .plan_action(r.eco, ReleaseEco { revision: 8 })
        .unwrap();
    let changed = r.author.act(
        {
            let request = Run::approved(&changed_plan);
            match KEYED {
                Some(key) => request.with_request_key(key),
                None => request,
            }
        },
        |_, _| Ok(()),
    );
    assert!(matches!(changed.unwrap(), Acted::Conflict));
    r.author
        .history()
        .undo(&r.author.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        r.author.plan_action(r.eco, INPUT).unwrap().digest(),
        r.plan.digest()
    );
    assert_eq!(r.release(None).unwrap_err().kind(), RefusalKind::Approval);
}

#[test]
fn a_changed_payload_or_stored_field_refuses_before_running_writes() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    let id = r.eco.id();
    let refused = |plan| {
        r.author
            .act(Run::approved(plan), |_, _| -> Result<(), Error> {
                panic!("stale input reached the write")
            })
            .unwrap_err()
    };
    let changed = r
        .author
        .plan_action(r.eco, ReleaseEco { revision: 8 })
        .unwrap();
    assert_ne!(changed.digest(), r.plan.digest());
    assert_eq!(refused(&changed).kind(), RefusalKind::Approval);
    r.author
        .act(Run::fresh(id, Edit {}), |w, _| {
            w.set(r.eco, Eco::REVISION, 8)
        })
        .unwrap();
    assert_eq!(refused(&r.plan).kind(), RefusalKind::StalePlan);
    let current = r.author.plan_action(r.eco, INPUT).unwrap();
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
        .branches()
        .approval_readiness(current.proposal())
        .unwrap()
        .details()
        .approvals[0]
        .clone()
        .1;
    assert_eq!(progress.discarded.len(), 2);
    assert!(progress
        .discarded
        .iter()
        .all(|(_, why)| *why == ApprovalDiscard::PlanChanged));
}

mod execution;
