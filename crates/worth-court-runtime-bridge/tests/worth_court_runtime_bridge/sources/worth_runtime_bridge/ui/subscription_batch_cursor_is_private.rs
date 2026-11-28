use worth_runtime_bridge::facade::BridgeLiveDeliveryBatch;

fn copy_cursor(batch: BridgeLiveDeliveryBatch) -> BridgeLiveDeliveryBatch {
    BridgeLiveDeliveryBatch { ..batch }
}

fn main() {
    let _ = copy_cursor;
}
