//! Corrupt stored status bytes (`0xFE`) in job and plugin records must be
//! refused rather than silently decoded as `DeadLettered`, `Closed`, or
//! `Suspended`.
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use worth_id::Domain;
use worth_jobs::{
    AppendWebhook, ExternalCursor, InboxDelivery, JobDispatch, JobHost, PluginHost, PluginId,
    PluginManifest, WebhookInbox, WebhookReply,
};
use worth_query_decl::lowering::Derivation;
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, InlineBytes, RebacPolicy, Rights, Timestamp,
    WorthRecord,
};
use worth_query_host::{Grant, GrantTarget, Home, MAIN};
use worth_query_open::{CursorKey, HomeBuilder, HomeConfig, ManualClock, RamDisk, RamMedia};

use super::attempt_custody::Worker;
use super::input_blobs::witnessed::{JointFile, JointFiles, ReadJoint};
use super::input_blobs::Restricted;
use super::lifecycle::Proof;
use super::output_families::{Field, Fields, Grid, ImportField, Solve, Tile, Tiles};
use super::plugin_mart::{
    self, Due, ErpEvents, FileDue, Filing, Filings, Mart, Order, Orders, RequestSync, ShipOrder,
    SyncOrder, Ticketing, Vault,
};
use super::plugin_world::{self, ERP};
use super::staging_world::{Extract, Import, Single};
use super::worker_control::{Archive, Artifact, Export, Scan};
use super::world::{
    checked, Briefing, Desk, Hold, Print, PrintCaseOf, Quote, Render, Rendering, Renderings, Test,
    World, LEASE,
};

const CORRUPT_STATE: u64 = 0xFE;

fn corrupt(raw: &mut RawJobRun) {
    raw.state = CORRUPT_STATE;
}

#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(name = "worth.jobs.run", key(job), governed)]
pub(super) struct RawJobRun {
    job: InlineBytes<32>,
    origin: u64,
    ordinal: u64,
    requester: InlineBytes<16>,
    requested_for: Option<u32>,
    answer_row: InlineBytes<16>,
    subject: InlineBytes<16>,
    evidence: InlineBytes<32>,
    purpose: u32,
    runtime: u64,
    until: Timestamp,
    progress: u64,
    uploads: InlineBytes<65536>,
    staged_count: u64,
    staged_bytes: u64,
    staged_parts: u64,
    staged_payload: u64,
    destination: u64,
    operation: u64,
    question: InlineBytes<32>,
    agent: InlineBytes<16>,
    grant: Option<InlineBytes<16>>,
    target: Option<InlineBytes<17>>,
    lease: u64,
    state: u64,
    attempt: u64,
    effect: u64,
    expires_at: Timestamp,
    fenced: u64,
    result: Option<InlineBytes<32>>,
    refusal: Option<InlineBytes<65536>>,
    intake: Option<u64>,
    pub(super) intake_disposition: u64,
    merge_commit: Option<InlineBytes<32>>,
    deadline: Option<Timestamp>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(name = "worth.jobs.plugin", key(plugin, slot), governed)]
struct RawPluginRecord {
    plugin: InlineBytes<32>,
    slot: u64,
    sequence: u64,
    generation: u64,
    changed: i64,
    publisher: InlineBytes<32>,
    signature: InlineBytes<4096>,
    recovery: InlineBytes<4096>,
    state: u64,
    digest: InlineBytes<32>,
    principal: InlineBytes<16>,
    manifest: InlineBytes<8192>,
}

