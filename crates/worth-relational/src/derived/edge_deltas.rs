//! Translates derived head replacements into [`worth_signal::EdgeDelta`]s
//! for [`super::edge_store::PagedEdgeStore`].
use worth_signal::EdgeDelta;

use super::delta::{Entry, Replacement};
use super::recorded::Read;
use super::target::Target;
use crate::regions::{RowRegion, RowRegions};
use crate::rows::RowKey;
use crate::Error;

pub(super) fn deltas_for_replacements(
    changes: &[Replacement],
    forward: bool,
) -> Result<Vec<EdgeDelta<RowKey, Target, RowRegions>>, Error> {
    let mut deltas = Vec::new();
    // Release old owners and regions before inserting replacements (rank swaps).
    for insert in [false, true] {
        for (target, (before, after)) in changes {
            let (old, new) = if insert == forward {
                (before, after)
            } else {
                (after, before)
            };
            let Some((key, settled)) = new else { continue };
            if old.as_ref().is_none_or(|o| o.0 != *key) {
                deltas.push(if insert {
                    EdgeDelta::PutProducer {
                        key: *key,
                        producer: *target,
                    }
                } else {
                    EdgeDelta::RemoveProducer { key: *key }
                });
            }
            for (i, read) in settled.reads.iter().enumerate() {
                if let Read::Region { region } = read
                    && old.as_ref().and_then(|o| o.1.reads.get(i)) != Some(read)
                {
                    let ordinal = worth_id::usize_to_u64(i);
                    let region = RowRegion::clone(region);
                    deltas.push(if insert {
                        EdgeDelta::PutRegion {
                            reader: *target,
                            ordinal,
                            region,
                        }
                    } else {
                        EdgeDelta::RemoveRegion {
                            reader: *target,
                            ordinal,
                            region,
                        }
                    });
                }
            }
        }
    }
    let (mut prior, mut next) = (Vec::new(), Vec::new());
    for (target, (before, after)) in changes {
        let (old, new) = if forward {
            (before, after)
        } else {
            (after, before)
        };
        intervals(old, &mut prior)?;
        intervals(new, &mut next)?;
        for &(low, high) in &prior {
            if next.binary_search_by_key(&low, |pair| pair.0).is_err() {
                deltas.push(EdgeDelta::RemoveRange {
                    reader: *target,
                    low: *low,
                    high: *high,
                });
            }
        }
        for &(low, high) in &next {
            if prior.binary_search(&(low, high)).is_err() {
                deltas.push(EdgeDelta::PutRange {
                    reader: *target,
                    low: *low,
                    high: *high,
                });
            }
        }
    }
    Ok(deltas)
}

fn intervals<'a>(
    entry: &'a Option<Entry>,
    bounds: &mut Vec<(&'a RowKey, &'a RowKey)>,
) -> Result<(), Error> {
    bounds.clear();
    let Some((_, settled)) = entry else {
        return Ok(());
    };
    bounds.extend(settled.reads.iter().filter_map(|read| match read {
        Read::Row { key, .. } | Read::Output { row: key, .. } => Some((key, key)),
        Read::Range(scan) => Some((&scan.keys.low, &scan.keys.high)),
        Read::Region { .. } => None,
    }));
    if bounds.iter().any(|(low, high)| low > high) {
        return Err(worth_ptree::Error::InvertedInterval.into());
    }
    bounds.sort_unstable();
    bounds.dedup_by(|later, earlier| {
        if earlier.0 != later.0 {
            return false;
        }
        earlier.1 = later.1;
        true
    });
    Ok(())
}
