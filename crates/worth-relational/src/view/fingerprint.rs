//! A view's disclosure as one opaque digest: everything that decides what
//! its audience may see (S8) — the home, the branch, the commit it selects
//! and the head whose rights fence it, the principal, the content of every
//! authorization row the view reads, and which grants have started and
//! which have lapsed at the view's instant. Equal fingerprints mean equal
//! disclosure, so an output produced under one may be served under the
//! other.
//!
//! The authorization rows are home rows, which are never rewound, so their
//! range count and newest stamp name their content within this home's
//! history: an insertion or rewrite raises the newest stamp for good, and
//! a deletion that is not covered by one lowers the count. Over fixed rows
//! the grants started (and lapsed) by an instant only grow with it, so
//! their counts name those sets.

use std::ops::RangeInclusive;

use sha2::{Digest, Sha256};
use worth_value::Timestamp;

use super::ReadView;
use crate::rows::{DisclosureInput, GrantRow, RowKey, Scope, SystemCluster};
use crate::Error;

/// The 32-byte digest of what a view discloses.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct DisclosureFingerprint([u8; 32]);

impl DisclosureFingerprint {
    pub fn bytes(self) -> [u8; 32] {
        self.0
    }
}

/// Every row an authorization decision reads: the clusters whose spec
/// says they decide disclosure, in id order, with each run of adjacent
/// clusters in one scope folded into one range (so one range stamp names
/// the whole run).
fn authority_ranges() -> Vec<RangeInclusive<RowKey>> {
    let mut ranges: Vec<RangeInclusive<RowKey>> = Vec::new();
    for cluster in SystemCluster::ALL.iter().copied() {
        let spec = cluster.spec();
        match spec.disclosure {
            DisclosureInput::Decides => {}
            // Branch rows are named by the head and selected commit ids.
            DisclosureInput::DecidesOnBranch | DisclosureInput::Inert => continue,
        }
        let (scope, id) = (spec.tier.scope(), cluster.id());
        let range = RowKey::cluster_range(scope, id);
        let adjacent = |run: &&mut RangeInclusive<RowKey>| {
            run.end().scope() == scope && run.end().cluster().checked_add(1) == Some(id)
        };
        if let Some(run) = ranges.last_mut().filter(adjacent) {
            *run = *run.start()..=*range.end();
        } else {
            ranges.push(range);
        }
    }
    ranges
}

impl ReadView {
    /// The digest of everything that decides what this view's audience
    /// may see.
    pub fn disclosure_fingerprint(&self) -> Result<DisclosureFingerprint, Error> {
        let rows = &self.root.home_rows;
        let principal = self.audience.principal();
        let mut hash = Sha256::new()
            .chain_update(b"worth.relational.disclosure\0")
            .chain_update(self.root.home.to_bytes())
            .chain_update(self.branch.get().to_le_bytes())
            .chain_update(self.head.id.to_bytes())
            .chain_update(self.selected.id.to_bytes())
            .chain_update(principal.table().get().to_le_bytes())
            .chain_update(principal.slot().to_le_bytes())
            .chain_update(principal.generation().to_le_bytes());
        for range in authority_ranges() {
            let stamp = rows.range_stamp(&range)?;
            let newest = stamp.newest.unwrap_or(worth_id::Stamp::ZERO);
            hash.update(stamp.count.to_le_bytes());
            hash.update(newest.epoch().get().to_le_bytes());
            hash.update(newest.seq().get().to_le_bytes());
        }
        let at = self.audience.at();
        let grants = RowKey::cluster_range(Scope::Home, SystemCluster::HomeGrants.id());
        // A grant's window is `start <= at < expiry`. Every other field of a
        // grant row is named by the range stamps above; the window is the
        // only part whose meaning moves with the instant. An unreadable
        // grant row has no window to count, so it refuses the digest.
        let (mut started, mut lapsed, mut unreadable) = (0u64, 0u64, None);
        let reached = |bound: Option<Timestamp>| u64::from(bound.is_some_and(|bound| at >= bound));
        rows.scan(&grants, |_, row| match GrantRow::decode(row.cell()) {
            Ok(GrantRow {
                id: _,
                subject: _,
                builtin: _,
                allow: _,
                expires_at,
                custom: _,
                valid_from,
                parent: _,
                delegable: _,
            }) => {
                started += reached(valid_from);
                lapsed += reached(expires_at);
            }
            Err(error) => unreadable = Some(error),
        })?;
        if let Some(error) = unreadable {
            return Err(error);
        }
        hash.update(started.to_le_bytes());
        hash.update(lapsed.to_le_bytes());
        Ok(DisclosureFingerprint(hash.finalize().into()))
    }
}
