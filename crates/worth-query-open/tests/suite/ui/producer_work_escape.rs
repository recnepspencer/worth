#[path = "../compile_fences/declared.rs"]
mod declared;
use declared::*;
use worth_query_host::Work;
use worth_query_open::{ProducerReads, ProducerStop};

/// The work a producer is lent ends with the closure it was lent to.
fn returned(reads: &mut ProducerReads<'_, Cost>) -> Result<(), ProducerStop> {
    let _work = reads.with_work(|_, work| Ok(work))?;
    Ok(())
}

fn kept(reads: &mut ProducerReads<'_, Cost>) -> Result<(), ProducerStop> {
    let mut kept: Option<&Work> = None;
    reads.with_work(|_, work| {
        kept = Some(work);
        Ok(())
    })
}

fn main() {}
