#[derive(Debug)]
pub enum WorthQueryPrimaryIndexCurrencyDenial {
    Execution(worth_relational::facade::transactions::RelationalExecutionDenialCause),
    Basis(worth_query_execution_foundation::facade::primary_graph::exact_basis_access::WorthQueryExactBasisSnapshotDenial),
    IndexUnavailable(&'static str),
}
