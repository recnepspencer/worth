//! A plugin's lifecycle: its signed manifest is its only way in, an
//! install provisions its workload, principal and least grants once, and
//! one suspension severs governance, identity and work for it alone.
use worth_jobs::{
    Error, GrantSpec, InboxStatus, PluginAdmission, PluginHost, PluginId, PluginManifest,
    PluginState, RejectReason,
};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{GrantTarget, PrincipalStatus, Run, MAIN};
use worth_query_ops::plugin_forbidden_rights;
use worth_query_ops::OpsGovernanceTxExt;

use super::plugin_world::{
    grants, key, spec, ShipOrder, SyncOrder, Synced, Test, World, CATALOG, ERP, SCOPE, SHIPPING,
};

#[test]
fn a_manifest_verifies_only_under_its_publisher_and_every_tamper_reads_alike() -> Test {
    let w = World::new()?;
    let plugin = key("plugin")?;
    let manifest = PluginManifest::new(spec("erp", &plugin, ERP, 0x4552_5001))?;
    let signed = manifest.sign_pq(&w.publisher)?;
    let verified = PluginManifest::verify_pq(&signed, w.publisher.verifying_key(), &[])?;
    assert_eq!(verified.digest(), manifest.digest());
    assert_eq!(verified.to_bytes(), manifest.to_bytes());
    assert_eq!(
        (verified.purpose(), verified.effects()),
        (ERP, &[(0x4552_5001, 1)][..])
    );
    let stranger = key("stranger")?;
    let foreign = PluginManifest::verify_pq(&signed, stranger.verifying_key(), &[]);
    assert!(matches!(foreign, Err(Error::ManifestRefused)));
    for at in [0, signed.len() / 4, signed.len() / 2, signed.len() - 1] {
        let mut tampered = signed.clone();
        if let Some(byte) = tampered.get_mut(at) {
            *byte ^= 1;
        }
        let refused = PluginManifest::verify_pq(&tampered, w.publisher.verifying_key(), &[]);
        assert!(matches!(refused, Err(Error::ManifestRefused)), "byte {at}");
    }
    Ok(())
}

#[test]
fn a_manifest_refuses_administration_and_a_staged_plugins_writes_on_main() -> Test {
    let k = key("plugin")?;
    let forbidden = plugin_forbidden_rights();
    assert_eq!(
        forbidden,
        Rights::of(&[
            Ability::Merge,
            Ability::Approve,
            Ability::Fork,
            Ability::Protect,
            Ability::BreakGlass,
            Ability::Delete,
        ]),
        "plugin forbidden rights must match every branch-lifecycle admin right"
    );
    for admin in [
        Ability::Merge,
        Ability::Approve,
        Ability::Fork,
        Ability::Protect,
        Ability::BreakGlass,
        Ability::Delete,
    ] {
        assert!(forbidden.contains(admin));
        for target in [GrantTarget::Branch(MAIN), GrantTarget::Scope(SCOPE)] {
            let mut s = spec("p", &k, ERP, 1);
            s.grants = vec![GrantSpec {
                rights: Rights::of(&[Ability::Read, admin]),
                target,
            }];
            // A branch's right on a scope is no right at all: refused first.
            let expected = match matches!(target, GrantTarget::Branch(_)) {
                true => Error::PluginOverPrivileged,
                false => Error::ManifestRefused,
            };
            let refused = PluginManifest::new(s);
            assert!(
                matches!(&refused, Err(e) if e.to_string() == expected.to_string()),
                "{admin:?} {refused:?}"
            );
        }
    }
    for lifecycle in [Ability::Enter, Ability::Commit] {
        let mut s = spec("p", &k, ERP, 1);
        s.grants = vec![GrantSpec {
            rights: Rights::of(&[Ability::Read, lifecycle]),
            target: GrantTarget::Scope(SCOPE),
        }];
        assert!(
            matches!(PluginManifest::new(s), Err(Error::ManifestRefused)),
            "{lifecycle:?}"
        );
    }
    let staged = PluginAdmission::StagingBranch {
        branch_prefix: "intake/erp".into(),
        max_open_branches: 4,
        require_quorum: false,
    };
    let [_, orders, _] = grants();
    let mut s = spec("p", &k, ERP, 1);
    s.admission = staged.clone();
    assert!(matches!(
        PluginManifest::new(s.clone()),
        Err(Error::PluginOverPrivileged)
    ));
    // Without any right to write `MAIN`, a staged plugin keeps its scope.
    s.grants = vec![
        GrantSpec {
            rights: Rights::of(&[Ability::Enter, Ability::Read]),
            target: GrantTarget::Branch(MAIN),
        },
        orders,
    ];
    assert!(PluginManifest::new(s).is_ok());
    Ok(())
}