worth_program! {
    pub(super) struct TamperDesk;
    name: "desk",
    version: 1,

    declare: [Quote, Rendering, Scan, Artifact, Restricted, Worker, Field, Tile, Print, PrintCaseOf, RawJobRun, Renderings, Fields, Tiles, JobDispatch<Solve>, JobDispatch<ImportField>, JobDispatch<Archive>, JobDispatch<Render>, JobDispatch<Export>, JobDispatch<Proof>,
        JobDispatch<Extract>, JobDispatch<Import>, JobDispatch<Single>, Briefing, Grid, JointFile, JointFiles, ReadJoint],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    struct TamperMart;
    name: "mart",
    version: 1,

    declare: [Order, Vault, Due, Filing, AppendWebhook, RawJobRun, RawPluginRecord, WebhookInbox, ExternalCursor, WebhookReply, Orders, Filings, JobDispatch<SyncOrder>, JobDispatch<ShipOrder>, InboxDelivery<ErpEvents>, Ticketing],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

/// Rewrites `job`'s stored run on the desk's `disk` as `change` leaves it.
pub(super) fn tamper_desk(
    disk: &RamDisk,
    cfg: HomeConfig,
    job: worth_jobs::JobId,
    change: impl Fn(&mut RawJobRun),
) -> Test {
    let desk = worth_query_open::HomeBuilder::<TamperDesk>::new(RamMedia::new(disk), cfg);
    tamper_job(checked(desk, &Hold::default()), job, change)
}

fn tamper_job<
    P: worth_query_decl::WorthProgram
        + worth_query_decl::lowering::Declares<worth_query_decl::lowering::Record, RawJobRun>,
>(
    stored: HomeBuilder<P>,
    job: worth_jobs::JobId,
    change: impl Fn(&mut RawJobRun),
) -> Test {
    let (tamper, _) = stored.open()?;
    let key = InlineBytes::<32>::new(job.to_bytes())?;
    tamper.govern(|g| {
        let mut raw = g
            .record::<RawJobRun>(&key)?
            .ok_or("missing stored JobRun")?;
        change(&mut raw);
        g.put_record(raw)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })?;
    tamper.close()?;
    Ok(())
}

#[test]
fn unknown_job_status_byte_is_refused_never_decoded_as_dead_lettered_or_closed() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    worker.drain_due()?;
    drop((leases.try_recv()?, worker, leases));

    let w = w.changed(|disk, cfg| tamper_desk(disk, cfg, job, corrupt))?;
    let status = w.jobs.status(&w.home.session(w.people.ana)?, job);
    assert!(
        matches!(status, Err(worth_jobs::Error::Corrupt)),
        "unknown job state 0xFE must refuse as Corrupt, got {status:?}"
    );
    let (mut worker, leases) = w.worker()?;
    w.clock.advance(LEASE + Duration::from_secs(10))?;
    worker.drain_due()?;
    assert!(
        leases.try_recv().is_err(),
        "probe of corrupt 0xFE job state must not decode as Closed and re-lease the job"
    );
    Ok(())
}

#[test]
fn substituted_subject_or_evidence_never_releases_a_lease() -> Test {
    for subject in [false, true] {
        let w = World::new()?;
        let job = w.request(1, w.workload())?;
        let other = InlineBytes::new(w.people.ana.to_le_bytes())?;
        let empty = InlineBytes::new([0; 32])?;
        let w = w.changed(|disk, cfg| {
            tamper_desk(disk, cfg, job, |raw| {
                if subject {
                    raw.subject = other.clone();
                } else {
                    raw.evidence = empty.clone();
                }
            })
        })?;
        let (mut worker, leases) = w.worker()?;
        worker.drain_due()?;
        assert!(leases.try_recv().is_err());
        let viewer = w.home.session(w.people.ana)?;
        assert!(matches!(
            w.jobs.status(&viewer, job)?,
            worth_jobs::JobStatus::RefusedAuthority { .. }
        ));
        assert_eq!(w.renderings()?, 0);
    }
    Ok(())
}

fn open_mart_with_erp() -> Test<(RamDisk, HomeConfig, Home<Mart>, PluginId)> {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(
        1_700_000_000_000_000,
    )));
    let disk = RamDisk::new();
    let cfg = HomeConfig::new(plugin_world::HOME, clock, CursorKey::new([5; 32]));
    let (home, _) = plugin_mart::checked_mart(worth_query_open::HomeBuilder::<Mart>::new(
        RamMedia::new(&disk),
        cfg.clone(),
    ))
    .open()?;
    let publisher = plugin_world::key("publisher")?;
    let plugin_key = plugin_world::key("plugin")?;
    let manifest_spec = plugin_world::spec("erp", &plugin_key, ERP, 0x4552_5001);
    let signed = PluginManifest::new(manifest_spec)?.sign_pq(&publisher)?;
    let verified = PluginManifest::verify_pq(&signed, publisher.verifying_key(), &[])?;
    let idp_world = plugin_world::World::new()?;
    let installed = PluginHost::install(&home, &idp_world.idp, verified)?;
    Ok((disk, cfg, home, installed.plugin_id().clone()))
}

