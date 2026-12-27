use worth_signal::{Signal, AsyncPolicy};

fn main() {
    let _ = Signal::<worth_signal::SignalFamily<u64,u64>>::request(AsyncPolicy::once(), |r| {
        std::thread::spawn(move || drop(r));
        Ok(1)
    });
}
