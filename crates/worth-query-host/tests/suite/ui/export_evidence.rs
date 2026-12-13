use worth_store::{CoveredRange, ExportCursor, ReplicaPoint, Store};

fn bypass(store: &Store, range: CoveredRange<'_>, mut cursor: ExportCursor, peer: ReplicaPoint) {
    store.durable_lsn();
    store.read_durable_range(0, 1);
    let _ = range.store;
    let _ = range.through;
    cursor.acknowledged = Some(peer);
    cursor.offered = Some(peer);
    let _ = cursor.open;
    let _ = cursor.binding;
}

fn main() {}