#[test]
fn a_manifest_refuses_unsafe_ids_duplicates_and_invalid_policies() -> Test {
    let k = key("plugin")?;
    let refused = |s| matches!(PluginManifest::new(s), Err(Error::ManifestRefused));
    for id in ["", "Upper", "a b", "../x", &"x".repeat(49)] {
        assert!(refused(spec(id, &k, ERP, 1)), "id {id:?}");
        assert!(PluginId::new(id).is_err());
    }
    let mut lanes = spec("p", &k, ERP, 1);
    lanes.effects.push((1, 1));
    assert!(refused(lanes));
    let mut targets = spec("p", &k, ERP, 1);
    let [_, orders, _] = grants();
    targets.grants.push(orders);
    assert!(refused(targets));
    let mut hooks = spec("p", &k, ERP, 1);
    let hook = hooks.webhooks.first().cloned().ok_or("a webhook")?;
    hooks.webhooks.push(hook);
    assert!(refused(hooks));
    let mut provider = spec("p", &k, ERP, 1);
    provider.webhooks.first_mut().ok_or("a webhook")?.provider = "Erp!".into();
    assert!(refused(provider));
    let mut empty = spec("p", &k, ERP, 1);
    empty.grants.first_mut().ok_or("a grant")?.rights = Rights::NONE;
    assert!(refused(empty));
    for (prefix, room) in [("", 4), ("intake//x", 4), ("intake/..", 4), ("intake", 0)] {
        let mut staged = spec("p", &k, ERP, 1);
        staged.grants.clear();
        staged.admission = PluginAdmission::StagingBranch {
            branch_prefix: prefix.into(),
            max_open_branches: room,
            require_quorum: false,
        };
        assert!(refused(staged), "policy {prefix:?} {room}");
    }
    Ok(())
}

#[test]
fn an_install_provisions_once_and_a_conflicting_manifest_is_refused() -> Test {
    let w = World::new()?;
    let erp = w.install("erp", ERP, 0x4552_5001)?;
    let principal = erp.installed.principal();
    assert_eq!(erp.installed.state(), PluginState::Active);
    let held = w.home.govern_read(|tx| {
        assert_eq!(tx.principal_status(principal)?, PrincipalStatus::Active);
        tx.grants_held_by(principal)
    })?;
    assert!(held.iter().all(|grant| !grant.is_delegable()));
    // All it reads it reads for its purpose; no purpose binds a write.
    let half = |purpose, target| {
        let mut on = held
            .iter()
            .filter(|g| (g.purpose(), g.target()) == (purpose, target));
        on.next().map(|g| g.rights())
    };
    let (main, orders) = (GrantTarget::Branch(MAIN), GrantTarget::Scope(SCOPE));
    let reads = Rights::of(&[Ability::Read]);
    let writes = Rights::of(&[Ability::Write]);
    assert_eq!(half(Some(ERP), main), Some(reads.with(Ability::Enter)));
    assert_eq!(half(None, main), Some(writes.with(Ability::Commit)));
    assert_eq!(half(Some(ERP), orders), Some(reads));
    assert_eq!(half(None, orders), Some(writes));
    assert_eq!(half(Some(ERP), GrantTarget::Scope(CATALOG)), Some(reads));
    assert_eq!(held.len(), 5);
    w.token(&erp, 1)?;
    // The same manifest again changes nothing.
    let manifest = PluginManifest::verify_pq(&erp.signed, w.publisher.verifying_key(), &[])?;
    let again = PluginHost::install(&w.home, &w.idp, manifest)?;
    assert_eq!(again.principal(), principal);
    assert_eq!(
        w.home.govern_read(|tx| tx.grants_held_by(principal))?.len(),
        5
    );
    // Another manifest under the same id never replaces it.
    let other = PluginManifest::new(spec("erp", &key("other")?, ERP, 0x4552_5001))?;
    let other = PluginManifest::verify_pq(
        &other.sign_pq(&w.publisher)?,
        w.publisher.verifying_key(),
        &[],
    )?;
    let conflict = PluginHost::install(&w.home, &w.idp, other);
    assert!(
        matches!(conflict, Err(Error::PluginConflict)),
        "{conflict:?}"
    );
    assert_eq!(
        w.home.govern_read(|tx| tx.grants_held_by(principal))?.len(),
        5
    );
    Ok(())
}

