use worth_query_host::{Committed, Dispatch};

fn consume(receipt: &Committed, send: &Dispatch<'_>) {
    let _ = receipt.stamp();
    let _ = send.attempt();
}

fn main() {
    let _ = consume;
}
