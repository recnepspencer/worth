//! Plugins install only from a manifest their publisher signed, and a
//! manifest asks no more than its admission allows: a staged plugin may
//! not commit on `MAIN`.
use worth_jobs::{GrantSpec, PluginHost, PluginManifest, PluginState};
use worth_query_decl::{Ability, Rights};
use worth_query_host::{GrantTarget, MAIN};
use worth_workshop::{erp_pricing_manifest, erp_sync_manifest};

use super::desk_world::{key, Test, World};

#[test]
fn a_manifest_installs_only_as_its_publisher_signed_it() -> Test {
    let w = World::open()?;
    let plugin = key("plugin")?;
    let spec = erp_sync_manifest("erp-sync-2", plugin.verifying_key());
    let forged = PluginManifest::new(spec)?.sign_pq(&key("impostor")?)?;
    assert!(PluginManifest::verify_pq(&forged, w.publisher.verifying_key(), &[]).is_err());
    let installed = PluginHost::record(w.desk.home(), w.sync.installed.plugin_id())?;
    assert_eq!(installed.map(|p| p.state()), Some(PluginState::Active));
    Ok(())
}

#[test]
fn a_staged_plugin_asking_to_commit_on_main_is_refused() -> Test {
    let w = World::open()?;
    let plugin = key("plugin")?;
    let mut greedy = erp_pricing_manifest("erp-greedy", plugin.verifying_key());
    greedy.grants.push(GrantSpec {
        rights: Rights::of(&[Ability::Enter, Ability::Commit]),
        target: GrantTarget::Branch(MAIN),
    });
    let installed = PluginManifest::new(greedy)
        .and_then(|m| m.sign_pq(&w.publisher))
        .and_then(|signed| PluginManifest::verify_pq(&signed, w.publisher.verifying_key(), &[]))
        .map_err(worth_workshop::Error::from)
        .and_then(|manifest| w.desk.install(manifest));
    assert!(installed.is_err(), "{:?}", installed.map(|p| p.state()));
    Ok(())
}
