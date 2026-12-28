//! Access an archive withdraws after a recovery point. Rebuilding a point
//! brings back its principals, memberships, grants and unspent nonces, so a
//! child restored there would honour access the home has since revoked.
//!
//! Every row answered here only ever takes access away from the point, and
//! leaves none the archive's end lacks. A withdrawal that no row over the
//! point can make on those terms is counted as inapplicable instead.

use std::collections::BTreeMap;

use worth_authz::{Grant, GrantEffect, RebacPolicy};
use worth_id::{BranchId, SystemTable};
use worth_relational::{
    grant_at, grant_cell, DbRoot, Error, LoggedWrite, PrincipalRow, RootDelta, RowChange, RowKey,
    StoredCell, SystemCluster,
};
use worth_store::{RecoveryPoint, VerifiedChain};

use super::blob_gc::Reachability;

mod memberships;

use memberships::Subjects;

/// Access in force at a recovery point that the archive's later records
/// withdraw, counted as it stands where the archive ends: a principal
/// suspended and then reactivated lost nothing. A lone checkpoint holds no
/// later records, so its zeros say nothing of what came after it.
///
/// Relations and fields the schema's rules read are data, restored as they
/// stood at the point. Access lost only because such data changed later is
/// not counted.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LaterRevocations {
    /// The last log position compared: where the archive ends.
    pub through: u64,
    /// Principals active at the point and suspended since.
    pub principals: u64,
    /// Memberships ended since that carried an allow at the point, and
    /// memberships begun since that carry a denial. Where a rule of the
    /// schema allows or withholds by relation, every membership ended or
    /// begun may carry that.
    pub memberships: u64,
    /// Allows deleted or narrowed since, and denials added or widened. Any
    /// change to a delegated allow counts, because what it opened depends
    /// on the whole chain above it.
    pub grants: u64,
    /// Step-up proofs, action approvals and program nonces spent since,
    /// which the point would accept again.
    pub spent_nonces: u64,
    /// Of all those, the ones [`LaterAuthority::Apply`] cannot make without
    /// opening access the point or the archive's end withholds: it
    /// publishes nothing while there is any.
    ///
    /// [`LaterAuthority::Apply`]: crate::LaterAuthority::Apply
    pub inapplicable: u64,
}

/// What a later write to an authority row means for the point.
enum Change {
    /// It withdraws nothing the point holds.
    Keeps,
    /// The row that withdraws it, or `None` to delete the one there.
    Withdraws(Option<StoredCell>),
    /// It withdraws access that no row over the point can.
    Inapplicable,
}

impl LaterRevocations {
    /// Whether the archive withdraws nothing after the point.
    pub fn is_empty(&self) -> bool {
        let counts = [
            self.principals,
            self.memberships,
            self.grants,
            self.spent_nonces,
        ];
        counts == [0; 4]
    }

    /// Compares `root`, rebuilt at `point`, with the last state each
    /// authority row reaches in the rest of `chain`, under `policy`. Also
    /// answers the rows that write the applicable withdrawals over `root`.
    pub(super) fn after(
        root: &DbRoot,
        chain: &VerifiedChain,
        point: RecoveryPoint,
        policy: &RebacPolicy,
    ) -> Result<(Self, Vec<RowChange>), Error> {
        let mut found = Self {
            through: point.lsn(),
            ..Self::default()
        };
        let mut last = BTreeMap::new();
        for record in chain.records() {
            let lsn = record.lsn().get();
            if lsn <= point.lsn() {
                continue;
            }
            found.through = lsn;
            for write in home_writes(Reachability::logged(record.payload())?.delta) {
                if reachable(root, &write.key) {
                    last.insert(write.key, write);
                }
            }
        }
        let subjects = Subjects::of(root, &last, policy)?;
        let mut changes = Vec::new();
        for (key, write) in last {
            let before = root.home_rows.get(&key)?;
            let was = before.as_ref().map(|row| row.cell());
            let is = write.after.as_ref();
            let of = |cluster: SystemCluster| key.cluster() == cluster.id();
            let (count, change) = if of(SystemCluster::Principals) {
                let suspended = active(was)? && !active(is)?;
                (&mut found.principals, written(suspended, is))
            } else if of(SystemCluster::Memberships) {
                let moved = (was.is_some(), is.is_some());
                let change = subjects.change(key.item(), moved, is);
                (&mut found.memberships, change)
            } else if of(SystemCluster::HomeGrants) {
                (&mut found.grants, grant_change(key, was, is)?)
            } else if of(SystemCluster::SpentNonces) {
                let spent = was.is_none() && is.is_some();
                (&mut found.spent_nonces, written(spent, is))
            } else {
                continue;
            };
            let after = match change {
                Change::Keeps => continue,
                Change::Withdraws(after) => after,
                Change::Inapplicable => {
                    *count += 1;
                    found.inapplicable += 1;
                    continue;
                }
            };
            *count += 1;
            changes.push(RowChange {
                key,
                before,
                after,
                phase: write.phase,
            });
        }
        Ok((found, changes))
    }
}

