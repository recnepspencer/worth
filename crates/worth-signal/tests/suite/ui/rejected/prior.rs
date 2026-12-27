use worth_signal::Signal;

fn main() {
    let _ = Signal::<worth_signal::SignalFamily<u64,u64>>::derive(|_, prior| Ok(1));
}
