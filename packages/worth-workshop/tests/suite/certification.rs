//! The ERP plugin on the desk and a staged variant on the relay. The reference
//! provider keeps the effect contract, and the plugin, installed from its
//! signed manifest and landing work only through the fenced doors, passes
//! all thirteen checks. A zombie variant that lands a superseded attempt's
//! result under the lease that replaced it fails the zombie check alone, so
//! the checks bite on this desk too.
use super::desk_world::{config, Test, World};
use worth_devtools::{
    check_admission_plugin, AdmissionCheck, AdmissionFault, AdmissionPluginBench, AdmissionReport,
    Error as Unchecked, SandboxProvider,
};
use worth_jobs::{
    AdmissionMode, JobAuthority, JobDispatch, JobDispatcher, JobHost, JobOptions, JobRun,
    PluginAdmission, PluginHost, PluginManifest, PluginRecord, WorthJob,
};
use worth_query_decl::{
    worth_program, Ability, BoundedString, BranchAuthorization, EntityRef, EvidenceRef,
    RebacPolicy, Rights, WorthEntity, WorthQuery,
};
use worth_query_host::{
    Acted, Confined, Draft, Grant, GrantTarget, Home, Run, Session, SnapshotRead, Standing, MAIN,
};
use worth_query_open::{HomeConfig, RamMedia};
use worth_query_ops::OpsSessionExt;
use worth_workshop::PurchaseOrder;
use worth_workshop::{erp_sync_manifest, ErpAck, PoRef, ERP_SYNC, PRICE_INTAKES, SYNC_LEASE};

use super::certification_world::{Behaviour, Certified};

#[derive(WorthEntity)]
#[worth(name = "relay.parcel")]
pub struct Parcel {
    pub label: BoundedString<16>,
}

/// Every parcel the reader may see.
#[derive(WorthQuery)]
#[worth(name = "relay.parcels", from = Parcel, ability = Read, order_by(label))]
pub struct Parcels;

/// An order the relay hands on.
#[derive(WorthEntity)]
#[worth(name = "relay.handoff")]
pub struct Handoff {
    pub number: u64,
}

#[derive(worth_query_decl::WorthRecipe)]
#[worth(name = "relay.handing", question = EntityRef<Handoff>, reads(Handoff::NUMBER),
        memo(Handoff::NUMBER), output = PoRef)]
pub struct Handing;

impl Handing {
    fn evaluate(
        reads: &Confined<'_, Relay, Self>,
        handoff: &EntityRef<Handoff>,
    ) -> Result<PoRef, worth_query_host::Demanded> {
        let handoff = *handoff;
        let number = reads.field(handoff, Handoff::NUMBER)?.present();
        let number = number.ok_or(worth_query_host::Error::not_found_entity(handoff.id()))?;
        Ok(PoRef { number })
    }
}

/// The sync of one handoff, answered by the plugin under certification.
#[derive(WorthEntity)]
#[worth(name = "relay.synced", answers = Handing)]
pub struct Synced {
    pub handoff: EntityRef<Handoff>,
    #[worth(evidence)]
    pub asked: EvidenceRef<Handing>,
    #[worth(answer = job)]
    pub ack: Option<ErpAck>,
}

#[derive(WorthQuery)]
#[worth(name = "relay.syncs", from = Synced, ability = Read, order_by(handoff))]
pub struct Syncs;

#[worth_query_host::action(
    name = "relay.ship",
    writes(Handoff, Synced),
    effect = external
)]
pub fn ship(
    draft: &mut Draft<'_, Relay, Ship>,
    number: u64,
) -> Result<(), worth_query_host::Error> {
    draft.send(&ParcelSend { number })?;
    Ok(())
}

#[worth_query_host::action(name = "relay.create_handoff", writes(Handoff))]
pub fn create_handoff(
    d: &mut Draft<'_, Relay, CreateHandoff>,
    number: u64,
) -> Result<EntityRef<Handoff>, worth_query_host::Error> {
    d.in_scope(PurchaseOrder::scope())
        .insert(Handoff { number })
}

