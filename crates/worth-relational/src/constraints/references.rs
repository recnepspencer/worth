//! Cross-branch invariants: a global record may not go while branch heads
//! still reference it.

use worth_id::EntityId;

use super::graph::{in_range, RECORD_REFERENCE};
use crate::rows::RowSpace;
use crate::Error;

/// How many of `heads` hold a reference to `record`.
fn referencing_heads<'a>(
    heads: impl IntoIterator<Item = &'a RowSpace>,
    record: EntityId,
) -> Result<usize, Error> {
    let range = in_range(record, RECORD_REFERENCE);
    let mut referencing = 0;
    for rows in heads {
        if rows.range_stamp(&range)?.count > 0 {
            referencing += 1;
        }
    }
    Ok(referencing)
}

pub(crate) fn check_unreferenced<'a>(
    heads: impl IntoIterator<Item = &'a RowSpace>,
    record: EntityId,
) -> Result<(), Error> {
    match referencing_heads(heads, record)? {
        0 => Ok(()),
        branches => Err(Error::StillReferencedByBranches { record, branches }),
    }
}
