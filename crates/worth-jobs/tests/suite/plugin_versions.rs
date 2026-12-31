//! Signed declarations and the boundary between generations of one plugin.
mod discovery;

use super::plugin_world::{
    checked, config, key, spec, Mart, SyncOrder, Test, World, ERP, HOME, SHIPPING,
};
use worth_jobs::{Error, PluginHost, PluginManifest, PluginSection, PluginState, SectionSchema};
use worth_query_open::{RamDisk, RamMedia};
use worth_sso::HybridSigningKey;

const LANE: u64 = 0x4552_5001;
const KEY: &str = "solver.resources";

fn verified(
    id: &str,
    version: u64,
    worker: &HybridSigningKey,
    publisher: &HybridSigningKey,
) -> Test<worth_jobs::VerifiedPluginManifest> {
    let mut s = spec(id, worker, ERP, LANE);
    s.version = version;
    s.sections.push(PluginSection::new(KEY, &version)?);
    let signed = PluginManifest::new(s)?.sign_pq(publisher)?;
    Ok(PluginManifest::verify_pq(
        &signed,
        publisher.verifying_key(),
        &[SectionSchema::of::<u64>(KEY)],
    )?)
}

#[test]
fn every_section_key_type_and_payload_is_signed_and_the_host_selects_its_decoder() -> Test {
    let worker = key("worker")?;
    let publisher = key("publisher")?;
    let mut s = spec("solver", &worker, ERP, LANE);
    let marker = 0x9038_7156_a1b7_dae2_u64;
    s.sections = vec![
        PluginSection::new(KEY, &marker)?,
        PluginSection::new("cad", &true)?,
    ];
    let manifest = PluginManifest::new(s.clone())?;
    s.sections.reverse();
    assert_eq!(manifest.to_bytes(), PluginManifest::new(s)?.to_bytes());
    let signed = manifest.sign_pq(&publisher)?;
    let root = publisher.verifying_key();
    let schemas = [
        SectionSchema::of::<u64>(KEY),
        SectionSchema::of::<bool>("cad"),
    ];
    let admitted = PluginManifest::verify_pq(&signed, root, &schemas)?;
    let [cad, resources] = admitted.sections() else {
        return Err("two sections".into());
    };
    assert_eq!(cad.key(), "cad");
    assert!(cad.decode::<bool>()?);
    assert_eq!(resources.decode::<u64>()?, marker);
    assert!(PluginManifest::verify_pq(&signed, root, &[]).is_err());
    let wrong = [
        SectionSchema::of::<i64>(KEY),
        SectionSchema::of::<bool>("cad"),
    ];
    assert!(PluginManifest::verify_pq(&signed, root, &wrong).is_err());
    let column = worth_value::encode_column(&marker)?.into_vec();
    let position = |bytes: &[u8]| {
        signed
            .windows(bytes.len())
            .position(|b| b == bytes)
            .ok_or("signed field")
    };
    let tag = position(&column)?;
    for at in [position(KEY.as_bytes())?, tag, tag + 8] {
        let mut altered = signed.clone();
        *altered.get_mut(at).ok_or("signed byte")? ^= 1;
        assert!(matches!(
            PluginManifest::verify_pq(&altered, root, &schemas),
            Err(Error::ManifestRefused)
        ));
    }
    Ok(())
}

#[test]
fn sections_are_bounded_unique_and_have_no_empty_components() -> Test {
    for bad in ["", "X", "a..b", ".b", "a.", "a/b", &"a".repeat(65)] {
        assert!(PluginSection::new(bad, &true).is_err());
    }
    assert!(PluginSection::new(KEY, &vec![1_u8; 4096]).is_err());
    let mut s = spec("solver", &key("worker")?, ERP, LANE);
    s.sections = vec![
        PluginSection::new(KEY, &1_u32)?,
        PluginSection::new(KEY, &true)?,
    ];
    assert!(PluginManifest::new(s.clone()).is_err());
    s.sections = (0..17)
        .map(|i| PluginSection::new(&format!("part{i}"), &true))
        .collect::<Result<_, _>>()?;
    assert!(PluginManifest::new(s.clone()).is_err());
    s.sections.pop();
    PluginManifest::new(s.clone())?;
    s.version = 0;
    assert!(PluginManifest::new(s).is_err());
    Ok(())
}

