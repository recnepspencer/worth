#![allow(dead_code)]

use std::num::NonZeroU64;
use worth_query_host::{ChargedBytes, EntityId, Error, ExecutionBudget, Reading, Session};

const UNITS: NonZeroU64 = NonZeroU64::MIN.saturating_add(999);
const BYTES: NonZeroU64 = NonZeroU64::MIN.saturating_add(4_095);

fn tally<P>(session: &Session<P>, rows: &[EntityId]) -> Result<usize, Error> {
    let job = session.compute_job("tally", ExecutionBudget::bounded(UNITS, BYTES))?;
    let (seen, _ledger) = job.run(|ctx| {
        let seen = ctx.work().map_ordered(rows, |piece, _| {
            piece.charge(1, ChargedBytes::ZERO)?;
            Ok::<_, Error>(1)
        })?;
        Ok(seen.len())
    })?;
    Ok(seen)
}

fn reading(rows: &[EntityId]) -> Reading<'_> {
    Reading::for_rows(b"tally", rows)
}

fn main() {}
