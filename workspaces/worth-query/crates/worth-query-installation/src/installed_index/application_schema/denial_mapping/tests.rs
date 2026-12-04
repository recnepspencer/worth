use crate::application_schema::{
    WorthQueryApplicationSchemaContractCatalogDenial,
    WorthQueryApplicationSchemaContractCatalogDenialKind as CatalogKind,
};
use crate::installed_index::WorthQueryInstalledPackageIndexDenialKind as IndexKind;

use super::map_catalog_denial_to_index_denial;

#[test]
fn real_capability_budget_refusals_keep_their_cause_through_schema_mapping() {
    use crate::application_schema::ApplicationSchemaCompilationDenial;
    for (expected_kind, denial) in
        crate::application_capability::tests::budgets::over_limit_denials()
    {
        assert_eq!(denial.kind(), expected_kind);
        let cause = *denial
            .canonical_denial()
            .expect("real canonical budget cause");
        let subject = denial.subject().to_owned();
        let mapped = super::map_compilation_denial(
            "capability-budget-schema",
            ApplicationSchemaCompilationDenial::Capability(denial),
        );
        assert_eq!(mapped.canonical_denial(), Some(&cause));
        assert_eq!(mapped.subject(), subject);
    }
}

#[test]
fn a_refused_operation_keeps_its_typed_denial_through_schema_mapping() {
    use crate::application_operation::{
        WorthQueryApplicationOperationInstallationDenial as OperationDenial,
        WorthQueryApplicationOperationInstallationDenialKind as OperationKind,
    };
    use crate::application_schema::ApplicationSchemaCompilationDenial;
    let refused = OperationDenial::new(OperationKind::MissingAuthorizationContract, "Scrap");
    let mapped = super::map_compilation_denial(
        "authorization-schema",
        ApplicationSchemaCompilationDenial::Operation(refused.clone()),
    );
    assert_eq!(mapped.subject(), "Scrap");
    assert_eq!(mapped.operation_denial(), Some(&refused));
    let source = std::error::Error::source(&mapped).expect("the operation refusal");
    assert_eq!(source.downcast_ref::<OperationDenial>(), Some(&refused));
}

#[test]
fn canonical_catalog_budget_denials_keep_their_exact_public_kind() {
    for (catalog, expected) in [
        (
            CatalogKind::CanonicalEntryBudgetExceeded,
            IndexKind::CanonicalEntryBudgetExceeded,
        ),
        (
            CatalogKind::CanonicalEncodedByteBudgetExceeded,
            IndexKind::CanonicalEncodedByteBudgetExceeded,
        ),
    ] {
        let denial = WorthQueryApplicationSchemaContractCatalogDenial::new(catalog, "budget");
        assert_eq!(map_catalog_denial_to_index_denial(denial).kind(), expected);
    }
}

#[test]
fn binding_collisions_and_meaning_changes_keep_their_distinct_causes() {
    use crate::application_query::{
        WorthQueryApplicationQueryInstallationDenial as QueryDenial,
        WorthQueryApplicationQueryInstallationDenialKind as QueryDenialKind,
    };
    use crate::application_schema::ApplicationSchemaCompilationDenial;

    for kind in [
        QueryDenialKind::BindingIdentityCollision,
        QueryDenialKind::BindingMeaningChanged,
    ] {
        let refusal = QueryDenial::new(kind, "query-binding");
        let mapped = super::map_compilation_denial(
            "query-schema",
            ApplicationSchemaCompilationDenial::Query(refusal),
        );
        let cause = mapped.query_denial().expect("the query refusal");
        assert_eq!(cause.kind(), kind);
        assert_eq!(mapped.subject(), "query-binding");
        let source = std::error::Error::source(&mapped).expect("the query source");
        assert_eq!(source.downcast_ref::<QueryDenial>(), Some(cause));
    }
}
