//! The fences around one plugin: its workload is its own and never
//! adopted from another or revoked one, its restricted fields open only
//! for its purpose, its lane leases only its own jobs, and a session it
//! opened stops with its suspension.
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::Duration;
use worth_query_ops::OpsGovernanceTxExt;

use worth_jobs::{
    Error, GrantSpec, JobAuthority, JobStatus, PluginHost, PluginId, PluginManifest, PluginState,
};
use worth_query_decl::lowering::Disclosed;
use worth_query_decl::{Ability, PurposeId, Rights, Timestamp};
use worth_query_host::{Grant, GrantTarget, Run, SnapshotRead, MAIN};
use worth_query_open::ManualClock;
use worth_sso::{WorkloadKind, WorkloadSpec};
use worth_value::{Clock, MonotonicInstant};

use super::plugin_mart::{Orders, Vault};
use super::plugin_world::{
    key, spec, ShipOrder, SyncOrder, Synced, Test, World, ENDPOINT, ERP, SHIPPING, VAULT,
};

/// The workload name plugin `erp` takes in the market's home.
fn erp_workload() -> Test<String> {
    let w = World::new()?;
    Ok(w.install("erp", ERP, 0x4552_5001)?
        .installed
        .workload()
        .to_owned())
}

/// Registers `name` in `w`'s identity home under a key of its own.
fn squat(w: &World, name: &str) -> Test {
    let other = key("squatter")?.verifying_key().clone();
    let audience = "worth.home.elsewhere";
    let spec = WorkloadSpec::new(
        name,
        WorkloadKind::Plugin,
        other,
        ERP,
        audience,
        Duration::from_secs(300),
    )?;
    w.idp.register_workload(spec)?;
    Ok(())
}

#[test]
fn a_workload_name_is_the_home_and_plugin_digest_and_never_a_prefix() -> Test {
    let name = erp_workload()?;
    let tag = name.strip_prefix("plugin.").ok_or("a plugin workload")?;
    assert_eq!(
        tag.len(),
        56,
        "224 bits of the home's whole id and the plugin's"
    );
    assert!(name.len() <= 64);
    Ok(())
}

#[test]
fn a_workload_registered_otherwise_under_the_name_is_never_adopted() -> Test {
    let name = erp_workload()?;
    let w = World::new()?;
    squat(&w, &name)?;
    let refused = w.install("erp", ERP, 0x4552_5001);
    let refused = refused.err().ok_or("a refusal")?;
    assert!(
        matches!(refused.downcast_ref::<Error>(), Some(Error::PluginConflict)),
        "{refused}"
    );
    // Nothing was granted to it in the home.
    let record = PluginHost::record(&w.home, &PluginId::new("erp")?)?.ok_or("a record")?;
    assert_eq!(record.state(), PluginState::Installing);
    assert!(w
        .home
        .govern_read(|tx| tx.grants_held_by(record.principal()))?
        .is_empty());
    Ok(())
}

#[test]
fn a_revoked_workload_under_the_name_refuses_the_install_as_inactive() -> Test {
    // As when the home is restored from before an install the identity
    // home has since revoked.
    let name = erp_workload()?;
    let w = World::new()?;
    squat(&w, &name)?;
    w.idp.revoke_workload(&name)?;
    let refused = w
        .install("erp", ERP, 0x4552_5001)
        .err()
        .ok_or("a refusal")?;
    assert!(
        matches!(refused.downcast_ref::<Error>(), Some(Error::PluginInactive)),
        "{refused}"
    );
    let record = PluginHost::record(&w.home, &PluginId::new("erp")?)?.ok_or("a record")?;
    assert!(w
        .home
        .govern_read(|tx| tx.grants_held_by(record.principal()))?
        .is_empty());
    Ok(())
}

/// How long either side of a [`Gate`] waits for the other.
const WAIT: Duration = Duration::from_secs(10);

/// A clock that, armed for one thread, holds it at its next reading until
/// the test lets it go: the seam through which a test orders a call into
/// the identity home after another.
struct Gate {
    clock: Arc<ManualClock>,
    armed: Mutex<Option<(ThreadId, SyncSender<()>, Receiver<()>)>>,
}

impl Clock for Gate {
    fn monotonic(&self) -> MonotonicInstant {
        self.clock.monotonic()
    }

    fn wall(&self) -> Result<Timestamp, worth_value::Error> {
        let here = thread::current().id();
        let held = self
            .armed
            .lock()
            .ok()
            .and_then(|mut armed| armed.take_if(|(at, _, _)| *at == here));
        if let Some((_, entered, release)) = held
            && entered.send(()).is_ok()
        {
            release.recv_timeout(WAIT).ok();
        }
        self.clock.wall()
    }
}

