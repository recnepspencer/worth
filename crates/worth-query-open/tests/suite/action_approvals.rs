//! A QMS release changes a stored revision under a two-of-three QA quorum.

use worth_query_ops::OpsReadinessExt;
use worth_query_ops::OpsSessionExt;
mod authors;
mod currentness;

use std::num::NonZeroU8;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex, OnceLock};
use std::time::Duration;

use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, EntityRef, QuorumExpr, RebacPolicy,
    WorthAbilities, WorthAction, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{
    ApprovalDiscard, ApprovalOutcome, Draft, Error, GrantTarget, Home, IdempotencyKey,
    InstalledAction, Plan, RefusalKind, Session, SnapshotRead, MAIN,
};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};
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

#[derive(Clone, Default)]
pub enum MidAttempt {
    #[default]
    None,
    PanicStale,
    ReviseEco(EntityRef<Eco>, i64),
    RevokeTwoQa,
    AdvanceClock(Arc<ManualClock>, Duration),
    WaitBarrier(Arc<Barrier>),
    FailNotFound(EntityId),
}

#[derive(Clone, Default)]
pub struct QmsHooks {
    pub calls: Arc<AtomicUsize>,
    pub certify_calls: Arc<AtomicUsize>,
    pub certify_set_revision: Arc<AtomicBool>,
    pub mid: Arc<Mutex<MidAttempt>>,
    pub home: Arc<OnceLock<Home<Qms>>>,
    pub author_id: Arc<OnceLock<EntityId>>,
}

impl QmsHooks {
    fn run_mid(&self) -> Result<(), Error> {
        let count = self.calls.fetch_add(1, Ordering::SeqCst);
        let action = self.mid.lock().unwrap().clone();
        match action {
            MidAttempt::None => Ok(()),
            MidAttempt::PanicStale => panic!("stale input reached the write"),
            MidAttempt::ReviseEco(eco, rev) => {
                if count == 0 {
                    let home = self.home.get().unwrap();
                    let who = *self.author_id.get().unwrap();
                    home.session(who)?.act(SetEcoRevision {
                        row: eco,
                        value: rev,
                    })?;
                }
                Ok(())
            }
            MidAttempt::RevokeTwoQa => {
                if count == 0 {
                    let home = self.home.get().unwrap();
                    home.govern(|tx| {
                        tx.revoke(
                            GrantTarget::Branch(MAIN),
                            worth_query_host::grant_named(b"two.qa"),
                        )
                    })?;
                }
                Ok(())
            }
            MidAttempt::AdvanceClock(clk, dur) => {
                if count == 0 {
                    clk.advance(dur).unwrap();
                }
                Ok(())
            }
            MidAttempt::WaitBarrier(b) => {
                if count < 2 {
                    b.wait();
                }
                Ok(())
            }
            MidAttempt::FailNotFound(id) => Err(worth_query_host::Error::not_found_entity(id)),
        }
    }
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "qms.edit_op")]
#[repr(u8)]
pub enum QmsEditOp {
    InsertRestricted {
        revision: i64,
    } = 1,
    DeleteRestricted {
        row: EntityRef<Restricted>,
    } = 2,
    SetRestrictedRevision {
        row: EntityRef<Restricted>,
        revision: i64,
    } = 3,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Ord, PartialOrd, worth_query_decl::WorthKey)]
#[worth(name="receipt.qms_edit_out",version=1,life=owner)]
pub struct QmsEditOut {
    pub restricted: worth_query_decl::BoundedVec<EntityRef<Restricted>, 4096>,
}

#[worth_query_host::action(name = "qms.edit", writes(Eco, Restricted))]
pub fn edit(
    d: &mut Draft<'_, Qms, Edit>,
    ops: worth_query_decl::BoundedVec<QmsEditOp, 4096>,
) -> Result<QmsEditOut, Error> {
    let mut out = QmsEditOut::default();
    for op in ops.as_slice().iter().cloned() {
        match op {
            QmsEditOp::InsertRestricted { revision } => {
                out.restricted
                    .try_push(d.insert(Restricted { revision })?)?;
            }
            QmsEditOp::DeleteRestricted { row } => d.delete(row)?,
            QmsEditOp::SetRestrictedRevision { row, revision } => {
                d.set(row, Restricted::REVISION, revision)?;
            }
        }
    }
    Ok(out)
}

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
#[worth(name = "qms.release", version = 2, subject = eco, writes(Eco), quorum = TWO, approves = RevisionOf)]
pub struct ReleaseEco {
    pub eco: EntityRef<Eco>,
    pub revision: i64,
}