#[test]
fn unknown_plugin_status_byte_is_refused_never_decoded_as_suspended() -> Test {
    let (disk, cfg, home, plugin_id) = open_mart_with_erp()?;
    assert_eq!(plugin_id.as_str(), "erp");
    home.close()?;
    drop(home);

    // Overwrite slot 0 of the stored PluginRecord with unknown state 0xFE.
    let stored =
        worth_query_open::HomeBuilder::<TamperMart>::new(RamMedia::new(&disk), cfg.clone());
    let (tamper, _) = plugin_mart::checked(stored).open()?;
    let digest = Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.plugin_id\0")
        .fixed(b"erp")
        .finish();
    let key = (InlineBytes::<32>::new(digest)?, 0_u64);
    tamper.govern(|g| {
        let mut raw = g
            .record::<RawPluginRecord>(&key)?
            .ok_or("missing stored PluginRecord")?;
        raw.state = CORRUPT_STATE;
        g.put_record(raw)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })?;
    tamper.close()?;
    drop(tamper);

    let (home, _) = plugin_mart::checked_mart(worth_query_open::HomeBuilder::<Mart>::new(
        RamMedia::new(&disk),
        cfg,
    ))
    .open()?;
    let read = PluginHost::record(&home, &plugin_id);
    assert!(
        matches!(read, Err(worth_jobs::Error::Corrupt)),
        "unknown plugin state 0xFE must refuse as Corrupt, got {read:?}"
    );
    Ok(())
}

#[test]
fn corrupt_and_wrapped_errors_expose_clean_display_and_source() {
    use std::error::Error as StdError;
    let corrupt = worth_jobs::Error::Corrupt;
    assert!(corrupt.source().is_none());
    assert!(corrupt.to_string().contains("unknown state"));
    let home = worth_jobs::Error::from(worth_query_host::Error::foreign_view());
    assert!(home.source().is_some(), "Home error must expose .source()");
    assert!(home.to_string().contains("the home refused"));
}

