use worth_signal::{Signal, AsyncPolicy};

fn main() {
    let _ = Signal::<u64,u64>::request(AsyncPolicy::once(), |_| async { Ok(1) });
}
