//! A staged provider's event lands on the intake its delivery names, and
//! its inbox entry ends quarantined there with its subject's cursor moved:
//! `MAIN` holds none of it until a governed merge. A stale delivery is
//! superseded and its intake retired, a full policy leaves deliveries
//! accepted until a slot frees, a principal without its rights is
//! rejected, and a crash anywhere in an admission recovers to one intake
//! holding the event once, sealed against its integration principal.
use std::sync::{Arc, Mutex};
use std::time::Duration;
use worth_query_ops::OpsGovernanceTxExt;

use worth_jobs::{
    AdmissionMode, Error, ExternalVersion, HmacVerifier, InboxKey, InboxStatus, OutOfOrderPolicy,
    RejectReason, StagingPolicy, WebhookAdmission, WebhookConfig, WebhookMount, WorthWebhook,
};
use worth_query_decl::{Ability, EntityId, Rights};
use worth_query_host::{BranchId, Draft, Grant, GrantTarget, SnapshotRead, MAIN};
use worth_query_ops::HomeWorker;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::webhook_world::{
    paid, record, signed, InvoicePaid, Payments, Shop, StageRecordPayment, Test, World, BILLING,
    HOME, SCOPE, SECRET,
};

/// Two intakes at most; each lands on the lead's word alone.
pub const INBOUND: StagingPolicy = StagingPolicy {
    branch_prefix: "intake/billing",
    max_open_branches: 2,
    require_quorum: false,
};

/// The billing provider, its events quarantined.
pub struct Staged;

impl WorthWebhook for Staged {
    const PROVIDER: &'static str = "billing-staged";
    const DESTINATION: u64 = 0x5745_4209;
    const OPERATION: u64 = 1;
    const PURPOSE: worth_query_decl::PurposeId = BILLING;
    const ADMISSION: AdmissionMode = AdmissionMode::StagingBranch(INBOUND);
    const ORDER: OutOfOrderPolicy = OutOfOrderPolicy::IgnoreStale;
    type Event = InvoicePaid;
    type Admit = StageRecordPayment;

    fn version(event: &InvoicePaid) -> ExternalVersion {
        ExternalVersion {
            subject: event.invoice.to_le_bytes().to_vec(),
            seq: event.seq,
        }
    }
}

type Hook = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

struct Desk {
    w: World,
    /// Admits staged events: `Enter` and `Read` on `MAIN`, the shop's rows.
    importer: EntityId,
    /// Merges into `MAIN` and deletes intakes.
    lead: EntityId,
    mount: WebhookMount<Shop, Staged, HmacVerifier>,
    /// Runs once inside the next admission's intake commit.
    hook: Hook,
}

fn enroll(w: &World, name: &str, main: &[Ability]) -> Test<EntityId> {
    let who = w
        .home
        .govern(|tx| tx.set_principal(name.as_bytes(), true))?
        .0;
    let label = format!("{name}@main");
    let target = GrantTarget::Branch(MAIN);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(label.as_bytes()),
            who,
            Rights::of(main),
            target,
        ))
    })?;
    Ok(who)
}

impl Desk {
    fn new() -> Test<Self> {
        Self::on(World::new()?)
    }

