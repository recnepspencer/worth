//! Access an archive withdraws after a recovery point. Rebuilding a point
//! brings back its principals, memberships, grants and unspent nonces, so a
//! child restored there would honour access the home has since revoked.

use std::collections::BTreeMap;

use worth_id::{BranchId, SystemTable};
use worth_relational::{
    Cell, DbRoot, Error, GrantRow, LoggedWrite, PrincipalRow, RootDelta, RowChange, RowKey, Scope,
    SystemCluster,
};
use worth_store::{RecoveryPoint, VerifiedChain};

use super::blob_gc::Reachability;

/// Access in force at a recovery point that the archive's later records
/// withdraw, counted as it stands where the archive ends: a principal
/// suspended and then reactivated lost nothing. A lone checkpoint holds no
/// later records, so its zeros say nothing of what came after it.
// v2-guard: plain-data
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LaterRevocations {
    /// The last log position compared: where the archive ends.
    pub through: u64,
    /// Principals active at the point and suspended since.
    pub principals: u64,
    /// Memberships ended since. Where a denial stood at the point, also
    /// those begun since, because the denial may reach a member by them.
    pub memberships: u64,
    /// Allows deleted or rewritten since, and denials added or rewritten.
    pub grants: u64,
    /// Step-up proofs and action approvals spent since, which the point
    /// would accept again.
    pub spent_nonces: u64,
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
    /// authority row reaches in the rest of `chain`. Also answers the rows
    /// that write the withdrawals over `root`.
    pub(super) fn after(
        root: &DbRoot,
        chain: &VerifiedChain,
        point: RecoveryPoint,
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
                last.insert(write.key, write);
            }
        }
        let denied = denies(root)?;
        let mut changes = Vec::new();
        for (key, write) in last {
            let before = root.home_rows.get(&key)?;
            let was = before.as_ref().map(|row| row.cell());
            let is = write.after.as_ref();
            let of = |cluster: SystemCluster| key.cluster() == cluster.id();
            let (count, withdrawn) = if of(SystemCluster::Principals) {
                (&mut found.principals, active(was)? && !active(is)?)
            } else if of(SystemCluster::Memberships) {
                let ended = was.is_some() && is.is_none();
                let begun = was.is_none() && is.is_some();
                (&mut found.memberships, ended || (begun && denied))
            } else if of(SystemCluster::HomeGrants) {
                let narrows = allows(was)? == Some(true) || allows(is)? == Some(false);
                let changed = was != is && reachable(root, &key);
                (&mut found.grants, changed && narrows)
            } else if of(SystemCluster::SpentNonces) {
                (&mut found.spent_nonces, was.is_none() && is.is_some())
            } else {
                continue;
            };
            if withdrawn {
                *count += 1;
                changes.push(RowChange {
                    key,
                    before,
                    after: write.after,
                    phase: write.phase,
                });
            }
        }
        Ok((found, changes))
    }
}

fn home_writes(delta: RootDelta) -> Vec<LoggedWrite> {
    match delta {
        RootDelta::Commit(commit, _) => commit.home,
        RootDelta::Move { home, .. }
        | RootDelta::Fork { home, .. }
        | RootDelta::Delete { home, .. }
        | RootDelta::Home { writes: home, .. } => home,
        RootDelta::Incarnation { .. } => Vec::new(),
    }
}

/// Whether the grant at `key` could apply in `root`: one on a branch made
/// after the point reaches nothing there.
fn reachable(root: &DbRoot, key: &RowKey) -> bool {
    let target = key.entity();
    target.table() != SystemTable::BranchTargets.table()
        || root.branches.contains_key(&BranchId::new(target.slot()))
}

fn active(row: Option<&Cell>) -> Result<bool, Error> {
    row.map_or(Ok(false), |cell| Ok(PrincipalRow::decode(cell)?.active))
}

fn allows(row: Option<&Cell>) -> Result<Option<bool>, Error> {
    row.map(|cell| Ok(GrantRow::decode(cell)?.allow))
        .transpose()
}

/// Whether any grant `root` holds denies anyone anything.
fn denies(root: &DbRoot) -> Result<bool, Error> {
    let mut denied = false;
    let range = RowKey::cluster_range(Scope::Home, SystemCluster::HomeGrants.id());
    root.home_rows.scan_while(&range, |_, row| {
        denied |= allows(Some(row.cell()))? == Some(false);
        Ok(!denied)
    })?;
    root.home_rows.inspect_grants(|grant| {
        denied |= !grant.allow;
        Ok(())
    })?;
    Ok(denied)
}
