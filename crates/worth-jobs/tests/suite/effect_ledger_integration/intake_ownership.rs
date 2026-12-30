//! Job intakes and webhook intakes may share one policy, but only the host
//! whose record names an intake can reject it.
use std::sync::Arc;
use std::time::Duration;

use worth_jobs::{
    enqueue, AdmissionMode, AppendWebhook, Error, ExternalCursor, ExternalVersion, InboxDelivery,
    InboxStatus, JobAuthority, JobDispatch, JobHost, JobOptions, JobRun, JobStatus,
    OutOfOrderPolicy, StagingPolicy, WebhookAdmission, WebhookConfig, WebhookInbox, WebhookReply,
    WorthJob, WorthWebhook, WorthWebhookIngress,
};
use worth_query_decl::{
    worth_program, BoundedString, BranchAuthorization, PurposeId, RebacPolicy, WorthAction,
    WorthBinaryValue, WorthSchema,
};
use worth_query_host::{
    Ability, CursorKey, Grant, GrantTarget, Home, HomeConfig, HomeId, ManualClock, RamDisk,
    RamMedia, Rights, Run, Timestamp, MAIN,
};

use super::signing_key;
use crate::suite::webhook_world::{signed, Test, World, SECRET};

const SHARED_PURPOSE: PurposeId = PurposeId::new(88);
const SHARED_POLICY: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/shared",
    max_open_branches: 4,
    require_quorum: false,
};

#[derive(WorthSchema)]
#[worth(entity = "mixed.entry")]
struct Entry {
    tag: BoundedString<32>,
}

#[derive(WorthAction)]
#[worth(action = "mixed.request", writes(JobRun), effect = external)]
struct RequestJob {}

#[derive(WorthAction)]
#[worth(action = "mixed.admit_job", basis = reviewed, writes(Entry, JobRun))]
struct AdmitJob {}

#[derive(WorthAction)]
#[worth(
    action = "mixed.admit_hook", basis = reviewed,
    writes(Entry, WebhookInbox, ExternalCursor, WebhookReply)
)]
struct AdmitHook {}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "mixed.payload")]
struct Payload {
    seq: u64,
}

struct StagedJob;
impl WorthJob for StagedJob {
    const DESTINATION: u64 = 0x5348_0001;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = SHARED_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(SHARED_POLICY);
    type Input = Payload;
    type Output = Payload;
    type Admit = AdmitJob;
}

struct StagedHook;
impl WorthWebhook for StagedHook {
    const PROVIDER: &'static str = "mixed-hook";
    const DESTINATION: u64 = 0x5348_0002;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = SHARED_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(SHARED_POLICY);
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = Payload;
    type Admit = AdmitHook;

    fn version(event: &Payload) -> ExternalVersion {
        ExternalVersion {
            subject: b"mixed".to_vec(),
            seq: event.seq,
        }
    }
}