    fn on(w: World) -> Test<Self> {
        let (enter, read) = (Ability::Enter, Ability::Read);
        let importer = enroll(&w, "importer", &[enter, read])?;
        let lead = enroll(&w, "lead", &[enter, read, Ability::Merge, Ability::Delete])?;
        let rows = Rights::of(&[read, Ability::Write]);
        let scope = GrantTarget::Scope(SCOPE);
        w.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"importer"),
                importer,
                rows,
                scope,
            ))
        })?;
        w.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(b"lead"),
                lead,
                rows,
                scope,
            ))
        })?;
        Self::mounted(w, importer, lead)
    }

    fn mounted(w: World, importer: EntityId, lead: EntityId) -> Test<Self> {
        let hook: Hook = Arc::default();
        let fire = Arc::clone(&hook);
        let admit = move |d: &mut Draft<'_, Shop, StageRecordPayment>, event: &InvoicePaid| {
            let next = fire.lock().map_err(|_| Error::InvalidConfig)?.take();
            if let Some(next) = next {
                next();
            }
            record(d, event)
        };
        let config = WebhookConfig::new(w.hmac(SECRET, None)?, importer);
        let mount = w.ingress.mount(config, WebhookAdmission::new(admit))?;
        Ok(Self {
            w,
            importer,
            lead,
            mount,
            hook,
        })
    }

    fn reopen(self) -> Test<Self> {
        let Self {
            w, importer, lead, ..
        } = self;
        Self::mounted(w.reopen()?, importer, lead)
    }

    fn send(&self, invoice: u64, seq: u64) -> Test<InboxKey> {
        let body = paid(invoice, seq)?;
        let id = format!("inv{invoice}_seq{seq}");
        let sent = signed(SECRET, &id, self.w.seconds()?, &body)?;
        Ok(self.mount.receive(&sent, &body)?.key)
    }

    fn worker(&self) -> Test<HomeWorker<'static, Shop>> {
        Ok(self
            .mount
            .serve(worth_query_ops::HomeWorkerBuilder::new(&self.w.home))
            .build()?)
    }

    /// Runs `worker` through its wakes until `done` holds, or an hour.
    fn pump(&self, worker: &mut HomeWorker<'static, Shop>, done: impl Fn() -> Test<bool>) -> Test {
        for _ in 0..256 {
            worker.drain_due()?;
            if done()? {
                return Ok(());
            }
            let now = u64::try_from(self.w.home.clock()?.unix_micros())?;
            let next = worker.next_wake().map_or(now + 60_000_000, |at| at.get());
            self.w
                .advance(Duration::from_micros(next.saturating_sub(now).max(1)))?;
            worker.wake();
        }
        Err("the worker never settled".into())
    }

    /// The `(invoice, seq)` of every payment on `branch`.
    fn payments_on(&self, branch: BranchId) -> Test<Vec<(u64, u64)>> {
        let session = self.w.home.session(self.w.people.reader)?;
        session.branches().switch(branch)?;
        let page = session.pin()?.query(Payments)?;
        let rows = page.rows().iter().map(|row| {
            let row = row.decode()?;
            Ok((row.invoice, row.seq))
        });
        rows.collect()
    }

    fn open(&self) -> Test<Vec<BranchId>> {
        let open = self.w.ingress.intakes().open_intakes(INBOUND)?;
        Ok(open.into_iter().map(|(_, b)| b).collect())
    }

    fn quarantined(&self, key: InboxKey) -> Test<BranchId> {
        let status = self.mount.status(key)?;
        let InboxStatus::Quarantined { branch_id } = status else {
            return Err(format!("{status:?}").into());
        };
        Ok(branch_id)
    }
}

#[test]
fn a_staged_event_waits_on_its_intake_until_a_merge_lands_it() -> Test {
    let d = Desk::new()?;
    let key = d.send(1, 1)?;
    d.worker()?.drain_due()?;
    let intake = d.quarantined(key)?;
    assert_eq!(d.open()?, [intake]);
    assert_eq!(d.payments_on(intake)?, [(1, 1)]);
    assert_eq!(d.w.payments()?, []);
    // Its cursor moved with it: an older sequence is stale, and no other
    // intake opens for it.
    let stale = d.send(1, 0)?;
    d.worker()?.drain_due()?;
    assert_eq!(
        d.mount.status(stale)?,
        InboxStatus::Superseded { seen_seq: 1 }
    );
    assert_eq!(
        d.mount.admit(key)?,
        InboxStatus::Quarantined { branch_id: intake }
    );
    assert_eq!(d.open()?, [intake]);
    let lead = d.w.home.session(d.lead)?;
    d.w.ingress.intakes().land(
        INBOUND,
        &lead,
        d.w.ingress.intakes().preview_land(&lead, intake)?,
        None,
    )?;
    assert_eq!((d.w.payments()?, d.open()?), (vec![(1, 1)], vec![]));
    Ok(())
}

#[test]
fn a_higher_sequence_landing_mid_admission_supersedes_and_retires_the_lower() -> Test {
    let d = Desk::new()?;
    let (low, high) = (d.send(1, 3)?, d.send(1, 5)?);
    let mount = d.mount.clone();
    *d.hook.lock().map_err(|_| "a hook")? = Some(Box::new(move || {
        let landed = mount.admit(high);
        assert!(landed.is_ok(), "the higher sequence lands: {landed:?}");
    }));
    assert_eq!(d.mount.admit(low)?, InboxStatus::Superseded { seen_seq: 5 });
    let intake = d.quarantined(high)?;
    assert_eq!(d.open()?, [intake]);
    assert_eq!(d.payments_on(intake)?, [(1, 5)]);
    Ok(())
}

