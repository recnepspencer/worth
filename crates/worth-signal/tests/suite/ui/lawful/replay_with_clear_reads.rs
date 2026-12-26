use worth_exec::Work;
use worth_signal::{Error, Graph, NodeId, SettledRead};

fn adopt(
    graph: &mut Graph<u64, i64>,
    node: NodeId,
    saved: &[SettledRead<u64>],
    work: &Work,
) -> Result<(), Error> {
    let clock = graph.clock();
    let Some(clear) = graph.clear_reads(saved, []) else {
        return Ok(());
    };
    graph.settle_wave(&[node], work, |_, reads| {
        Ok((i64::from(reads.replay_exact(clock, &clear)), ()))
    })?;
    Ok(())
}

fn main() {
    let _ = adopt;
}
