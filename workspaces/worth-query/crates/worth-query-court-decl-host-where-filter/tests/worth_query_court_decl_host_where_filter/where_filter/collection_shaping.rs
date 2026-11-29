use super::*;
use worth_query_host::facade::application_entry::WorthQueryApplicationRequestExt;
use worth_query_testkit_document_retention::facade::document_retention_model::operator_identity::{
    authenticate_operator, request_scope,
};

#[test]
fn summary_rollup_and_derived_values_use_disclosed_query_order() {
    let host = install(&board());
    let scope = request_scope();
    let principal = authenticate_operator(host.installed_schema(), &scope);
    let request = host.runtime().request(&principal, &scope);
    let query = || request.query(ByStatus {
        project: 1,
        status: "open".to_owned(),
        min_rank: 2,
    });

    let summary = query().query_summary(0, |total, row| *total += row.rank).unwrap();
    assert_eq!(summary, 25);

    let grouped = query().query_rollup(0, |row| row.rank, |total, row| *total += row.key).unwrap();
    assert_eq!(grouped.elements(), [(2, 4), (5, 1), (9, 7)]);

    let derived = query().query_derived(|row| row.key * 10).unwrap();
    assert_eq!(derived.elements(), [20, 50, 10, 40]);
}