#[test]
fn upgrades_and_recoveries_never_reactivate_old_leases_sessions_or_workloads() -> Test {
    let w = World::new()?;
    let mut erp = w.install("erp", ERP, LANE)?;
    let ship = w.install("ship", SHIPPING, 0x5348_5001)?;
    let id = erp.installed.plugin_id().clone();
    let root = w.publisher.verifying_key();
    let newer = verified("erp", 2, &erp.key, &w.publisher)?;
    for order in 1..=2 {
        let session = PluginHost::open_session(&w.home, &id)?;
        let (mut worker, leases, _) = w.workers(&erp, &ship)?;
        w.enqueue::<SyncOrder>(&erp, order)?;
        worker.drain_due()?;
        let lease = leases.try_recv()?;
        let next = if order == 1 {
            PluginHost::upgrade(&w.home, &w.idp, &id, newer.clone())?
        } else {
            PluginHost::suspend(&w.home, &w.idp, &id)?;
            let suspended = PluginHost::record(&w.home, &id)?.ok_or("suspended")?;
            let forged = suspended.sign_recovery(&erp.key)?;
            assert!(
                PluginHost::recover(&w.home, &w.idp, &id, erp.key.verifying_key(), &forged)
                    .is_err()
            );
            assert!(PluginHost::recover(&w.home, &w.idp, &id, root, &forged).is_err());
            assert!(PluginHost::upgrade(
                &w.home,
                &w.idp,
                &id,
                verified("erp", 3, &erp.key, &w.publisher)?
            )
            .is_err());
            let signature = suspended.sign_recovery(&w.publisher)?;
            PluginHost::recover(&w.home, &w.idp, &id, root, &signature)?
        };
        assert_ne!(next.principal(), erp.installed.principal());
        assert!(session.pin().is_err());
        assert!(w.token(&erp, 8).is_err());
        assert!(matches!(
            w.jobs.heartbeat(&w.jobs.verify(&lease)?, None),
            Err(Error::JobEnded)
        ));
        assert!(matches!(
            w.complete::<SyncOrder>(&lease, 1),
            Err(Error::JobEnded)
        ));
        erp.installed = next;
        w.token(&erp, 9)?;
    }
    let (mut worker, leases, _) = w.workers(&erp, &ship)?;
    w.enqueue::<SyncOrder>(&erp, 3)?;
    worker.drain_due()?;
    w.complete::<SyncOrder>(&leases.try_recv()?, 1)?;
    assert_eq!(w.orders()?, [(3, 1)]);
    Ok(())
}