#[worth_query_host::action(
    name = "relay.ask_sync",
    subject = handoff,
    reads(Handoff),
    writes(Synced),
    effect = external,
    with = JobDispatcher<Relay>
)]
pub fn ask_sync(
    d: &mut Draft<'_, Relay, AskSync>,
    dispatcher: &JobDispatcher<Relay>,
    handoff: EntityRef<Handoff>,
    authority: worth_workshop::SubmitAuthority,
    timeout_micros: u64,
    max_attempts: u32,
) -> Result<EntityRef<Synced>, worth_jobs::Error> {
    let asked = d.request_answer::<Synced>(handoff)?;
    let options = JobOptions {
        authority: authority
            .to_job_authority()
            .map_err(|_| worth_jobs::Error::InvalidConfig)?,
        timeout: std::time::Duration::from_micros(timeout_micros),
        max_attempts,
    };
    dispatcher.dispatch::<ReviewedSync>(d, &asked, options)?;
    Ok(asked.row())
}

#[derive(Clone, Debug, worth_query_decl::WorthBinaryValue, worth_query_decl::WorthEffect)]
#[worth(name = "relay.parcel_send", destination = 1, operation = 1)]
pub struct ParcelSend {
    pub number: u64,
}

worth_program! {
    pub struct Relay;
    name: "relay",
    version: 1,
    resources: [JobDispatcher<Relay>],
    declare: [
        Parcels,
        Syncs,
        JobRun,
        PluginRecord,
        JobDispatch<ReviewedSync>,
        ParcelSend,
        Parcel,
        Handoff,
        Synced,
        Handing,
        Ship,
        CreateHandoff,
        AskSync,
        Receive,
    ],
    authorization: BranchAuthorization::all_from(RebacPolicy::new()),
}

struct Bench {
    behaviour: Behaviour,
    provider: SandboxProvider,
}

impl AdmissionPluginBench for Bench {
    type Provider = SandboxProvider;
    type Program = Relay;
    type World = Certified;

    fn provider(&self) -> &SandboxProvider {
        &self.provider
    }

    fn open(
        &self,
        media: RamMedia,
        config: HomeConfig,
    ) -> Result<Home<Relay>, worth_query_host::Error> {
        relay(media, config)
    }

    fn send(&self, home: &Home<Relay>, number: u64) -> Result<(), worth_query_host::Error> {
        let clerk = home.govern(|tx| tx.set_principal(b"clerk", true))?.0;
        let rights = Rights::of(&[Ability::Enter, Ability::Commit]);
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"clerk@main"),
                clerk,
                rights,
                GrantTarget::Branch(MAIN),
            ))
        })?;
        let shipped = home.session(clerk)?.act(Run::fresh(Ship { number }));
        shipped.and_then(Acted::executed).map(|_| ())
    }

    fn world(&self, secret: u64) -> Result<Certified, Unchecked> {
        Certified::open(self.behaviour, 1 + 40 * secret)
    }
}

fn certify(behaviour: Behaviour) -> Result<AdmissionReport, Unchecked> {
    let bench = Bench {
        behaviour,
        provider: SandboxProvider::new(),
    };
    check_admission_plugin(&bench, 1)
}

#[test]
fn the_erp_sync_plugin_passes_all_thirteen_checks() -> Result<(), Unchecked> {
    let report = certify(Behaviour::Honest)?;
    assert!(report.conforms(), "{report:?}");
    assert_eq!(report.passed(), 13);
    Ok(())
}

#[test]
fn a_zombie_sync_plugin_fails_the_zombie_check_alone() -> Result<(), Unchecked> {
    let report = certify(Behaviour::Zombie)?;
    let found: Vec<_> = report.findings.iter().map(|f| (f.check, f.fault)).collect();
    let zombie = (
        AdmissionCheck::ZombieLeaseRejected,
        AdmissionFault::StaleWriteLanded,
    );
    assert_eq!(found, [zombie], "{report:?}");
    assert_eq!(report.passed(), 12);
    Ok(())
}

