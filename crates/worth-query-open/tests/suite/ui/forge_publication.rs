mod parts;
use worth_home::{Dispatch, Probe, Receipt};
use worth_query_host::Plan;

fn forge(mut receipt: Receipt, mut plan: Plan<parts::Edit>, send: &mut Dispatch<'_>, probe: &mut Probe<'_>) {
    receipt.stamp = receipt.stamp();
    plan.intent = plan.intent();
    send.pin = probe.pin();
    probe.pin = &send.pin();
    let _ = Receipt::unchanged();
    let _ = Plan::<parts::Edit>::new();
}

fn main() {}
