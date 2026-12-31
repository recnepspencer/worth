//! A shop's program: items a plugin syncs by jobs, rows it mirrors from
//! status events, and ledger rows in a vault no plugin is granted.
use std::sync::Arc;
use std::time::Duration;
use worth_query_host::SnapshotRead;

use worth_jobs::{
    admit_direct, AdmissionMode, AppendWebhook, ExternalCursor, ExternalVersion, GrantSpec,
    JobAuthority, JobDispatch, JobDispatcher, JobOptions, JobRun, OutOfOrderPolicy,
    PluginAdmission, PluginManifestSpec, PluginRecord, WebhookAdmitOutput, WebhookDelivery,
    WebhookInbox, WebhookReply, WebhookRouteSpec, WorthJob, WorthWebhook,
};
use worth_query_decl::{
    worth_program, Ability, BranchAuthorization, EntityId, EntityRef, EvidenceRef, PurposeId,
    RebacPolicy, Rights, ScopeKey, WorthBinaryValue, WorthEntity, WorthQuery,
};
use worth_query_host::{Confined, Draft, GrantTarget, HomeId, KmsScope, MAIN};
use worth_query_open::{CursorKey, HomeConfig, LocalKmsProvider, ManualClock};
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
/// The row jobs sync, and the one events write.
pub const JOB_ROW: u64 = 1;
pub const EVENT_ROW: u64 = 9;

#[derive(WorthEntity)]
#[worth(name = "shop.mirror")]
pub struct Mirror {
    pub key: u64,
    pub seq: u64,
}

/// A row the shop wants synced, as it last knew it.
#[derive(WorthEntity)]
#[worth(name = "shop.item")]
pub struct Item {
    #[worth(snapshot = "last known upstream row state queued for sync")]
    pub known: Row,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "shop.due", question = EntityRef<Item>, reads(Item::KNOWN), memo(Item::KNOWN), output = Row)]
pub struct Due;

impl Due {
    pub(crate) fn evaluate(
        reads: &Confined<'_, Shop, Self>,
        item: &EntityRef<Item>,
    ) -> Result<
        Row,
        worth_query_host::Demanded<<Self as worth_query_decl::lowering::WorthProducer>::Refusal>,
    > {
        let item = *item;
        let known = reads.field(item, Item::KNOWN)?.present();
        known
            .ok_or_else(|| worth_query_host::Error::not_found_entity(item.id()))
            .map_err(Into::into)
    }
}

/// What the upstream holds of an item, as only a sync job may tell.
#[derive(WorthEntity)]
#[worth(name = "shop.synced", answers = Due)]
pub struct Synced {
    pub item: EntityRef<Item>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Due>,
    #[worth(answer = job)]
    pub row: Option<Row>,
}

#[derive(WorthEntity)]
#[worth(name = "shop.ledger")]
pub struct Ledger {
    pub secret: u64,
}

#[derive(WorthQuery)]
#[worth(name = "shop.mirrors", from = Mirror, ability = Read, order_by(seq))]
pub struct Mirrors;

#[derive(WorthQuery)]
#[worth(name = "shop.syncs", from = Synced, ability = Read, order_by(item))]
pub struct Syncs;

#[derive(WorthQuery)]
#[worth(name = "shop.ledgers", from = Ledger, ability = Read, order_by(secret))]
pub struct Ledgers;

#[worth_query_host::action(
    name = "shop.request",
    subject = item,
    writes(Synced),
    effect = external,
    with = JobDispatcher<Shop>
)]
pub fn request(
    d: &mut Draft<'_, Shop, Request>,
    dispatcher: &JobDispatcher<Shop>,
    item: EntityRef<Item>,
    agent_bytes: [u8; 16],
    delegated: bool,
    reviewed: bool,
) -> Result<(), worth_jobs::Error> {
    let agent = EntityId::from_le_bytes(agent_bytes);
    let authority = if delegated {
        JobAuthority::Delegated {
            agent,
            grant: worth_query_host::grant_named(b"mirror<-ana"),
            target: GrantTarget::Scope(SCOPE),
        }
    } else {
        JobAuthority::Workload(agent)
    };
    let options = JobOptions {
        authority,
        timeout: LEASE,
        max_attempts: 3,
    };
    let asked = d.request_answer::<Synced>(item)?;
    if reviewed {
        dispatcher.dispatch::<ReviewedSync>(d, &asked, options)?;
    } else {
        dispatcher.dispatch::<Sync>(d, &asked, options)?;
    }
    Ok(())
}