#[test]
fn cold_discovery_crosses_audit_pages_and_returns_each_current_installation_once() -> Test {
    use std::num::NonZeroU8;

    let w = World::new()?;
    let disk = RamDisk::new();
    let open = || {
        checked(worth_query_open::HomeBuilder::<Mart>::new(
            RamMedia::new(&disk),
            config(HOME, &w.clock),
        ))
        .open()
        .map(|x| x.0)
    };
    let home = open()?;
    let mut found = Vec::new();
    PluginHost::visit_installations(&home, NonZeroU8::MIN, |p| found.push(p))?;
    assert!(found.is_empty());

    let worker = key("worker")?;
    let version = |v| verified("solver", v, &worker, &w.publisher);
    let first = PluginHost::install(&home, &w.idp, version(1)?)?;
    PluginHost::upgrade(&home, &w.idp, first.plugin_id(), version(2)?)?;
    let other = verified("other", 1, &key("other")?, &w.publisher)?;
    let stopped = PluginHost::install(&home, &w.idp, other)?;
    PluginHost::suspend(&home, &w.idp, stopped.plugin_id())?;
    drop(home);
    disk.crash();

    let home = open()?;
    // A one-record page containing a transition has no current installation.
    PluginHost::visit_installations(&home, NonZeroU8::MIN, |p| found.push(p))?;
    found.sort_by(|a, b| a.plugin_id().cmp(b.plugin_id()));
    let summary = found
        .iter()
        .map(|p| (p.plugin_id().as_str(), p.manifest().version(), p.state()))
        .collect::<Vec<_>>();
    assert_eq!(
        summary,
        [
            ("other", 1, PluginState::Suspended),
            ("solver", 2, PluginState::Active),
        ]
    );
    for plugin in found {
        let named = PluginHost::record(&home, plugin.plugin_id())?.ok_or("current")?;
        assert_eq!(
            plugin.manifest().signed_bytes()?,
            named.manifest().signed_bytes()?
        );
        assert_eq!(plugin.state(), named.state());
        assert_eq!(plugin.sequence(), named.sequence());
        assert_eq!(plugin.principal(), named.principal());
        assert_eq!(plugin.workload(), named.workload());
    }
    let old = PluginHost::audit(&home, first.plugin_id(), first.sequence())?.ok_or("old")?;
    assert_eq!(
        old.manifest().signed_bytes()?,
        first.manifest().signed_bytes()?
    );
    Ok(())
}

#[test]
fn cold_history_pins_the_publisher_version_and_single_use_suspension() -> Test {
    let w = World::new()?;
    let disk = RamDisk::new();
    let open = || {
        checked(worth_query_open::HomeBuilder::<Mart>::new(
            RamMedia::new(&disk),
            config(HOME, &w.clock),
        ))
        .open()
        .map(|x| x.0)
    };
    let home = open()?;
    let worker = key("worker")?;
    let version = |v| verified("solver", v, &worker, &w.publisher);
    let first = PluginHost::install(&home, &w.idp, version(1)?)?;
    let id = first.plugin_id();
    let root = w.publisher.verifying_key();
    PluginHost::upgrade(&home, &w.idp, id, version(2)?)?;
    drop(home);
    disk.crash();
    let home = open()?;
    for refused in [
        version(1)?,
        version(2)?,
        verified("other", 3, &worker, &w.publisher)?,
        verified("solver", 3, &worker, &key("foreign")?)?,
    ] {
        assert!(PluginHost::upgrade(&home, &w.idp, id, refused).is_err());
    }
    PluginHost::suspend(&home, &w.idp, id)?;
    drop(home);
    disk.crash();
    let home = open()?;
    let suspended = PluginHost::record(&home, id)?.ok_or("suspended")?;
    let signature = suspended.sign_recovery(&w.publisher)?;
    let recovered = PluginHost::recover(&home, &w.idp, id, root, &signature)?;
    drop(home);
    disk.crash();
    let home = open()?;
    assert_eq!(
        PluginHost::open_session(&home, id)?.principal(),
        recovered.principal()
    );
    use PluginState::{Active, Installing, Suspended};
    let states = [
        (Installing, 1),
        (Active, 1),
        (Installing, 2),
        (Active, 2),
        (Suspended, 2),
        (Installing, 2),
        (Active, 2),
    ];
    for (sequence, expected) in (1..).zip(states) {
        let event = PluginHost::audit(&home, id, sequence)?.ok_or("event")?;
        assert_eq!(event.sequence(), sequence);
        assert_eq!((event.state(), event.manifest().version()), expected);
        assert_eq!(
            event
                .manifest()
                .sections()
                .first()
                .ok_or("section")?
                .decode::<u64>()?,
            expected.1
        );
        let audited = PluginManifest::verify_pq(
            &event.manifest().signed_bytes()?,
            root,
            &[SectionSchema::of::<u64>(KEY)],
        )?;
        assert_eq!(audited.version(), expected.1);
        assert_eq!(event.changed_at(), home.clock()?);
        if sequence >= 6 {
            assert_eq!(event.recovery_signature(), signature);
        }
    }
    PluginHost::suspend(&home, &w.idp, id)?;
    assert!(PluginHost::recover(&home, &w.idp, id, root, &signature).is_err());
    assert!(PluginHost::audit(&home, id, 9)?.is_none());
    Ok(())
}