#[test]
fn corrupt_job_dispatched_to_mismatched_plugin_lane_is_not_overwritten_as_refused() -> Test {
    let (disk, cfg, home, plugin_id) = open_mart_with_erp()?;
    let requester = home.govern(|tx| tx.set_principal(b"requester", true))?.0;
    let other_agent = home.govern(|tx| tx.set_principal(b"other-agent", true))?.0;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"requester:scope"),
            requester,
            Rights::of(&[Ability::Read, Ability::Write]),
            GrantTarget::Scope(plugin_mart::SCOPE),
        ))
    })?;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"other-agent:scope"),
            other_agent,
            Rights::of(&[Ability::Read]),
            GrantTarget::Scope(plugin_mart::SCOPE),
        ))
    })?;
    // It may be told the question, but the lane is another principal's.
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"other-agent"),
            other_agent,
            Rights::of(&[Ability::Enter, Ability::Read]),
            GrantTarget::Branch(MAIN),
        ))
    })?;
    home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"requester"),
            requester,
            Rights::of(&[
                Ability::Enter,
                Ability::Commit,
                Ability::Read,
                Ability::Write,
            ]),
            GrantTarget::Branch(MAIN),
        ))
    })?;
    let session = home.session(requester)?;
    let due = session.act(FileDue { order: 77 })?;
    let jobs = JobHost::open(home.clone(), plugin_world::key("lease-signer")?)?;
    let job = session.execute_checked(
        &session.plan(RequestSync {
            due,
            workload: other_agent.to_le_bytes(),
            timeout_micros: u64::try_from(LEASE.as_micros()).unwrap_or(u64::MAX),
            max_attempts: 2,
        })?,
        None,
        |_| Ok::<(), worth_jobs::Error>(()),
    )?;
    drop(session);
    drop(jobs);
    home.close()?;
    drop(home);
    let stored =
        worth_query_open::HomeBuilder::<TamperMart>::new(RamMedia::new(&disk), cfg.clone());
    tamper_job(plugin_mart::checked(stored), job, corrupt)?;

    let (home, _) = plugin_mart::checked_mart(worth_query_open::HomeBuilder::<Mart>::new(
        RamMedia::new(&disk),
        cfg,
    ))
    .open()?;
    let jobs = JobHost::open(home.clone(), plugin_world::key("lease-signer")?)?;
    let (tx, rx) = mpsc::channel();
    let mut worker = PluginHost::serve_jobs::<Mart, SyncOrder>(
        &jobs,
        &plugin_id,
        worth_query_ops::HomeWorkerBuilder::new(&home),
        move |leased| {
            tx.send(leased)
                .map_err(|_| worth_jobs::Error::InvalidConfig)
        },
    )?
    .build()?;
    worker.drain_due()?;
    assert!(
        rx.try_recv().is_err(),
        "corrupt job must never be leased to a mismatched plugin lane"
    );
    let status = jobs.status(&home.session(requester)?, job);
    assert!(
        matches!(status, Err(worth_jobs::Error::Corrupt)),
        "corrupt 0xFE job dispatched to mismatched plugin lane must stay Corrupt and never be overwritten as Refused, got {status:?}"
    );
    Ok(())
}

#[test]
fn corrupt_job_attempt_checks_refuse_as_corrupt_not_stale_attempt() -> Test {
    // Disk 1: ask and lease at epoch 1, tamper state = 0xFE at epoch 2, reopen at epoch 3.
    let w1 = World::new()?;
    let (mut worker1, leases1) = w1.worker()?;
    let job = w1.request(1, w1.workload())?;
    worker1.drain_due()?;
    let _leased1 = leases1.try_recv()?;
    drop((worker1, leases1));
    let w1 = w1.changed(|disk, cfg| tamper_desk(disk, cfg, job, corrupt))?;
    let corrupt_jobs = &w1.jobs;

    // Disk 2: reach the same epoch and mint a valid signed lease with the same signer.
    let w2 = World::new()?;
    assert_eq!(w2.request(1, w2.workload())?, job);
    let mut w2 = w2.changed(|disk, cfg| {
        let desk = worth_query_open::HomeBuilder::<Desk>::new(RamMedia::new(disk), cfg)
            .provide_from(worth_jobs::JobDispatcher::open)
            .provide(super::world::DeskHooks::default());
        let (home, _) = checked(desk, &Hold::default()).open()?;
        let _ = home.govern(|tx| tx.set_principal(b"epoch-bump", true))?.0;
        Ok(home.close()?)
    })?;
    assert_eq!(
        worth_query_ops::OpsHome::new(&w2.home).recovery_epoch(),
        worth_query_ops::OpsHome::new(&w1.home).recovery_epoch()
    );
    w2.jobs = JobHost::open(w2.home.clone(), w1.custody.signer()?)?;
    let (mut worker2, leases2) = w2.worker()?;
    worker2.drain_due()?;
    let token = corrupt_jobs.verify(&leases2.try_recv()?.lease)?;

    let hb = corrupt_jobs.heartbeat(&token, None);
    assert!(matches!(hb, Err(worth_jobs::Error::Corrupt)), "got {hb:?}");
    let ack = corrupt_jobs.acknowledge_cancel(&token);
    assert!(
        matches!(ack, Err(worth_jobs::Error::Corrupt)),
        "got {ack:?}"
    );
    let done = corrupt_jobs.complete::<Render>(token, &1);
    assert!(
        matches!(done, Err(worth_jobs::Error::Corrupt)),
        "got {done:?}"
    );
    Ok(())
}
