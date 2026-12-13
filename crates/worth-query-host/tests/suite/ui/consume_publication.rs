use worth_home::{Dispatch, Home, Probe, Receipt};
use worth_query_host::Committed;

fn consume(home: &Home, receipt: &Receipt, action: &Committed, send: &Dispatch<'_>, probe: &Probe<'_>) {
    let _ = (home.epoch(), home.media_counters(), home.blobs());
    let _ = (receipt.stamp(), action.stamp(), send.pin(), probe.pin());
}

fn main() {}
