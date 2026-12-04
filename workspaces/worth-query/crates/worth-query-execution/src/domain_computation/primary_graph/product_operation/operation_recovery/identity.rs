//! Exact occurrence matching before admission to a recovery step.

pub(in crate::domain_computation::primary_graph::product_operation) fn retry_identity_matches<
    I: Eq,
>(
    held: &I,
    current: &I,
) -> bool {
    held == current
}