#[worth_query_host::action(name = "relay.receive", basis = reviewed, writes(Parcel))]
pub fn receive(
    d: &mut Draft<'_, Relay, Receive>,
    in_vault: bool,
    label: BoundedString<16>,
) -> Result<EntityRef<Parcel>, worth_query_host::Error> {
    let scope = if in_vault {
        worth_query_decl::ScopeKey::named("relay.vault")
    } else {
        PurchaseOrder::scope()
    };
    d.in_scope(scope).insert(Parcel { label })
}

pub struct ReviewedSync;

impl WorthJob for ReviewedSync {
    const DESTINATION: u64 = worth_workshop::SyncPurchaseOrderToErp::DESTINATION;
    const OPERATION: u64 = worth_workshop::SyncPurchaseOrderToErp::OPERATION;
    const PURPOSE: worth_query_decl::PurposeId = ERP_SYNC;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(PRICE_INTAKES);
    type Answer = Synced;
}

/// The relay's home, which takes whatever acknowledgement it is given.
pub(super) fn relay(
    media: RamMedia,
    config: HomeConfig,
) -> Result<Home<Relay>, worth_query_host::Error> {
    let home = worth_query_open::HomeBuilder::<Relay>::new(media, config)
        .provide_from(JobDispatcher::open)
        .bind_recipe::<Handing>(Handing::evaluate)
        .bind_answer_check::<Synced>(|_, _, _, _| Ok(()));
    Ok(home.open()?.0)
}

/// Asks for the sync of order `number` as `buyer`.
pub(super) fn ask(
    _jobs: &JobHost<Relay>,
    buyer: &Session<Relay>,
    number: u64,
    options: JobOptions,
) -> Test<EntityRef<Synced>> {
    let handoff = buyer
        .act(Run::fresh(CreateHandoff { number }))?
        .executed()?
        .0;
    let authority = worth_workshop::SubmitAuthority::from_job_authority(options.authority)?;
    let timeout_micros = u64::try_from(options.timeout.as_micros())?;
    let asked = buyer
        .act(Run::fresh(AskSync {
            handoff,
            authority,
            timeout_micros,
            max_attempts: options.max_attempts,
        }))?
        .executed()?
        .0;
    Ok(asked)
}

/// The acknowledgement `reader` finds standing at `row`.
fn synced(reader: &Session<Relay>, row: EntityRef<Synced>) -> Test<Option<ErpAck>> {
    Ok(match reader.pin()?.standing(row)? {
        Some(Standing::Current { value, .. }) => Some(value),
        Some(Standing::Open | Standing::Retired { .. } | Standing::Expired { .. }) | None => None,
    })
}

pub(super) fn install_staged(w: &World, home: &Home<Relay>) -> Test<worth_jobs::InstalledPlugin> {
    let mut spec = erp_sync_manifest("reviewed-sync", w.sync.connector.key().verifying_key());
    spec.admission = PluginAdmission::of(ReviewedSync::ADMISSION);
    spec.webhooks.clear();
    for grant in &mut spec.grants {
        if grant.target == GrantTarget::Branch(MAIN) {
            grant.rights = Rights::of(&[Ability::Enter, Ability::Read]);
        }
    }
    let signed = PluginManifest::new(spec)?.sign_pq(&w.publisher)?;
    let verified = PluginManifest::verify_pq(&signed, w.publisher.verifying_key(), &[])?;
    let plugin = PluginHost::install(home, w.desk.sso().identity(), verified)?;
    Ok(plugin)
}