#[test]
fn a_full_policy_leaves_a_delivery_accepted_until_a_slot_frees() -> Test {
    let d = Desk::new()?;
    let keys = [d.send(1, 1)?, d.send(2, 1)?, d.send(3, 1)?];
    let mut worker = d.worker()?;
    worker.drain_due()?;
    assert_eq!(d.open()?.len(), 2);
    assert_eq!(d.mount.status(keys[2])?, InboxStatus::Accepted);
    assert!(matches!(d.mount.admit(keys[2]), Err(Error::StagingFull)));
    let lead = d.w.home.session(d.lead)?;
    d.w.ingress
        .intakes()
        .reject(INBOUND, &lead, d.quarantined(keys[0])?)?;
    d.pump(&mut worker, || {
        Ok(d.mount.status(keys[2])? != InboxStatus::Accepted)
    })?;
    let third = d.quarantined(keys[2])?;
    assert_eq!(d.payments_on(third)?, [(3, 1)]);
    assert_eq!(d.open()?.len(), 2);
    Ok(())
}

#[test]
fn a_principal_without_its_rights_is_rejected_and_its_intake_retired() -> Test {
    let d = Desk::new()?;
    let key = d.send(1, 1)?;
    d.w.home.govern(|tx| {
        tx.revoke(
            GrantTarget::Scope(SCOPE),
            worth_query_host::grant_named(b"importer"),
        )
    })?;
    d.worker()?.drain_due()?;
    let rejected = InboxStatus::Rejected {
        reason: RejectReason::Authority,
    };
    assert_eq!(d.mount.status(key)?, rejected);
    assert_eq!(d.open()?, []);
    Ok(())
}

#[test]
fn a_staged_provider_whose_principal_can_write_main_is_refused_at_mount() -> Test {
    let w = World::new()?;
    let config = WebhookConfig::new(w.hmac(SECRET, None)?, w.people.billing);
    let mounted = w
        .ingress
        .mount::<Staged, _>(config, WebhookAdmission::new(record));
    assert!(matches!(mounted, Err(Error::StagingOverPrivileged)));
    Ok(())
}

/// Crashes at every sync a staged admission makes, reopens, and lets the
/// worker admit again: the entry ends quarantined on one intake holding
/// its payment once, and `MAIN` holds none of it.
#[test]
fn a_crash_anywhere_in_a_staged_admission_leaves_one_intake_and_one_payment() -> Test {
    let (mut cut_between, mut k) = (0, 0);
    loop {
        k += 1;
        let plan = FaultPlan::crash_at(MediaOp::Sync, k, FaultEffect::CrashBefore);
        let Ok(d) = World::crashing(HOME, plan).and_then(Desk::on) else {
            continue;
        };
        let Ok(key) = d.send(1, 1) else {
            continue;
        };
        if d.worker().and_then(|mut w| Ok(w.drain_due()?)).is_ok() && d.quarantined(key).is_ok() {
            break;
        }
        let d = d.reopen()?;
        if d.mount.status(key)? == InboxStatus::Accepted {
            let open = d.open()?;
            cut_between += usize::from(
                open.iter()
                    .any(|&b| d.payments_on(b).is_ok_and(|p| p == [(1, 1)])),
            );
        }
        let mut worker = d.worker()?;
        d.pump(&mut worker, || {
            Ok(d.mount.status(key)? != InboxStatus::Accepted)
        })?;
        let intake = d
            .quarantined(key)
            .map_err(|e| format!("crash at sync {k}: {e}"))?;
        assert_eq!(d.open()?, [intake], "crash at sync {k}");
        assert_eq!(d.payments_on(intake)?, [(1, 1)], "crash at sync {k}");
        let reaching = d.w.home.govern_read(|tx| tx.grants_reaching(d.importer))?;
        let on = |g: &&Grant| g.target() == GrantTarget::Branch(intake);
        let commits = reaching
            .iter()
            .filter(on)
            .filter(|g| g.rights().contains(Ability::Commit));
        assert_eq!(
            commits.count(),
            0,
            "crash at sync {k}: the intake is sealed"
        );
        assert_eq!(d.w.payments()?, [], "crash at sync {k}");
    }
    assert!(
        cut_between > 0,
        "some crash fell between the intake commit and its record"
    );
    Ok(())
}