#[test]
fn interrupted_replacements_resume_only_the_committed_generation() -> Test {
    use worth_store::{FaultEffect, FaultPlan, MediaOp};
    let mut cuts = [0, 0];
    for k in 1..=100 {
        let plan = FaultPlan::crash_at(MediaOp::Sync, k, FaultEffect::CrashBefore);
        let Ok(mut w) = World::with_idp(plan) else {
            continue;
        };
        let Ok(plugin) = w.install("erp", ERP, LANE) else {
            continue;
        };
        let id = plugin.installed.plugin_id();
        let newer = verified("erp", 2, &plugin.key, &w.publisher)?;
        let replacement = PluginHost::upgrade(&w.home, &w.idp, id, newer);
        let phase = if replacement.is_err() {
            0
        } else {
            if PluginHost::suspend(&w.home, &w.idp, id).is_err() {
                continue;
            }
            let record = PluginHost::record(&w.home, id)?.ok_or("suspended")?;
            let signature = record.sign_recovery(&w.publisher)?;
            if PluginHost::recover(&w.home, &w.idp, id, w.publisher.verifying_key(), &signature)
                .is_ok()
            {
                assert!(cuts.iter().all(|count| *count > 0), "{cuts:?}");
                return Ok(());
            }
            1
        };
        *cuts.get_mut(phase).ok_or("phase")? += 1;
        let pending = PluginHost::record(&w.home, id)?.ok_or("pending")?;
        assert_eq!(pending.state(), PluginState::Installing);
        assert!(PluginHost::open_session(&w.home, id).is_err());
        w.reopen_idp(w.clock.clone())?;
        let ready = PluginHost::resume(&w.home, &w.idp, id)?;
        assert_eq!(ready.manifest().version(), 2);
        assert_eq!(ready.principal(), pending.principal());
        assert_eq!(ready.sequence(), pending.sequence() + 1);
        assert_eq!(ready.state(), PluginState::Active);
        assert!(w.token(&plugin, 2).is_err());
    }
    Err("no uninterrupted run".into())
}

#[test]
fn an_empty_manifest_still_needs_a_distinct_publisher_in_the_current_domain() -> Test {
    let worker = key("worker")?;
    let unsigned = PluginManifest::new(spec("solver", &worker, ERP, LANE))?;
    let w = World::new()?;
    let self_signed = unsigned.sign_pq(&worker)?;
    assert!(matches!(
        PluginManifest::verify_pq(&self_signed, worker.verifying_key(), &[]),
        Err(Error::ManifestRefused)
    ));
    let root = w.publisher.verifying_key();
    let mut envelope = unsigned.sign_pq(&w.publisher)?;
    let replace = |envelope: &mut [u8], domain: &[u8]| -> Test {
        let signature = w.publisher.sign_in_domain(domain, unsigned.to_bytes())?;
        let start = envelope
            .len()
            .checked_sub(signature.len())
            .ok_or("signature length")?;
        envelope
            .get_mut(start..)
            .ok_or("signature")?
            .copy_from_slice(&signature);
        Ok(())
    };
    replace(&mut envelope, b"worth.jobs.plugin_manifest.v2\0")?;
    PluginManifest::verify_pq(&envelope, root, &[])?;
    replace(&mut envelope, b"worth.jobs.plugin_manifest.v1\0")?;
    assert!(matches!(
        PluginManifest::verify_pq(&envelope, root, &[]),
        Err(Error::ManifestRefused)
    ));
    Ok(())
}
