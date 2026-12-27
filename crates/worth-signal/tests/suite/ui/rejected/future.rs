use worth_signal::{Signal, AsyncPolicy};

fn main() {
    let _ = Signal::<worth_signal::SignalFamily<u64,u64>>::request(AsyncPolicy::once(), |_| async { Ok(1) });
}
