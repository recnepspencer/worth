//! The schema catalog names a relation's declared graph laws and the deletion
//! policy it holds when it declares none.
use worth_query_host::facade::diagnostics::{
    EdgeUniquenessSummary, GraphLawSummary as Law, RelationDeletionPolicySummary as Deletion,
};

use super::Shop;

#[test]
fn the_schema_catalog_names_an_acyclic_unique_relation_and_its_deletion_policy() {
    let shop = Shop::open(2, &[(2, 1)], &[]);
    let catalog = shop.home.diagnostics().schema_catalog();
    let depends = catalog
        .relations
        .iter()
        .find(|relation| relation.name == "DependsOn")
        .unwrap_or_else(|| panic!("the relation is catalogued: {catalog:#?}"));
    assert_eq!(
        (depends.from_entity.as_str(), depends.to_entity.as_str()),
        ("Part", "Part")
    );
    for law in [
        Law::Acyclic,
        Law::NoSelfEdges,
        Law::Unique(EdgeUniquenessSummary::DirectedSemanticEdge),
    ] {
        assert!(depends.graph_laws.contains(&law), "{law:?}: {depends:#?}");
    }
    assert_eq!(
        depends.deletion,
        Deletion::RetainDanglingForAudit,
        "{depends:#?}"
    );
}
