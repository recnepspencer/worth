#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_host::{Confined, PinnedSnapshot, PreviewSnapshot, Session};
use worth_query_open::ProducerReads;
use worth_query_ops::JobContext;

/// Execution counts say when rows a reader may not see were settled, so only
/// the home's operator has a door to them.
fn counts(
    session: &Session<Jobs>,
    pin: &PinnedSnapshot<Jobs>,
    preview: &PreviewSnapshot<'_, Jobs>,
    job: &JobContext<'_, Jobs>,
    memo: &Confined<'_, Jobs, Bill>,
    reads: &ProducerReads<'_, Cost>,
) {
    let _ = session.diagnostics();
    let _ = pin.diagnostics();
    let _ = preview.diagnostics();
    let _ = job.diagnostics();
    let _ = memo.diagnostics();
    let _ = reads.diagnostics();
}

fn main() {}