fn home_writes(delta: RootDelta) -> Vec<LoggedWrite> {
    let RootDelta::Transaction {
        ops, mut writes, ..
    } = delta
    else {
        return Vec::new();
    };
    // Match the order applied by stage. The last write to a key is the
    // one the later-revocation scan must retain.
    if let Some(worth_relational::RefOp::PublishCommit(commit)) = ops.into_iter().next() {
        let mut rows = commit.home.clone();
        rows.append(&mut writes);
        return rows;
    }
    writes
}

/// Whether the row at `key` could apply in `root`: a grant on a branch made
/// after the point reaches nothing there.
fn reachable(root: &DbRoot, key: &RowKey) -> bool {
    let target = key.entity();
    key.cluster() != SystemCluster::HomeGrants.id()
        || target.table() != SystemTable::BranchTargets.table()
        || root.branches.contains_key(&BranchId::new(target.slot()))
}

fn written(withdrawn: bool, is: Option<&StoredCell>) -> Change {
    match withdrawn {
        true => Change::Withdraws(is.cloned()),
        false => Change::Keeps,
    }
}

fn active(row: Option<&StoredCell>) -> Result<bool, Error> {
    row.map_or(Ok(false), |cell| Ok(PrincipalRow::decode(cell)?.active()))
}

/// What rewriting the grant at `key` from `was` to `is` withdraws. An allow
/// narrows to what both versions open and a denial widens to what either
/// withholds, so neither version's limits are lifted.
fn grant_change(
    key: RowKey,
    was: Option<&StoredCell>,
    is: Option<&StoredCell>,
) -> Result<Change, Error> {
    if was == is {
        return Ok(Change::Keeps);
    }
    let grant = |row: Option<&StoredCell>| row.map(|cell| grant_at(key, cell)).transpose();
    let (was, is) = (grant(was)?, grant(is)?);
    let allow = |grant: &Grant| grant.effect() == GrantEffect::Allow;
    let row = |grant: Grant| Change::Withdraws(Some(grant_cell(&grant)));
    Ok(match (was, is) {
        (Some(was), Some(is)) if allow(&was) && allow(&is) => {
            // Narrowing a delegated allow can mend a chain that was broken
            // at the point, and one left alone may have broken since.
            let delegated = was.is_delegated() || is.is_delegated();
            match was.allowed_by_both(&is).filter(|_| !delegated) {
                Some(both) if both == was => Change::Keeps,
                Some(both) => row(both),
                None => Change::Withdraws(None),
            }
        }
        (Some(was), Some(is)) if !allow(&was) && !allow(&is) => match was.denied_by_either(&is) {
            Some(either) if either == was => Change::Keeps,
            Some(either) => row(either),
            None => Change::Inapplicable,
        },
        (Some(_) | None, Some(is)) if !allow(&is) => row(is),
        (Some(was), None) if allow(&was) => Change::Withdraws(None),
        // The point keeps a denial lifted since, and gains no new allow.
        (Some(_) | None, Some(_) | None) => Change::Keeps,
    })
}
