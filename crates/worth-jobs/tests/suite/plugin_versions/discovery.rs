use super::{
    config, key, verified, Mart, PluginHost, PluginManifest, PluginState, SectionSchema, Test,
    World, HOME, KEY,
};
use std::{fs, num::NonZeroU8, path::Path};
use worth_jobs::{Error, InstalledPlugin};
use worth_query_open::{DirectoryMode, IsolatedHome};

#[test]
fn isolated_discovery_keeps_the_opening_installations_while_the_writer_advances() -> Test {
    let parent = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("plugin-discovery-{}", std::process::id()));
    fs::create_dir(&parent)?;
    let result = inspect_while_writing(&parent.join("home"));
    fs::remove_dir_all(parent)?;
    result
}

fn inspect_while_writing(path: &Path) -> Test {
    let w = World::new()?;
    let created = worth_query_open::HomeBuilder::<Mart>::directory(
        path,
        DirectoryMode::CreateOnly,
        config(HOME, &w.clock),
    );
    let (writer, _) = super::checked(created).open()?;
    let open = || {
        let config = config(HOME, &w.clock);
        let home = worth_query_open::HomeBuilder::<Mart>::directory(
            path,
            DirectoryMode::ExistingOnly,
            config,
        );
        super::checked(home).open_read_only()
    };
    let worker = key("worker")?;
    let version = |v| verified("solver", v, &worker, &w.publisher);
    let first = PluginHost::install(&writer, &w.idp, version(1)?)?;
    PluginHost::upgrade(&writer, &w.idp, first.plugin_id(), version(2)?)?;
    let other = verified("other", 1, &key("other")?, &w.publisher)?;
    let stopped = PluginHost::install(&writer, &w.idp, other)?;
    PluginHost::suspend(&writer, &w.idp, stopped.plugin_id())?;
    let lookup = |id| PluginHost::record(&writer, id)?.ok_or(Error::UnknownPlugin);
    let active = lookup(first.plugin_id())?;
    let suspended = lookup(stopped.plugin_id())?;
    assert_eq!(suspended.state(), PluginState::Suspended);
    let snapshot = open()?;
    let check = |reader: &IsolatedHome<Mart>, solver: &InstalledPlugin| -> Test {
        let mut found = Vec::new();
        PluginHost::visit_isolated_installations(reader, NonZeroU8::MIN, |p| found.push(p))?;
        found.sort_by(|a, b| a.plugin_id().cmp(b.plugin_id()));
        assert_eq!(found.len(), 2);
        for (plugin, expected) in found.iter().zip([&suspended, solver]) {
            let signed = plugin.manifest().signed_bytes()?;
            assert_eq!(signed, expected.manifest().signed_bytes()?);
            PluginManifest::verify_pq(
                &signed,
                w.publisher.verifying_key(),
                &[SectionSchema::of::<u64>(KEY)],
            )?;
            assert_eq!(plugin.state(), expected.state());
            assert_eq!(plugin.sequence(), expected.sequence());
            assert_eq!(plugin.principal(), expected.principal());
            assert_eq!(plugin.workload(), expected.workload());
            assert_eq!(plugin.changed_at(), expected.changed_at());
        }
        Ok(())
    };
    check(&snapshot, &active)?;
    PluginHost::upgrade(&writer, &w.idp, first.plugin_id(), version(3)?)?;
    worth_query_ops::OpsHome::new(&writer).checkpoint()?;
    let latest = lookup(first.plugin_id())?;
    assert_eq!(latest.manifest().version(), 3);
    check(&snapshot, &active)?;
    check(&open()?, &latest)
}
