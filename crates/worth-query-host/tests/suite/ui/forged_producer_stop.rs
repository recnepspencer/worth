use worth_query_host::{ProducerDefect, ProducerStop};

/// Only a read, or work that stopped, hands out a stop.
fn forged(held: ProducerStop) {
    let _ = ProducerStop(held.0);
    let _ = ProducerStop::from(ProducerDefect::MissingRow);
}

fn main() {}
