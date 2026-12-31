use worth_query_host::Work;
use worth_query_ops::{Loan, MeterReading};

fn escape(work: &Work, reading: MeterReading) -> &Loan<'_> {
    work.lend(|loan| (reading, loan)).unwrap()
}
fn main() {}
