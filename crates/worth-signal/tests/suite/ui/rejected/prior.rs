use worth_signal::Signal;

fn main() {
    let _ = Signal::<u64,u64>::derive(|_, prior| Ok(1));
}
