//! Corrupt stored status bytes (`0xFE`) in job and plugin records must be
//! refused rather than silently decoded as `DeadLettered`, `Closed`, or
//! `Suspended`.
use std::sync::Arc;
use std::time::Duration;

use worth_jobs::{
    AppendWebhook, ExternalCursor, InboxDelivery, JobDispatch, JobHost, JobRun, PluginHost,
    PluginId, PluginManifest, WebhookInbox, WebhookReply,
};
use worth_query_decl::{worth_program, BranchAuthorization, InlineBytes, RebacPolicy, WorthRecord};
use worth_query_host::{
    CursorKey, Derivation, Domain, Home, HomeConfig, ManualClock, RamDisk, RamMedia, Timestamp,
    Value,
};

use super::attempt_custody::{Published, Worker};
use super::lifecycle::Proof;
use super::plugin_mart::{
    ErpEvents, Mart, Order, Orders, Request as MartRequest, ShipOrder, Status, SyncOrder, Synced,
    Vault,
};
use super::plugin_world::{self, ERP};
use super::staging_world::{Extract, Import, Single};
use super::worker_control::{Artifact, Export};
use super::world::{
    self, Attach, Desk, Render, Rendering, Renderings, Request, Test, World, HOME, LEASE,
};

const CORRUPT_STATE: u64 = 0xFE;

#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(record = "worth.jobs.run", key(job))]
struct RawJobRun {
    job: InlineBytes<32>,
    origin: u64,
    ordinal: u64,
    requester: InlineBytes<16>,
    runtime: u64,
    until: Timestamp,
    progress: u64,
    uploads: InlineBytes<16384>,
    staged_count: u64,
    staged_bytes: u64,
    destination: u64,
    operation: u64,
    input: InlineBytes<32>,
    agent: InlineBytes<16>,
    grant: Option<InlineBytes<16>>,
    target: Option<InlineBytes<17>>,
    lease: u64,
    max_attempts: u64,
    state: u64,
    attempt: u64,
    effect: u64,
    expires_at: Timestamp,
    fenced: u64,
    result: Option<InlineBytes<32>>,
    intake: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq, WorthRecord)]
#[worth(record = "worth.jobs.plugin", key(plugin, slot))]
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
    struct TamperDesk;
    name: "desk",
    version: 1,
    entities: [Rendering, Artifact, Worker, Published],
    records: [RawJobRun],
    queries: [Renderings],
    actions: [Request, Attach],
    effects: [
        JobDispatch<Render>, JobDispatch<Export>, JobDispatch<Proof>,
        JobDispatch<Extract>, JobDispatch<Import>, JobDispatch<Single>,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

worth_program! {
    struct TamperMart;
    name: "mart",
    version: 1,
    entities: [Order, Vault],
    records: [JobRun, RawPluginRecord, WebhookInbox, ExternalCursor, WebhookReply],
    queries: [Orders],
    actions: [MartRequest, Synced, Status, AppendWebhook],
    effects: [JobDispatch<SyncOrder>, JobDispatch<ShipOrder>, InboxDelivery<ErpEvents>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[test]
fn unknown_job_status_byte_is_refused_never_decoded_as_dead_lettered_or_closed() -> Test {
    let w = World::new()?;
    let (mut worker, leases) = w.worker()?;
    let job = w.request(1, w.workload())?;
    worker.drain_due()?;
    let _leased = leases.try_recv()?;
    drop(worker);
    drop(leases);

    let World {
        clock,
        disk,
        custody,
        home,
        jobs,
        people,
    } = w;
    drop(jobs);
    home.close()?;
    drop(home);

    // Overwrite the stored JobRun.state field with unknown byte 0xFE.
    let (tamper, _) = Home::<TamperDesk>::open(RamMedia::new(&disk), world::config(HOME, &clock))?;
    let key = [Value::Bytes(worth_value::InlineBytes::try_new(
        job.to_bytes().to_vec(),
    )?)];
    tamper.govern(|g| {
        let mut raw = g
            .record::<RawJobRun>(&key)?
            .ok_or("missing stored JobRun record")?;
        raw.state = CORRUPT_STATE;
        g.put_record(raw)?;
        Ok::<_, Box<dyn std::error::Error>>(())
    })?;
    tamper.close()?;
    drop(tamper);

    let (home, _) = Home::<Desk>::open(RamMedia::new(&disk), world::config(HOME, &clock))?;
    let jobs = JobHost::open(home.clone(), custody.signer()?)?;
    let status = jobs.status(job);
    assert!(
        matches!(status, Err(worth_jobs::Error::Corrupt)),
        "unknown job state 0xFE must refuse as Corrupt, got {status:?}"
    );

    // Advancing past the lease and probing must NOT decode 0xFE as Probed::Closed
    // and re-issue a fresh attempt.
    let w = World {
        clock,
        disk,
        custody,
        home,
        jobs,
        people,
    };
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
fn unknown_plugin_status_byte_is_refused_never_decoded_as_suspended() -> Test {
    let clock = Arc::new(ManualClock::new(Timestamp::from_unix_micros(
        1_700_000_000_000_000,
    )));
    let disk = RamDisk::new();
    let cfg = HomeConfig::new(plugin_world::HOME, clock.clone(), CursorKey::new([5; 32]));
    let (home, _) = Home::<Mart>::open(RamMedia::new(&disk), cfg.clone())?;
    let publisher = plugin_world::key("publisher")?;
    let plugin_key = plugin_world::key("plugin")?;
    let manifest_spec = plugin_world::spec("erp", &plugin_key, ERP, 0x4552_5001);
    let signed = PluginManifest::new(manifest_spec)?.sign_pq(&publisher)?;
    let verified = PluginManifest::verify_pq(&signed, publisher.verifying_key(), &[])?;
    let idp_world = plugin_world::World::new()?;
    let installed = PluginHost::install(&home, &idp_world.idp, verified)?;
    assert_eq!(installed.plugin_id().as_str(), "erp");
    home.close()?;
    drop(home);

    // Overwrite slot 0 of the stored PluginRecord with unknown state 0xFE.
    let (tamper, _) = Home::<TamperMart>::open(RamMedia::new(&disk), cfg.clone())?;
    let digest = Derivation::new(Domain::Effect)
        .fixed(b"worth.jobs.plugin_id\0")
        .fixed(b"erp")
        .finish();
    let key = [
        Value::Bytes(worth_value::InlineBytes::try_new(digest.to_vec())?),
        Value::UInt(0),
    ];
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

    let (home, _) = Home::<Mart>::open(RamMedia::new(&disk), cfg)?;
    let id = PluginId::new("erp")?;
    let read = PluginHost::record(&home, &id);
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
    let home = worth_jobs::Error::from(worth_query_host::Error::ForeignView);
    assert!(home.source().is_some(), "Home error must expose .source()");
    assert!(home.to_string().contains("the home refused"));
}