#[test]
fn a_suspension_between_claim_and_registration_leaves_no_workload_that_mints() -> Test {
    let mut w = World::new()?;
    let gate = Arc::new(Gate {
        clock: w.clock.clone(),
        armed: Mutex::new(None),
    });
    w.reopen_idp(gate.clone())?;
    let plugin = key("plugin")?;
    let signed =
        PluginManifest::new(spec("erp", &plugin, ERP, 0x4552_5001))?.sign_pq(&w.publisher)?;
    let manifest = PluginManifest::verify_pq(&signed, w.publisher.verifying_key(), &[])?;
    let id = PluginId::new("erp")?;
    let ((entered_at, entered), (release, released)) = (sync_channel(1), sync_channel(1));
    let installed = thread::scope(|scope| -> Test<Result<(), String>> {
        let install = scope.spawn(|| {
            let armed = (thread::current().id(), entered_at, released);
            gate.armed.lock().map_err(|_| "a gate")?.replace(armed);
            let installed = PluginHost::install(&w.home, &w.idp, manifest);
            installed.map(drop).map_err(|e| e.to_string())
        });
        // The install has claimed the id and is registering its workload;
        // the whole suspension lands before the registration does.
        entered.recv_timeout(WAIT)?;
        PluginHost::suspend(&w.home, &w.idp, &id)?;
        release.send(())?;
        Ok(install.join().map_err(|_| "the install panicked")?)
    })?;
    assert_eq!(installed.err(), Some(Error::PluginInactive.to_string()));
    let record = PluginHost::record(&w.home, &id)?.ok_or("a record")?;
    assert_eq!(record.state(), PluginState::Suspended);
    // The workload the refused install registered was retired with it.
    let exp = Timestamp::from_unix_micros(w.home.clock()?.unix_micros() + 60_000_000);
    let assertion = plugin.client_assertion(record.workload(), ENDPOINT, [1; 16], exp)?;
    let minted = w.idp.workload_token(&assertion, ENDPOINT, None);
    assert!(
        matches!(minted, Err(worth_sso::Error::WorkloadRevoked)),
        "{minted:?}"
    );
    Ok(())
}

#[test]
fn restricted_fields_open_only_for_the_plugins_purpose_and_both_halves_are_revoked() -> Test {
    let w = World::new()?;
    let k = key("plugin")?;
    let mut s = spec("vault", &k, ERP, 0x4552_5001);
    let [branch, ..] = super::plugin_world::grants();
    let every = [
        Ability::Read,
        Ability::ReadSensitive,
        Ability::Reveal,
        Ability::Write,
    ];
    s.grants = vec![
        branch,
        GrantSpec {
            rights: Rights::of(&every),
            target: GrantTarget::Scope(VAULT),
        },
    ];
    s.webhooks.clear();
    let plugin = w.install_spec(k, s)?;
    let principal = plugin.installed.principal();
    let held = w.home.govern_read(|tx| tx.grants_held_by(principal))?;
    let on_vault: Vec<_> = held
        .iter()
        .filter(|g| g.target() == GrantTarget::Scope(VAULT))
        .collect();
    assert_eq!(on_vault.len(), 2);
    for grant in &on_vault {
        let sensitive = grant.rights().contains(Ability::ReadSensitive);
        assert_eq!(grant.purpose(), sensitive.then_some(ERP), "{grant:?}");
    }
    let session = PluginHost::open_session(&w.home, plugin.installed.plugin_id())?;
    let row = session.act(Run::fresh(session.principal(), Synced {}), |d, _| {
        Ok(d.in_scope(VAULT).insert(Vault { owner: 1, code: 42 })?)
    })?;
    assert_eq!(session.pin()?.view(row)?.code.present(), Some(42));
    // Granted the rows of the branch for every purpose, it enters and reads
    // them for another one too: the field alone stays withheld there.
    let (main, vault) = (GrantTarget::Branch(MAIN), GrantTarget::Scope(VAULT));
    for (id, ability, target) in [
        (&b"enter"[..], Ability::Enter, main),
        (&b"rows"[..], Ability::Read, vault),
    ] {
        let rights = Rights::of(&[ability]);
        w.home.govern(|tx| {
            tx.grant(&Grant::allow(
                worth_query_host::grant_named(id),
                principal,
                rights,
                target,
            ))
        })?;
    }
    for other in [None, Some(SHIPPING), Some(PurposeId::new(99))] {
        let elsewhere = w.home.session(principal)?.with_purpose(other);
        let seen = elsewhere.pin()?.view(row)?;
        assert_eq!(
            (seen.owner, seen.code),
            (1, Disclosed::Withheld),
            "{other:?}"
        );
    }
    w.home
        .govern(|tx| tx.revoke(main, worth_query_host::grant_named(b"enter")))?;
    w.home
        .govern(|tx| tx.revoke(vault, worth_query_host::grant_named(b"rows")))?;
    PluginHost::suspend(&w.home, &w.idp, plugin.installed.plugin_id())?;
    assert!(w
        .home
        .govern_read(|tx| tx.grants_held_by(principal))?
        .is_empty());
    Ok(())
}

