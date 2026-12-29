use worth_query_host::{MeterReading, WorkLedger};

fn main() {
    let _ = MeterReading {spent: WorkLedger::default(), asked: WorkLedger::default()};
}
