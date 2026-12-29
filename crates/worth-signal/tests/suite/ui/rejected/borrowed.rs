use worth_signal::{Signal, AsyncPolicy};

/// A driver may outlive the request: whatever it takes must own itself.
fn driver<T: 'static>(_: T) {}

fn main() {
    let _ = Signal::<worth_signal::SignalFamily<u64,u64>>::request(AsyncPolicy::once(), |r| {
        driver(r);
        Ok(1)
    });
}
