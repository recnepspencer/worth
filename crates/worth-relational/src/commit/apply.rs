//! Applying one root delta to a root: staged against the branch state it
//! moves, then spliced at its log position. Publication stages and splices
//! through the same two steps, so what is published live is exactly what a
//! reopen rebuilds.

use worth_id::Stamp;

use super::record::RootDelta;
use super::root::DbRoot;
use super::splice::splice;
use super::stage::stage;
use crate::git::Snapshot;
use crate::rows::{LoggedWrite, RowChange, RowSpace};
use crate::schema::Schema;
use crate::Error;

/// Where a delta sits in the WAL: home rows it writes take its stamp, and
/// effects it enqueues take ids from its LSN.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LogPosition {
    pub(crate) lsn: u64,
    pub(crate) stamp: Stamp,
}

/// The changes `writes` make to `rows`, each with the version it replaces.
pub(crate) fn changes_of(rows: &RowSpace, writes: &[LoggedWrite]) -> Result<Vec<RowChange>, Error> {
    writes
        .iter()
        .map(|write| {
            Ok(RowChange {
                key: write.key,
                before: rows.get(&write.key)?,
                after: write.after.clone(),
                phase: write.phase,
            })
        })
        .collect()
}

/// `root` after `delta` at `at`: recovery replays each WAL record so.
pub(crate) fn apply(
    root: &DbRoot,
    schema: &Schema,
    delta: &RootDelta,
    at: LogPosition,
    sealed: Option<Snapshot>,
) -> Result<DbRoot, Error> {
    let mut staged = stage(root, schema, delta, sealed)?;
    let mut next = root.clone();
    splice(&mut next, &mut staged, at)?;
    Ok(next)
}

/// The branch rows whose fields differ between two heads, found by
/// diffing their row trees: a row restamped with its fields unchanged is
/// no change.
pub(super) fn diff_rows(before: &RowSpace, after: &RowSpace) -> Result<Vec<RowChange>, Error> {
    Ok(before
        .diff(after)?
        .0
        .into_iter()
        .filter(|row| {
            row.before.as_ref().map(|row| row.cell()) != row.after.as_ref().map(|row| row.cell())
        })
        .map(|row| RowChange {
            key: row.key,
            after: row.after.map(|row| row.cell().clone()),
            before: row.before,
            phase: crate::rows::AUTHORED,
        })
        .collect())
}
