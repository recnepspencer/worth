use worth_query_host::Committed;
use worth_relational::{Dispatch, Home, Probe, Receipt};

fn forge(home: &Home, mut receipt: Receipt, mut action: Committed, send: &mut Dispatch<'_>, probe: &mut Probe<'_>) {
    receipt.stamp = action.stamp();
    action.receipt = receipt.clone();
    send.pin = probe.pin();
    probe.pin = &send.pin();
    let _ = Receipt::unchanged();
    let _ = Committed::new(receipt, home.epoch(), action.branch(), 1);
}

fn main() {}
