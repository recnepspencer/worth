//! The schema catalog names each managed index with its record, provider and
//! probe type, sorted by name, and marks the refined one.
use worth_query_host::facade::admission::authenticated_principal::WorthQueryAdmissionClock;

use super::program::open;

#[test]
fn the_schema_catalog_names_each_managed_index_with_its_probe_type() {
    let mut path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("index-catalog");
    path.set_extension(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&path);
    let clock = WorthQueryAdmissionClock::system();
    let home = open(&path, &clock);
    let indexes = home.diagnostics().schema_catalog().managed_indexes;
    let names: Vec<_> = indexes.iter().map(|index| index.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "{indexes:#?}");
    assert_eq!(indexes.len(), 3, "{indexes:#?}");
    for index in &indexes {
        assert_eq!(index.entity, "Task", "{index:#?}");
        assert!(!index.provider.is_empty(), "{index:#?}");
    }
    let refined: Vec<_> = indexes
        .iter()
        .filter(|index| index.has_refinement)
        .collect();
    assert_eq!(refined.len(), 1, "{indexes:#?}");
    assert_eq!(refined[0].provider, "sparse.dx.exact_title");
    let probes: Vec<_> = indexes
        .iter()
        .map(|index| index.probe_type.as_str())
        .collect();
    assert_eq!(
        probes,
        [
            "sparse.dx.focus_window.v1",
            "worth.rust.string",
            "worth.rust.string"
        ],
        "{indexes:#?}"
    );
}
