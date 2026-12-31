use worth_query_host::{Loan, MeterReading, Work};

fn escape(work: &Work, reading: MeterReading) -> &Loan<'_> {
    work.lend(|loan| (reading, loan)).unwrap()
}
fn main() {}
