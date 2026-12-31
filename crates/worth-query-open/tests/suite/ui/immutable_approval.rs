use worth_query_host::{Approval, ApprovalOutcome};

fn rewrite(mut receipt: Approval) {
    receipt.outcome = ApprovalOutcome::Counted;
}

fn main() {}