/// A plugin's code cannot reuse its principal for a purpose its publisher
/// never signed: its branch, its orders and its catalog all close.
#[test]
fn a_plugins_principal_reads_nothing_for_another_purpose() -> Test {
    let w = World::new()?;
    let erp = w.install("erp", ERP, 0x4552_5001)?;
    let session = PluginHost::open_session(&w.home, erp.installed.plugin_id())?;
    session.act(Run::fresh(session.principal(), Synced {}), |d, _| {
        super::plugin_world::land(d, &order(7, 1))
    })?;
    let principal = erp.installed.principal();
    let rows = |purpose| -> Test<usize> {
        let session = w.home.session(principal)?.with_purpose(purpose);
        Ok(session.pin()?.query(Orders)?.rows().len())
    };
    assert_eq!(rows(Some(ERP))?, 1);
    for other in [None, Some(SHIPPING)] {
        assert!(rows(other).is_err(), "{other:?} enters the branch");
    }
    // Entering for every purpose still discloses no order it was granted.
    let enter = Rights::of(&[Ability::Enter, Ability::Read]);
    let main = GrantTarget::Branch(MAIN);
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"enter"),
            principal,
            enter,
            main,
        ))
    })?;
    for other in [None, Some(SHIPPING)] {
        assert_eq!(rows(other)?, 0, "{other:?} reads the orders");
    }
    assert_eq!(rows(Some(ERP))?, 1);
    Ok(())
}

#[test]
fn a_plugins_lane_never_leases_another_principals_job_before_or_after_suspension() -> Test {
    let w = World::new()?;
    let (erp, ship) = (
        w.install("erp", ERP, 0x4552_5001)?,
        w.install("ship", SHIPPING, 0x5348_5001)?,
    );
    let (mut worker, erp_leases, _) = w.workers(&erp, &ship)?;
    // The owner is active and holds rights of its own: still not the plugin.
    let foreign = w.enqueue_for::<SyncOrder>(JobAuthority::Workload(w.owner), 1)?;
    let own = w.enqueue::<SyncOrder>(&erp, 2)?;
    worker.drain_due()?;
    let lease = erp_leases.try_recv()?;
    assert!(
        erp_leases.try_recv().is_err(),
        "one lease, the plugin's own"
    );
    assert_eq!(w.jobs.verify(&lease)?.job(), own);
    assert!(matches!(
        w.jobs.status(&w.home.session(w.owner)?, foreign)?,
        JobStatus::RefusedAuthority { .. }
    ));
    PluginHost::suspend(&w.home, &w.idp, erp.installed.plugin_id())?;
    let after = w.enqueue_for::<SyncOrder>(JobAuthority::Workload(w.owner), 3)?;
    worker.drain_due()?;
    assert!(erp_leases.try_recv().is_err());
    assert!(matches!(
        w.jobs.status(&w.home.session(w.owner)?, after)?,
        JobStatus::RefusedAuthority { .. }
    ));
    let _ = ShipOrder;
    Ok(())
}

#[test]
fn a_session_opened_before_a_suspension_neither_reads_nor_acts_after_it() -> Test {
    let w = World::new()?;
    let erp = w.install("erp", ERP, 0x4552_5001)?;
    let session = PluginHost::open_session(&w.home, erp.installed.plugin_id())?;
    session.pin()?;
    PluginHost::suspend(&w.home, &w.idp, erp.installed.plugin_id())?;
    assert!(session.pin().is_err());
    let acted = session.act(Run::fresh(session.principal(), Synced {}), |d, _| {
        super::plugin_world::land(d, &order(1, 1))
    });
    assert!(acted.is_err());
    assert_eq!(w.orders()?, []);
    Ok(())
}

fn order(order: u64, seq: u64) -> super::plugin_mart::OrderSeq {
    super::plugin_mart::OrderSeq { order, seq }
}
