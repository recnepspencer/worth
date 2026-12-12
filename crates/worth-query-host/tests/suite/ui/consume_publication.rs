use worth_query_host::Committed;
use worth_relational::{Dispatch, Home, Probe, Receipt};

fn consume(home: &Home, receipt: &Receipt, action: &Committed, send: &Dispatch<'_>, probe: &Probe<'_>) {
    let _ = (home.epoch(), home.media_counters(), home.blobs());
    let _ = (receipt.stamp(), action.stamp(), send.pin(), probe.pin());
}

fn main() {}