impl InstalledAction<Qms> for ReleaseEco {
    type Made = ();
    type Refusal = Error;

    fn apply(
        w: &mut Draft<'_, Qms, Self>,
        input: Self,
        resources: &(Arc<QmsHooks>,),
    ) -> Result<Self::Made, Self::Refusal> {
        resources.0.run_mid()?;
        w.set(input.eco, Eco::RELEASED, input.revision)
    }
}

#[derive(WorthAction, Clone, Copy)]
#[worth(name = "qms.release_restricted", subject = target, writes(Restricted), quorum = TWO, approves = RestrictedRevisionOf)]
pub struct ReleaseRestricted {
    pub target: EntityRef<Restricted>,
    pub revision: i64,
}

impl InstalledAction<Qms> for ReleaseRestricted {
    type Made = ();
    type Refusal = Error;

    fn apply(
        _w: &mut Draft<'_, Qms, Self>,
        _input: Self,
        resources: &(Arc<QmsHooks>,),
    ) -> Result<Self::Made, Self::Refusal> {
        resources.0.run_mid()
    }
}

#[derive(WorthAction, Clone, Copy)]
#[worth(name = "qms.override", subject = eco, writes(Eco), quorum = TWO, approves = RevisionOf, bypassable_by = Role::Override)]
pub struct Override {
    pub eco: EntityRef<Eco>,
}

impl InstalledAction<Qms> for Override {
    type Made = ();
    type Refusal = Error;

    fn apply(
        _w: &mut Draft<'_, Qms, Self>,
        _input: Self,
        _resources: &(Arc<QmsHooks>,),
    ) -> Result<Self::Made, Self::Refusal> {
        Ok(())
    }
}

#[derive(WorthAction, Clone, Copy)]
#[worth(name = "qms.certify", subject = eco, writes(Eco::RELEASED, Eco::REVISION), quorum = TWO, approves = RevisionOf,
        fresh_auth(max_age_secs = 60, single_use))]
pub struct Certify {
    pub eco: EntityRef<Eco>,
}

impl InstalledAction<Qms> for Certify {
    type Made = ();
    type Refusal = Error;

    fn apply(
        d: &mut Draft<'_, Qms, Self>,
        input: Self,
        resources: &(Arc<QmsHooks>,),
    ) -> Result<Self::Made, Self::Refusal> {
        let hooks = &resources.0;
        hooks.certify_calls.fetch_add(1, Ordering::SeqCst);
        if hooks.certify_set_revision.load(Ordering::SeqCst) {
            d.set(input.eco, Eco::REVISION, 8)
        } else {
            d.set(input.eco, Eco::RELEASED, 7)
        }
    }
}

fn input_for(eco: EntityRef<Eco>) -> ReleaseEco {
    ReleaseEco { eco, revision: 7 }
}
const KEYED: Option<worth_query_host::IdempotencyKey> = Some(IdempotencyKey::unbounded([5; 32]));

#[worth_query_host::action(name = "qms.insert_eco", writes(Eco))]
pub fn insert_eco(
    d: &mut worth_query_host::Draft<'_, Qms, InsertEco>,
    scope: Option<u64>,
    revision: i64,
    released: i64,
) -> Result<worth_query_decl::EntityRef<Eco>, worth_query_host::Error> {
    match scope {
        Some(s) => d
            .in_scope(worth_query_decl::ScopeKey::__from_raw_storage(s))
            .insert(Eco { revision, released }),
        None => d.insert(Eco { revision, released }),
    }
}

#[worth_query_host::action(name = "qms.set_eco_revision", writes(Eco::REVISION))]
pub fn set_eco_revision(
    d: &mut worth_query_host::Draft<'_, Qms, SetEcoRevision>,
    row: worth_query_decl::EntityRef<Eco>,
    value: i64,
) -> Result<(), worth_query_host::Error> {
    d.set(row, Eco::REVISION, value)
}

