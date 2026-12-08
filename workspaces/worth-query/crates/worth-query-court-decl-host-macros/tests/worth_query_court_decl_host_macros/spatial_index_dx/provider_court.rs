//! An index left to its Home configuration is refused until it has a provider.
use super::decision_hits::EditItemHandler;
use super::program::SpatialRuntime;
use super::survey::Surveyor;
use super::*;
use worth_query_decl::facade::application_query::ApplicationManagedIndexBinding;
use worth_query_host::facade::primary_graph::WorthQueryPrimaryGraphInstallationDenialKind as Kind;

#[test]
fn a_runtime_without_its_configured_index_provider_is_refused_by_name() {
    let Err(denial) = SpatialRuntime::builder()
        .survey(Surveyor)
        .edit_item(EditItemHandler)
        .build()
    else {
        panic!("a runtime without an edge box provider must not build");
    };
    assert_eq!(denial.kind(), Kind::MissingManagedIndexProvider);
    assert_eq!(denial.subject(), EdgeBoxes::NAME);
}
