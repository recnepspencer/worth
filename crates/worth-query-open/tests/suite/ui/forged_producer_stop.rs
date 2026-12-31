use worth_query_open::ProducerStop;
use worth_relational::ProducerDefect;

/// Only a read, or work that stopped, hands out a stop.
fn forged(held: ProducerStop) {
    let _ = ProducerStop(held.0);
    let _ = ProducerStop::from(ProducerDefect::MissingRow);
}

fn main() {}
