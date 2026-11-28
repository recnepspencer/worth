use worth_runtime_bridge::facade::RuntimeBridge;

fn main() {
    let _ = RuntimeBridge::seal_subscription_certification_bundle;
    let _ = RuntimeBridge::seal_subscription_temporal_async_certification_closeout;
    let _ = RuntimeBridge::seal_temporal_async_certification_bundle;
}