worth_program! {
    struct Mixed;
    name: "mixed.ownership",
    version: 1,
    entities: [Entry],
    records: [JobRun, WebhookInbox, ExternalCursor, WebhookReply],
    actions: [RequestJob, AdmitJob, AdmitHook, AppendWebhook],
    effects: [JobDispatch<StagedJob>, InboxDelivery<StagedHook>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_intake_is_rejected_only_by_the_host_whose_record_names_it() -> Test {
    let disk = RamDisk::new();
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(
        1_700_000_000_000_000,
    )));
    let (home, _) = Home::<Mixed>::open(
        RamMedia::new(&disk),
        HomeConfig::new(
            HomeId::from_bytes([91; 16]),
            clock,
            CursorKey::new([91; 32]),
        ),
    )?;
    let keys = World::new()?;
    let signer = signing_key(&keys, "mixed-jobs")?;
    let jobs = JobHost::open(home.clone(), signer)?;
    let ingress = WorthWebhookIngress::open(home.clone())?;

    let scope = worth_query_decl::ScopeKey::named("mixed");
    let g = home.governance();
    let requester = g.register_principal(b"requester")?;
    let worker = g.register_principal(b"worker")?;
    let reviewer = g.register_principal(b"reviewer")?;
    let all = Rights::of(&[
        Ability::Enter,
        Ability::Read,
        Ability::Write,
        Ability::Commit,
        Ability::Fork,
        Ability::Delete,
        Ability::Merge,
    ]);
    for (id, who, rights) in [
        (b"req".as_slice(), requester, all),
        (b"rev".as_slice(), reviewer, all),
        (
            b"wrk".as_slice(),
            worker,
            Rights::of(&[Ability::Enter, Ability::Read]),
        ),
    ] {
        g.grant(&Grant::allow(
            g.grant_id(id),
            who,
            rights,
            GrantTarget::Branch(MAIN),
        ))?;
    }
    g.grant(&Grant::allow(
        g.grant_id(b"wrk-scope"),
        worker,
        Rights::of(&[Ability::Read, Ability::Write]),
        GrantTarget::Scope(scope),
    ))?;

    let (tx, rx) = std::sync::mpsc::channel();
    let mut runner = jobs
        .serve::<StagedJob>(home.worker(), move |leased| {
            tx.send(leased.lease).map_err(|_| Error::InvalidConfig)
        })?
        .build()?;
    let req = home.session(requester)?;
    let job = req
        .try_act::<RequestJob, _, Error>(Run::Fresh, requester, None, |d| {
            enqueue::<StagedJob>(
                d,
                &Payload { seq: 1 },
                JobOptions {
                    authority: JobAuthority::Workload(worker),
                    timeout: Duration::from_secs(60),
                    max_attempts: 3,
                },
            )
        })?
        .executed()?
        .0;
    runner.drain_due()?;
    let lease = rx.try_recv()?;
    let token = jobs.verify(&lease)?;
    jobs.complete_job::<StagedJob>(token, &Payload { seq: 1 }, |d, _, _| {
        d.in_scope(scope);
        d.insert(Entry {
            tag: BoundedString::new("staged-job")?,
        })?;
        Ok(())
    })?;
    let JobStatus::Quarantined { branch, .. } = jobs.status(&req, job)? else {
        return Err("expected Quarantined job".into());
    };

    // A delivery's intake, under the same policy.
    let config = WebhookConfig::new(keys.hmac(SECRET, None)?, worker);
    let mount = ingress.mount::<StagedHook, _>(
        config,
        WebhookAdmission::new(move |d, event: &Payload| {
            d.in_scope(scope);
            let tag = BoundedString::new(format!("hook-{}", event.seq))?;
            d.insert(Entry { tag })?;
            Ok(())
        }),
    )?;
    let body = worth_value::encode_column(&Payload { seq: 1 })?.into_vec();
    let seconds = u64::try_from(home.clock()?.unix_micros() / 1_000_000)?;
    let sent = signed(SECRET, "mixed-1", seconds, &body)?;
    let key = mount.receive(&sent, &body)?.key;
    let InboxStatus::Quarantined { branch_id } = mount.admit(key)? else {
        return Err("expected a quarantined delivery".into());
    };

    let rev = home.session(reviewer)?;
    let (job_intakes, hook_intakes) = (jobs.intakes(), ingress.intakes());
    let err = hook_intakes.reject(SHARED_POLICY, &rev, branch);
    assert!(matches!(err, Err(Error::UnknownIntake)), "{err:?}");
    let err = job_intakes.reject(SHARED_POLICY, &rev, branch_id);
    assert!(matches!(err, Err(Error::UnknownIntake)), "{err:?}");
    assert_eq!(job_intakes.open_intakes(SHARED_POLICY)?.len(), 2);
    assert!(
        matches!(jobs.status(&req, job)?, JobStatus::Quarantined { branch: b, .. } if b == branch)
    );

    job_intakes.reject(SHARED_POLICY, &rev, branch)?;
    assert!(matches!(
        jobs.status(&req, job)?,
        JobStatus::IntakeSettled { .. }
    ));
    hook_intakes.reject(SHARED_POLICY, &rev, branch_id)?;
    assert!(job_intakes.open_intakes(SHARED_POLICY)?.is_empty());
    Ok(())
}
