//! A graph without a region law has no region to read. The lawful twin is
//! `ui/lawful/region_under_a_law.rs`.

use worth_signal::{Graph, Signal, SourceId};

fn declare(graph: &mut Graph<u64, i64>, source: SourceId) {
    let reader = Signal::derive(move |reads| {
        reads.region(source, (1_u64, 0_i64, 10_i64))?;
        Ok(0)
    });
    let _ = graph.add(reader);
}

fn main() {
    let _ = declare;
}
