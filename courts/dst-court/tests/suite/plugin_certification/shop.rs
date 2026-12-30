//! A shop's program: mirrored rows a plugin syncs by jobs and status
//! events, and ledger rows in a vault no plugin is granted.
use std::sync::Arc;
use std::time::Duration;

use worth_jobs::{
    AdmissionMode, AppendWebhook, ExternalCursor, ExternalVersion, GrantSpec, JobDispatch, JobRun,
    OutOfOrderPolicy, PluginAdmission, PluginManifestSpec, PluginRecord, WebhookInbox,
    WebhookReply, WebhookRouteSpec, WorthJob, WorthWebhook,
};
use worth_query_decl::{
    worth_program, BranchAuthorization, RebacPolicy, WorthAction, WorthBinaryValue, WorthQuery,
    WorthSchema,
};
use worth_query_host::{
    Ability, CursorKey, EntityId, GrantTarget, HomeConfig, HomeId, KmsScope, LocalKmsProvider,
    ManualClock, PurposeId, Rights, ScopeKey, MAIN,
};
use worth_sso::HybridSigningKey;
use worth_value::{MasterKey, SecretBinding};

pub const HOME: HomeId = HomeId::from_bytes([71; 16]);
pub const IDP: HomeId = HomeId::from_bytes([72; 16]);
pub const FORK: HomeId = HomeId::from_bytes([73; 16]);
/// The mirrored rows, which the plugin reads and writes.
pub const SCOPE: ScopeKey = ScopeKey::__from_raw_storage(31);
/// The ledger, outside every plugin's grants.
pub const VAULT: ScopeKey = ScopeKey::__from_raw_storage(32);
pub const SYNC: PurposeId = PurposeId::new(41);
pub const LEASE: Duration = Duration::from_secs(60);
/// The mirrored row a job's result writes, and the one events write.
pub const JOB_ROW: u64 = 1;
pub const EVENT_ROW: u64 = 9;

#[derive(WorthSchema)]
#[worth(entity = "shop.mirror")]
pub struct Mirror {
    pub key: u64,
    pub seq: u64,
}

#[derive(WorthSchema)]
#[worth(entity = "shop.ledger")]
pub struct Ledger {
    pub secret: u64,
}

#[derive(WorthQuery)]
#[worth(query = "shop.mirrors", from = Mirror, ability = Read, order_by(seq))]
pub struct Mirrors;

#[derive(WorthQuery)]
#[worth(query = "shop.ledgers", from = Ledger, ability = Read, order_by(secret))]
pub struct Ledgers;

#[derive(WorthAction)]
#[worth(action = "shop.request", writes(JobRun), effect = external)]
pub struct Request {}

#[derive(WorthAction)]
#[worth(action = "shop.sync", writes(Mirror, JobRun))]
pub struct Synced {}

#[derive(WorthAction)]
#[worth(action = "shop.sync_staged", basis = reviewed, writes(Mirror, JobRun))]
pub struct StageSynced {}

#[derive(WorthAction)]
#[worth(
    action = "shop.status",
    writes(Mirror, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub struct Status {}

#[derive(WorthAction)]
#[worth(action = "shop.book", writes(Ledger))]
pub struct Book {}

worth_program! {
    pub struct Shop;
    name: "shop",
    version: 1,
    entities: [Mirror, Ledger],
    records: [JobRun, PluginRecord, WebhookInbox, ExternalCursor, WebhookReply],
    queries: [Mirrors, Ledgers],
    actions: [Request, Synced, StageSynced, Status, Book, AppendWebhook],
    effects: [JobDispatch<Sync>, JobDispatch<ReviewedSync>, worth_jobs::InboxDelivery<Events>],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, WorthBinaryValue)]
#[worth(namespace = "shop.row")]
pub struct Row {
    pub key: u64,
    pub seq: u64,
}

/// Syncs one mirrored row.
pub struct Sync;

impl WorthJob for Sync {
    const DESTINATION: u64 = 0x5359_4e43;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = SYNC;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Input = Row;
    type Output = Row;
    type Admit = Synced;
}

pub const REVIEW: worth_jobs::StagingPolicy = worth_jobs::StagingPolicy {
    branch_prefix: "intake/mirror",
    max_open_branches: 1,
    require_quorum: true,
};

pub struct ReviewedSync;

impl WorthJob for ReviewedSync {
    const DESTINATION: u64 = Sync::DESTINATION;
    const OPERATION: u64 = 2;
    const PURPOSE: PurposeId = SYNC;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(REVIEW);
    type Input = Row;
    type Output = Row;
    type Admit = StageSynced;
}

/// The upstream's status events, which the plugin relays signed.
pub struct Events;

impl WorthWebhook for Events {
    const PROVIDER: &'static str = "upstream";
    const DESTINATION: u64 = 0x5354_4154;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = SYNC;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = Row;
    type Admit = Status;

    fn version(event: &Row) -> ExternalVersion {
        ExternalVersion {
            subject: event.key.to_le_bytes().to_vec(),
            seq: event.seq,
        }
    }
}

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([3; 32]))
}

/// A fresh hybrid key under `label`, never stored.
pub fn key(label: &'static str) -> HybridSigningKey {
    let kms = LocalKmsProvider::from_master_key(MasterKey::hybrid([23; 32]));
    let scope = KmsScope::new("shop.keys").expect("a scope");
    let binding = SecretBinding {
        home: HOME,
        entity: EntityId::from_le_bytes([0; 16]),
        aspect: "shop.keys",
        field: label,
        scope: &scope,
    };
    HybridSigningKey::create(&kms, binding).expect("a key").0
}

/// The plugin's manifest: it commits on `MAIN`, keeps the mirrored rows,
/// serves the sync jobs and relays the upstream's events.
pub fn manifest(key: &HybridSigningKey) -> PluginManifestSpec {
    let rights = |of: &[Ability]| Rights::of(of);
    PluginManifestSpec {
        version: 1,
        sections: Vec::new(),
        plugin_id: "mirror".into(),
        verifying_key: key.verifying_key().clone(),
        purpose: SYNC,
        grants: vec![
            GrantSpec {
                rights: rights(&[
                    Ability::Enter,
                    Ability::Commit,
                    Ability::Read,
                    Ability::Write,
                ]),
                target: GrantTarget::Branch(MAIN),
            },
            GrantSpec {
                rights: rights(&[Ability::Read, Ability::Write]),
                target: GrantTarget::Scope(SCOPE),
            },
        ],
        effects: vec![(Sync::DESTINATION, Sync::OPERATION)],
        webhooks: vec![WebhookRouteSpec {
            provider: Events::PROVIDER.into(),
            destination: Events::DESTINATION,
            operation: Events::OPERATION,
        }],
        admission: PluginAdmission::Direct,
    }
}
