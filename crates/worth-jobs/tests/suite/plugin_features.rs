//! Feature authority follows a replacement only where it was inherited.
use super::plugin_world::{key, spec, SyncOrder, Test, World, ERP, SHIPPING};
use worth_jobs::{Error, JobAuthority, PluginHost, PluginManifest};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{Grant, GrantTarget, MAIN};
use worth_query_ops::{OpsGovernanceTxExt, OpsSessionBranchesExt};

#[test]
fn existing_features_keep_only_the_replacements_manifest_rights() -> Test {
    let w = World::new()?;
    let worker = key("worker")?;
    let mut next = spec("erp", &worker, ERP, 0x4552_5001);
    let mut first = next.clone();
    let main = first.grants.first_mut().ok_or("branch")?;
    main.rights = main.rights.with(Ability::ReadSensitive);
    let mut erp = w.install_spec(worker, first)?;
    let ship = w.install("ship", SHIPPING, 0x5348_5001)?;
    let id = erp.installed.plugin_id().clone();
    w.home.govern(|tx| {
        tx.grant(&Grant::allow(
            worth_query_host::grant_named(b"fork"),
            w.owner,
            Rights::of(&[Ability::Fork]),
            GrantTarget::Branch(MAIN),
        ))
    })?;
    let owner = w.home.session(w.owner)?;
    let feature = worth_query_ops::OpsHome::new(&w.home).fork_feature(&owner, "design")?;
    let inert = owner
        .branches()
        .create_withholding("quarantine", Rights::of(&[Ability::Commit]))?;
    owner.branches().switch(feature)?;
    next.version = 2;
    let expected = next.grants.first().ok_or("branch")?.rights;
    let signed = PluginManifest::new(next)?.sign_pq(&w.publisher)?;
    let root = w.publisher.verifying_key();
    for round in 0..3 {
        let principal = erp.installed.principal();
        let (mut worker, leases, _) = w.workers(&erp, &ship)?;
        let mut dispatch = |order| -> Test<_> {
            let job = w.ask::<SyncOrder>(&owner, JobAuthority::Workload(principal), order)?;
            worker.drain_due()?;
            let status = w.jobs.status(&w.home.session(w.owner)?, job)?;
            Ok(leases
                .try_recv()
                .map_err(|_| format!("round {round}: {status:?}"))?)
        };
        let order = 2 * round + 1;
        let lease = dispatch(order)?;
        assert_eq!(w.complete::<SyncOrder>(&lease, 1)?.origin, feature);
        if round > 0 {
            let held = w.home.govern_read(|tx| tx.grants_held_by(principal))?;
            assert!(held
                .iter()
                .all(|g| g.target() != GrantTarget::Branch(inert)));
            // Its reads stay bound to its purpose there, as on `MAIN`.
            let half = |purpose| {
                held.iter()
                    .filter(|g| g.target() == GrantTarget::Branch(feature))
                    .filter(|g| g.purpose() == purpose)
                    .fold(Rights::NONE, |all, g| all.union(g.rights()))
            };
            let bound = expected.intersect(Rights::DISCLOSING);
            assert_eq!(half(Some(ERP)), bound);
            assert_eq!(half(None), expected.without(bound));
        }
        if round == 2 {
            break;
        }
        let stale = dispatch(order + 1)?;
        erp.installed = if round == 0 {
            PluginHost::upgrade(
                &w.home,
                &w.idp,
                &id,
                PluginManifest::verify_pq(&signed, root, &[])?,
            )?
        } else {
            PluginHost::suspend(&w.home, &w.idp, &id)?;
            let approval = PluginHost::record(&w.home, &id)?
                .ok_or("suspended")?
                .sign_recovery(&w.publisher)?;
            PluginHost::recover(&w.home, &w.idp, &id, root, &approval)?
        };
        let retired = w.home.govern_read(|tx| tx.grants_held_by(principal))?;
        assert!(retired
            .iter()
            .all(|g| g.target() != GrantTarget::Branch(feature)));
        assert!(matches!(
            w.complete::<SyncOrder>(&stale, 1),
            Err(Error::JobEnded)
        ));
    }
    Ok(())
}