worth_program! {
    pub struct Qms;
    name: "qms",
    resources: [QmsHooks],
    declare: [Eco, Restricted, Role, Edit, ReleaseEco, ReleaseRestricted, Override, Certify, InsertEco, SetEcoRevision],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

fn open(disk: &RamDisk) -> (Home<Qms>, QmsHooks) {
    let config = HomeConfig::new(HOME, clock(), CursorKey::new([7; 32]));
    configured(disk, config)
}

fn configured(disk: &RamDisk, config: HomeConfig) -> (Home<Qms>, QmsHooks) {
    let hooks = QmsHooks::default();
    let home = worth_query_open::HomeBuilder::<Qms>::new(
        RamMedia::new(disk),
        config.action_issuer::<Certify, _>(issuer()),
    )
    .provide(hooks.clone())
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
    .0;
    (home, hooks)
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
    hooks: QmsHooks,
    author: Session<Qms>,
    qa: [Session<Qms>; 3],
    eco: EntityRef<Eco>,
    plan: Plan<ReleaseEco>,
}

impl Review {
    fn new(disk: &RamDisk) -> Self {
        Self::on(open(disk))
    }

    fn on((home, hooks): (Home<Qms>, QmsHooks)) -> Self {
        let author_id = principal(&home, "author", EDITOR);
        let author = home.session(author_id).unwrap();
        let _ = hooks.author_id.set(author_id);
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
        let eco = author
            .act(InsertEco {
                scope: None,
                revision: 7,
                released: 0,
            })
            .unwrap();
        let plan = author.plan(input_for(eco)).unwrap();
        Self {
            home,
            hooks,
            author,
            qa,
            eco,
            plan,
        }
    }

    fn approve(&self, index: usize) {
        self.qa[index]
            .branches()
            .approve(self.plan.proposal().unwrap())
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
            .approval_readiness(self.plan.proposal().unwrap())
            .unwrap()
            .details()
            .approvals[0]
            .clone()
            .1
    }

    fn release(
        &self,
        run: Option<worth_query_host::IdempotencyKey>,
    ) -> Result<(), worth_query_host::Refused> {
        self.author.execute(
            &match run {
                Some(key) => self.plan.clone().keyed(key),
                None => self.plan.clone(),
            },
            None,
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
    let direct = r.author.act(input_for(r.eco));
    assert_eq!(direct.unwrap_err().kind(), RefusalKind::Approval);
    assert!(r
        .author
        .branches()
        .approve(r.plan.proposal().unwrap())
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
            .approve(r.plan.proposal().unwrap())
            .map(|vote| vote.outcome())
            .unwrap(),
        ApprovalOutcome::Discarded(ApprovalDiscard::AuthorCannotApprove)
    );
    assert_eq!(
        r.qa[0]
            .branches()
            .approve(r.plan.proposal().unwrap())
            .map(|vote| vote.outcome())
            .unwrap(),
        ApprovalOutcome::Counted
    );
    assert_eq!(
        r.qa[0]
            .branches()
            .approve(r.plan.proposal().unwrap())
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
    r.release(KEYED).unwrap();
    assert_eq!(r.author.pin().unwrap().view(r.eco).unwrap().released, 7);
    let log = r.author.commit_log(None, 1).unwrap();
    assert_eq!(log.records()[0].approvers().len(), 2);
    r.release(KEYED).unwrap();
    let changed_plan = r
        .author
        .plan(ReleaseEco {
            eco: r.eco,
            revision: 8,
        })
        .unwrap();
    let changed = r.author.execute(
        &match KEYED {
            Some(key) => changed_plan.clone().keyed(key),
            None => changed_plan.clone(),
        },
        None,
    );
    assert!(matches!(
        changed,
        Err(worth_query_host::Refused::IdempotencyConflict {})
    ));
    r.author
        .history()
        .undo(&r.author.branch_head().unwrap())
        .unwrap();
    assert_eq!(
        r.author.plan(input_for(r.eco)).unwrap().digest(),
        r.plan.digest()
    );
    assert_eq!(r.release(None).unwrap_err().kind(), RefusalKind::Approval);
}

#[test]
fn a_changed_payload_or_stored_field_refuses_before_running_writes() {
    let r = Review::new(&RamDisk::new());
    r.approve_pair();
    *r.hooks.mid.lock().unwrap() = MidAttempt::PanicStale;
    let refused = |plan| r.author.execute(plan, None).unwrap_err();
    let changed = r
        .author
        .plan(ReleaseEco {
            eco: r.eco,
            revision: 8,
        })
        .unwrap();
    assert_ne!(changed.digest(), r.plan.digest());
    assert_eq!(refused(&changed).kind(), RefusalKind::Approval);
    r.author
        .act(SetEcoRevision {
            row: r.eco,
            value: 8,
        })
        .unwrap();
    assert_eq!(refused(&r.plan).kind(), RefusalKind::StalePlan);
    let current = r.author.plan(input_for(r.eco)).unwrap();
    assert_ne!(current.digest(), r.plan.digest());
    assert_eq!(
        r.qa[2]
            .branches()
            .approve(r.plan.proposal().unwrap())
            .map(|vote| vote.outcome())
            .unwrap_err()
            .kind(),
        RefusalKind::StalePlan
    );
    let progress = r
        .author
        .branches()
        .approval_readiness(current.proposal().unwrap())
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
