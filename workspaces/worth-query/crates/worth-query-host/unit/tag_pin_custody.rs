use super::{settle_tag_pin, BranchDenial, RuntimeWorldReferenceDenial};

#[test]
fn an_indeterminate_seal_leaves_the_pin_for_reconciliation() {
    use RuntimeWorldReferenceDenial::{Busy, PendingRequest, ReopenRequired};
    for (denial, should_expire) in [
        (ReopenRequired, false),
        (
            PendingRequest(worth_execution::ExecutionStop::Stopped(
                worth_execution::MapKernelStop::Cancelled,
            )),
            false,
        ),
        (Busy, true),
    ] {
        let mut expired = false;
        let result = settle_tag_pin(Err(BranchDenial::Reference(denial)), || expired = true);
        assert!(result.is_err());
        assert_eq!(expired, should_expire);
    }
}