#[worth_query_host::action(name = "shop.stock", writes(Item))]
pub fn stock(
    d: &mut Draft<'_, Shop, Stock>,
    key: u64,
    seq: u64,
) -> Result<EntityRef<Item>, worth_query_host::Error> {
    d.in_scope(SCOPE).insert(Item {
        known: Row { key, seq },
    })
}

/// Any session that may write the scope's rows may write a mirrored one.
#[worth_query_host::action(name = "shop.write_mirror", writes(Mirror))]
pub fn write_mirror(
    d: &mut Draft<'_, Shop, WriteMirror>,
    key: u64,
    seq: u64,
) -> Result<EntityRef<Mirror>, worth_query_host::Error> {
    d.in_scope(SCOPE).insert(Mirror { key, seq })
}

#[worth_query_host::action(
    name = "shop.status",
    writes(Mirror, WebhookInbox, ExternalCursor, WebhookReply)
)]
pub fn status(
    d: &mut Draft<'_, Shop, Status>,
    delivery: WebhookDelivery,
) -> Result<WebhookAdmitOutput, worth_jobs::Error> {
    admit_direct::<Events>(d, delivery)
}

#[worth_query_host::action(name = "shop.book", writes(Ledger))]
pub fn book(d: &mut Draft<'_, Shop, Book>, secret: u64) -> Result<(), worth_query_host::Error> {
    d.in_scope(VAULT).insert(Ledger { secret })?;
    Ok(())
}

worth_program! {
    pub struct Shop;
    name: "shop",
    version: 1,
    resources: [JobDispatcher<Shop>],
    declare: [Mirror, Item, Synced, Ledger, Request, Stock, WriteMirror, Status, Book, AppendWebhook, JobRun, PluginRecord, WebhookInbox, ExternalCursor, WebhookReply, Mirrors, Syncs, Ledgers, JobDispatch<Sync>, JobDispatch<ReviewedSync>, worth_jobs::InboxDelivery<Events>, Due],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

#[derive(Clone, Debug, Eq, PartialEq, WorthBinaryValue)]
#[worth(name = "shop.row")]
pub struct Row {
    pub key: u64,
    pub seq: u64,
}

/// Syncs one item.
pub struct Sync;

impl WorthJob for Sync {
    const DESTINATION: u64 = 0x5359_4e43;
    const OPERATION: u64 = 1;
    const PURPOSE: PurposeId = SYNC;
    const ADMISSION: AdmissionMode = AdmissionMode::Direct;
    type Answer = Synced;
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
    type Answer = Synced;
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
    type Program = Shop;
    type Event = Row;
    type Admit = Status;

    fn action(delivery: WebhookDelivery) -> Self::Admit {
        Status { delivery }
    }

    fn version(event: &Row) -> ExternalVersion {
        ExternalVersion {
            subject: event.key.to_le_bytes().to_vec(),
            seq: event.seq,
        }
    }

    fn admit(d: &mut Draft<'_, Shop, Status>, e: &Row) -> Result<(), worth_jobs::Error> {
        d.in_scope(SCOPE).insert(Mirror {
            key: e.key,
            seq: e.seq,
        })?;
        Ok(())
    }
}

pub fn config(id: HomeId, clock: &Arc<ManualClock>) -> HomeConfig {
    HomeConfig::new(id, clock.clone(), CursorKey::new([3; 32])).birth_key(crate::suite::birth_key())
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
