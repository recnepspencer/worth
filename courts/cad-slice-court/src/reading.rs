//! The tier-two mass reading: a body's settled volume times a fixed
//! density, read through the point query and memoized per body over one
//! pinned snapshot, counting every time the platform asks for it afresh.

use std::sync::atomic::{AtomicU64, Ordering};

use worth_query_decl::WorthProducer;
use worth_query_host::{Error, MemoTag, PinnedSnapshot, ReadAccess};

use crate::model::{Body, BodyByKey};

/// Mass per unit of volume.
pub const DENSITY: u64 = 7;

/// Body `key`'s mass as `snapshot` discloses it, computed directly. A
/// body the snapshot does not disclose, or whose volume it withholds,
/// refuses as a withheld volume.
fn mass<P>(snapshot: &PinnedSnapshot<P>, key: u32) -> Result<u64, Error> {
    let page = snapshot.query(BodyByKey { key })?;
    let volume = match page.rows() {
        [row] => row.value(Body::VOLUME)?,
        _ => None,
    };
    let volume = volume.ok_or(Error::Withheld { field: "volume" })?;
    Ok(volume.unsigned_abs() * DENSITY)
}

/// Body `key`'s mass through producer `W`'s memo on `snapshot`; `runs`
/// counts each time the memo asked for the reading afresh.
pub fn memoized_mass<W, P>(
    snapshot: &PinnedSnapshot<P>,
    key: u32,
    runs: &AtomicU64,
) -> Result<(u64, MemoTag), Error>
where
    W: WorthProducer<Output = u64>,
{
    snapshot.memoized::<W>((&key.to_le_bytes(), 0), |pinned| {
        runs.fetch_add(1, Ordering::SeqCst);
        mass(pinned, key)
    })
}