pub(super) fn reviewers(home: &Home<Relay>) -> Test<(Session<Relay>, Session<Relay>)> {
    let g = worth_query_ops::OpsHome::new(home).governance();
    let buyer = home.govern(|tx| tx.set_principal(b"buyer", true))?.0;
    let lead = home.govern(|tx| tx.set_principal(b"lead", true))?.0;
    for (name, who, ability) in [
        ("buyer", buyer, Ability::Approve),
        ("lead", lead, Ability::Merge),
    ] {
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(name.as_bytes()),
                who,
                Rights::of(&[
                    Ability::Read,
                    Ability::Enter,
                    Ability::Commit,
                    Ability::Write,
                    Ability::Delete,
                    ability,
                ]),
                GrantTarget::Branch(MAIN),
            ))
        })?;
        home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(format!("{name}-orders").as_bytes()),
                who,
                Rights::of(&[Ability::Read, Ability::Write]),
                GrantTarget::Scope(PurchaseOrder::scope()),
            ))
        })?;
    }
    g.protect(MAIN, g.protection(MAIN)?.require_distinct_approver())?;
    let buyer = home.session(buyer)?;
    let lead = home.session(lead)?;
    Ok((buyer, lead))
}

fn leased(
    jobs: &JobHost<Relay>,
    buyer: &Session<Relay>,
    plugin: &worth_jobs::InstalledPlugin,
) -> Test<(EntityRef<Synced>, worth_jobs::JobLeaseToken)> {
    let options = JobOptions {
        authority: JobAuthority::Workload(plugin.principal()),
        timeout: SYNC_LEASE,
        max_attempts: 1,
    };
    let row = ask(jobs, buyer, 1, options)?;
    let (tx, rx) = std::sync::mpsc::channel();
    let mut worker = PluginHost::serve_jobs::<_, ReviewedSync>(
        jobs,
        plugin.plugin_id(),
        worth_query_ops::HomeWorkerBuilder::new(jobs.home()),
        move |job| {
            tx.send(job.lease)
                .map_err(|_| worth_jobs::Error::InvalidConfig)
        },
    )?
    .build()?;
    worker.drain_due()?;
    Ok((row, jobs.verify(&rx.try_recv()?)?))
}

/// The desk declares direct sync only. Install the staged form on its
/// certification relay with the same ERP key, purpose and order scope.
pub(super) fn protected_main(w: &World) -> Test<worth_devtools::QuarantineObservation> {
    let id = worth_query_host::HomeId::from_bytes([89; 16]);
    let home = relay(
        RamMedia::new(&worth_query_open::RamDisk::new()),
        config(id, &w.clock),
    )?;
    let plugin = install_staged(w, &home)?;
    let jobs = JobHost::open(home.clone(), w.leases.open()?)?;
    let (buyer, lead) = reviewers(&home)?;
    let (row, token) = leased(&jobs, &buyer, &plugin)?;
    let g = worth_query_ops::OpsHome::new(&home).governance();
    g.protect(MAIN, g.protection(MAIN)?.forbid_direct_writes())?;
    let before = lead.durable_branch_head()?;
    let ack = ErpAck {
        number: 1,
        erp_order: 7001,
    };
    let receipt = jobs.complete::<ReviewedSync>(token, &ack)?;
    let intake = receipt.intake.ok_or("missing intake")?;
    let staged = home.session(buyer.principal())?;
    staged.branches().switch(intake)?;
    let intake_has_result = synced(&staged, row)? == Some(ack.clone());
    let staging_moved_main = lead.durable_branch_head()? != before;
    let quorum_refused = matches!(
        jobs.intakes().land(
            PRICE_INTAKES,
            &lead,
            jobs.intakes().preview_land(&lead, intake)?,
            None
        ),
        Err(worth_jobs::Error::QuorumRequired)
    );
    let refusal_moved_main = lead.durable_branch_head()? != before;
    let mut reviewed_result_on_main = false;
    if quorum_refused && !refusal_moved_main {
        let review = jobs.intakes().preview_land(&buyer, intake)?;
        let approval = buyer.branches().approve(review.proposal()?)?;
        jobs.intakes().land(
            PRICE_INTAKES,
            &lead,
            jobs.intakes().preview_land(&lead, intake)?,
            Some(&approval),
        )?;
        reviewed_result_on_main = synced(&lead, row)? == Some(ack)
            && jobs.intakes().open_intakes(PRICE_INTAKES)?.is_empty();
    }
    Ok(worth_devtools::QuarantineObservation {
        intake_has_result,
        staging_moved_main,
        quorum_refused,
        refusal_moved_main,
        reviewed_result_on_main,
    })
}
