use worth_signal::{Signal, AsyncPolicy};

fn main() {
    let _ = Signal::<u64,u64>::request(AsyncPolicy::once(), |r| {
        std::thread::spawn(move || drop(r));
        Ok(1)
    });
}
