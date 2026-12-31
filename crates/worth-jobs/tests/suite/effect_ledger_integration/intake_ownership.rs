//! Job intakes and webhook intakes may share one policy, but only the host
//! whose record names an intake can reject it.
use std::sync::Arc;
use std::time::Duration;
use worth_query_host::SnapshotRead;

use worth_jobs::{
    AdmissionMode, AppendWebhook, Error, ExternalCursor, ExternalVersion, InboxDelivery,
    InboxStatus, JobAuthority, JobDispatch, JobHost, JobOptions, JobRun, JobStatus,
    OutOfOrderPolicy, StagingPolicy, WebhookAdmission, WebhookConfig, WebhookInbox, WebhookReply,
    WorthJob, WorthWebhook, WorthWebhookIngress,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, EvidenceRef, PurposeId,
    RebacPolicy, Rights, Timestamp, WorthAction, WorthBinaryValue, WorthEntity,
};
use worth_query_host::{Confined, Grant, GrantTarget, HomeId, Run, MAIN};
use worth_query_open::{CursorKey, HomeConfig, ManualClock, RamDisk, RamMedia};

use super::signing_key;
use crate::suite::webhook_world::{signed, Test, World, SECRET};

const SHARED_PURPOSE: PurposeId = PurposeId::new(88);
const SHARED_POLICY: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/shared",
    max_open_branches: 4,
    require_quorum: false,
};

#[derive(WorthEntity)]
#[worth(name = "mixed.entry")]
struct Entry {
    tag: BoundedString<32>,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "mixed.reading", question = EntityRef<Entry>, output = Payload, reads(Entry::TAG),
        memo(Entry::TAG))]
struct Reading;

impl Reading {
    fn evaluate(
        r: &Confined<'_, Mixed, Self>,
        entry: &EntityRef<Entry>,
    ) -> Result<
        Payload,
        worth_query_host::Demanded<<Self as worth_query_decl::WorthProducer>::Refusal>,
    > {
        let entry = *entry;
        let tag = r.field(entry, Entry::TAG)?.present();
        let tag = tag.ok_or_else(|| worth_query_host::Error::not_found_entity(entry.id()))?;
        let seq = u64::try_from(tag.as_str().len()).unwrap_or(u64::MAX);
        Ok(Payload { seq })
    }
}

#[derive(WorthEntity)]
#[worth(name = "mixed.verdict", answers = Reading)]
struct Verdict {
    entry: EntityRef<Entry>,
    #[worth(evidence)]
    asked: EvidenceRef<Reading>,
    #[worth(answer = job)]
    seq: Option<u64>,
}

#[derive(WorthAction)]
#[worth(name = "mixed.file", writes(Entry))]
struct File {}

#[derive(WorthAction)]
#[worth(name = "mixed.request", writes(Verdict, JobRun), effect = external)]
struct RequestJob {}

#[derive(WorthAction)]
#[worth(
    name = "mixed.admit_hook", basis = reviewed,
    writes(Entry, WebhookInbox, ExternalCursor, WebhookReply)
)]
struct AdmitHook {}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(name = "mixed.payload")]
struct Payload {
    seq: u64,
}

struct StagedJob;
impl WorthJob for StagedJob {
    const DESTINATION: u64 = 0x5348_0001;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = SHARED_PURPOSE;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(SHARED_POLICY);
    type Answer = Verdict;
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
    entities: [Entry, Verdict],
    records: [JobRun, WebhookInbox, ExternalCursor, WebhookReply],
    actions: [File, RequestJob, AdmitHook, AppendWebhook],
    recipes: [Reading],
    effects: [JobDispatch<StagedJob>, InboxDelivery<StagedHook>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn an_intake_is_rejected_only_by_the_host_whose_record_names_it() -> Test {
    let disk = RamDisk::new();
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(
        1_700_000_000_000_000,
    )));
    let (home, _) = worth_query_open::HomeBuilder::<Mixed>::new(
        RamMedia::new(&disk),
        HomeConfig::new(
            HomeId::from_bytes([91; 16]),
            clock,
            CursorKey::new([91; 32]),
        ),
    )
    .bind_recipe::<Reading>(Reading::evaluate)
    .bind_answer_check::<Verdict>(|_, _, _, _| Ok(()))
    .open()?;
    let keys = World::new()?;
    let signer = signing_key(&keys, "mixed-jobs")?;
    let jobs = JobHost::open(home.clone(), signer)?;
    let ingress = WorthWebhookIngress::open(home.clone())?;

    let scope = worth_query_decl::ScopeKey::named("mixed");
    let requester = home.govern(|tx| tx.set_principal(b"requester", true))?.0;
    let worker = home.govern(|tx| tx.set_principal(b"worker", true))?.0;
    let reviewer = home.govern(|tx| tx.set_principal(b"reviewer", true))?.0;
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
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(id),
                who,
                rights,
                GrantTarget::Branch(MAIN),
            ))
        })?;
    }
    for (id, who) in [(&b"wrk-scope"[..], worker), (b"req-scope", requester)] {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(id),
                who,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(scope),
            ))
        })?;
    }

    let (tx, rx) = std::sync::mpsc::channel();
    let mut runner = jobs
        .serve::<StagedJob>(
            worth_query_ops::HomeWorkerBuilder::new(&home),
            move |leased| tx.send(leased.lease).map_err(|_| Error::InvalidConfig),
        )?
        .build()?;
    let req = home.session(requester)?;
    let filed = req.act(Run::fresh(requester, File {}), |d, _| {
        let tag = BoundedString::new("staged-job")?;
        d.in_scope(scope).insert(Entry { tag })
    })?;
    let entry = filed.executed()?.0;
    let options = JobOptions {
        authority: JobAuthority::Workload(worker),
        timeout: Duration::from_secs(60),
        max_attempts: 3,
    };
    let job = req
        .try_act::<_, _, Error>(Run::fresh(entry, RequestJob {}), |d, _| {
            let asked = d.request_answer::<Verdict>(entry)?;
            jobs.dispatch::<StagedJob>(d, &asked, options)
        })?
        .executed()?
        .0;
    runner.drain_due()?;
    let lease = rx.try_recv()?;
    let token = jobs.verify(&lease)?;
    jobs.complete::<StagedJob>(token, &1)?;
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