#[test]
fn a_plugin_is_served_only_the_lanes_and_providers_its_manifest_declares() -> Test {
    let w = World::new()?;
    let erp = w.install("erp", ERP, 0x4552_5001)?;
    let ship = w.install("ship", SHIPPING, 0x5348_5001)?;
    let id = erp.installed.plugin_id();
    let refused = PluginHost::serve_jobs::<_, ShipOrder>(
        &w.jobs,
        id,
        worth_query_ops::HomeWorkerBuilder::new(&w.home),
        |_| Ok(()),
    );
    assert!(matches!(refused, Err(Error::UndeclaredRoute)));
    // The shipping plugin owns no provider, and the ERP's needs its principal.
    assert!(matches!(w.erp(&ship), Err(Error::UndeclaredRoute)));
    w.erp(&erp)?;
    Ok(())
}

#[test]
fn a_plugin_session_acts_as_the_plugin_for_its_purpose_alone() -> Test {
    let w = World::new()?;
    let erp = w.install("erp", ERP, 0x4552_5001)?;
    let session = PluginHost::open_session(&w.home, erp.installed.plugin_id())?;
    assert_eq!(session.principal(), erp.installed.principal());
    assert_eq!(session.purpose(), Some(ERP));
    session.act(Run::fresh(session.principal(), Synced {}), |d, _| {
        super::plugin_world::land(d, &order(7, 1))
    })?;
    assert_eq!(w.orders()?, [(7, 1)]);
    let ship = w.install("ship", SHIPPING, 0x5348_5001)?;
    assert_ne!(ship.installed.principal(), erp.installed.principal());
    Ok(())
}

fn order(order: u64, seq: u64) -> super::plugin_world::OrderSeq {
    super::plugin_world::OrderSeq { order, seq }
}

#[test]
fn one_suspension_severs_every_plane_of_one_plugin_and_spares_its_sibling() -> Test {
    let w = World::new()?;
    let (erp, ship) = (
        w.install("erp", ERP, 0x4552_5001)?,
        w.install("ship", SHIPPING, 0x5348_5001)?,
    );
    let (mut worker, erp_leases, ship_leases) = w.workers(&erp, &ship)?;
    w.enqueue::<SyncOrder>(&erp, 1)?;
    w.enqueue::<ShipOrder>(&ship, 2)?;
    worker.drain_due()?;
    let (in_flight, shipping) = (erp_leases.try_recv()?, ship_leases.try_recv()?);
    let mount = w.erp(&erp)?;
    PluginHost::suspend(&w.home, &w.idp, erp.installed.plugin_id())?;
    // Governance: principal deactivated, grants gone, record suspended.
    let principal = erp.installed.principal();
    w.home.govern_read(|tx| {
        assert_ne!(tx.principal_status(principal)?, PrincipalStatus::Active);
        assert!(tx.grants_held_by(principal)?.is_empty());
        Ok::<_, Error>(())
    })?;
    let record = PluginHost::record(&w.home, erp.installed.plugin_id())?.ok_or("a record")?;
    assert_eq!(record.state(), PluginState::Suspended);
    // Identity: no token is issued to it any more.
    assert!(w.token(&erp, 2).is_err());
    // Work: its leased result, a new job and its webhooks all land nothing.
    let refused = w.complete::<SyncOrder>(&in_flight, 1);
    assert!(matches!(refused, Err(Error::JobEnded)), "{refused:?}");
    let unserved = w.enqueue::<SyncOrder>(&erp, 3)?;
    worker.drain_due()?;
    assert!(
        erp_leases.try_recv().is_err(),
        "no lease for a suspended plugin"
    );
    assert!(matches!(
        w.jobs.status(&w.home.session(w.owner)?, unserved)?,
        worth_jobs::JobStatus::RefusedAuthority { .. }
    ));
    let (headers, body) = w.event(&erp, "evt-1", 4, 1)?;
    let receipt = mount.receive(&headers, &body)?;
    let admitted = mount.admit(receipt.key)?;
    let authority = RejectReason::Authority;
    assert_eq!(admitted, InboxStatus::Rejected { reason: authority });
    assert!(matches!(
        PluginHost::open_session(&w.home, erp.installed.plugin_id()),
        Err(Error::PluginInactive)
    ));
    // It is never installed again, and suspending again changes nothing.
    let manifest = PluginManifest::verify_pq(&erp.signed, w.publisher.verifying_key(), &[])?;
    assert!(matches!(
        PluginHost::install(&w.home, &w.idp, manifest),
        Err(Error::PluginInactive)
    ));
    PluginHost::suspend(&w.home, &w.idp, erp.installed.plugin_id())?;
    // The shipping plugin goes on.
    w.token(&ship, 3)?;
    w.complete::<ShipOrder>(&shipping, 1)?;
    PluginHost::open_session(&w.home, ship.installed.plugin_id())?;
    assert_eq!(w.orders()?, [(2, 1)]);
    Ok(())
}
