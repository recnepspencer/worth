//! Installing and suspending a plugin span two homes, and the identity
//! home can lose power between them. A crash at each of its syncs in turn
//! leaves a call that, made again on the reopened identity home, converges:
//! a suspension severs all three planes of the one plugin and leaves its
//! sibling serving, and an install activates the plugin exactly once.
use worth_jobs::{Error, PluginHost, PluginManifest, PluginState};
use worth_query_decl::Timestamp;
use worth_query_host::PrincipalStatus;
use worth_query_ops::OpsGovernanceTxExt;
use worth_store::{FaultEffect, FaultPlan, MediaOp};

use super::plugin_world::{key, spec, ShipOrder, SyncOrder, Test, World, ENDPOINT, ERP, SHIPPING};

#[test]
fn a_suspension_cut_off_between_the_homes_converges_when_called_again() -> Test {
    let (mut cut, mut k) = (0, 0);
    loop {
        k += 1;
        let plan = FaultPlan::crash_at(MediaOp::Sync, k, FaultEffect::CrashBefore);
        let Ok(mut w) = World::with_idp(plan) else {
            continue;
        };
        let (Ok(erp), Ok(ship)) = (
            w.install("erp", ERP, 0x4552_5001),
            w.install("ship", SHIPPING, 0x5348_5001),
        ) else {
            continue;
        };
        let (mut worker, leases, ship_leases) = w.workers(&erp, &ship)?;
        w.enqueue::<SyncOrder>(&erp, 1)?;
        w.enqueue::<ShipOrder>(&ship, 2)?;
        worker.drain_due()?;
        let (lease, shipping) = (leases.try_recv()?, ship_leases.try_recv()?);
        let id = erp.installed.plugin_id().clone();
        if PluginHost::suspend(&w.home, &w.idp, &id).is_ok() {
            assert!(cut > 0, "some crash fell between the homes");
            return Ok(());
        }
        cut += 1;
        // The home's plane was severed before the identity home's.
        let principal = erp.installed.principal();
        w.home.govern_read(|tx| {
            assert_ne!(
                tx.principal_status(principal)?,
                PrincipalStatus::Active,
                "sync {k}"
            );
            assert!(tx.grants_held_by(principal)?.is_empty(), "sync {k}");
            Ok::<_, Error>(())
        })?;
        w.reopen_idp(w.clock.clone())?;
        PluginHost::suspend(&w.home, &w.idp, &id)?;
        let record = PluginHost::record(&w.home, &id)?.ok_or("a record")?;
        assert_eq!(record.state(), PluginState::Suspended, "sync {k}");
        assert!(
            w.token(&erp, 9).is_err(),
            "sync {k}: a token after suspension"
        );
        let refused = w.complete::<SyncOrder>(&lease, 1);
        assert!(
            matches!(refused, Err(Error::JobEnded)),
            "sync {k}: {refused:?}"
        );
        w.token(&ship, 9)?;
        w.complete::<ShipOrder>(&shipping, 1)?;
        assert_eq!(w.orders()?, [(2, 1)], "sync {k}");
    }
}

#[test]
fn an_install_cut_off_between_the_homes_activates_once_when_called_again() -> Test {
    let (mut cut, mut k) = (0, 0);
    loop {
        k += 1;
        let plan = FaultPlan::crash_at(MediaOp::Sync, k, FaultEffect::CrashBefore);
        let Ok(mut w) = World::with_idp(plan) else {
            continue;
        };
        let plugin = key("plugin")?;
        let signed =
            PluginManifest::new(spec("erp", &plugin, ERP, 0x4552_5001))?.sign_pq(&w.publisher)?;
        let root = w.publisher.verifying_key().clone();
        let manifest = || PluginManifest::verify_pq(&signed, &root, &[]);
        if PluginHost::install(&w.home, &w.idp, manifest()?).is_ok() {
            assert!(cut > 0, "some crash fell between the homes");
            return Ok(());
        }
        cut += 1;
        let id = manifest()?.plugin_id().clone();
        let claimed = PluginHost::record(&w.home, &id)?.ok_or("a claimed record")?;
        assert_eq!(claimed.state(), PluginState::Installing, "sync {k}");
        assert!(w
            .home
            .govern_read(|tx| tx.grants_held_by(claimed.principal()))?
            .is_empty());
        w.reopen_idp(w.clock.clone())?;
        let installed = PluginHost::install(&w.home, &w.idp, manifest()?)?;
        assert_eq!(installed.state(), PluginState::Active, "sync {k}");
        assert_eq!(
            w.home
                .govern_read(|tx| tx.grants_held_by(installed.principal()))?
                .len(),
            5,
            "sync {k}"
        );
        let exp = Timestamp::from_unix_micros(w.home.clock()?.unix_micros() + 60_000_000);
        let assertion = plugin.client_assertion(installed.workload(), ENDPOINT, [1; 16], exp)?;
        w.idp.workload_token(&assertion, ENDPOINT, None)?;
    }
}
