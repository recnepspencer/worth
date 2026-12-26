//! Which partitions a grant on a single entity may deny a row of.

use std::collections::BTreeSet;

use worth_id::{EntityId, ScopeKey};

use super::grant_rows::{readable_allow, ENTITY_TARGET};
use crate::rows::{directory_key, DirectoryRow, RowKey, RowRead, Scope, SystemCluster};
use crate::Error;

/// Where grants on single entities may deny.
#[derive(Default)]
pub(super) struct RowDenies {
    everywhere: bool,
    scopes: BTreeSet<ScopeKey>,
}

/// Where a deny on one entity reaches.
enum Reach {
    Nowhere,
    Partition(ScopeKey),
    Everywhere,
}

impl RowDenies {
    /// Any grant row that is not a readable allow counts as a deny. A
    /// denied entity reaches its own partition, and every partition once
    /// anything relates to it, since a related row may inherit the deny; an
    /// entity absent from the branch reaches none. A fact that fails to
    /// load reaches every partition, and is handed to `failed`.
    pub(super) fn read<H: RowRead + ?Sized, B: RowRead + ?Sized>(
        home: &H,
        branch: &B,
        failed: &mut dyn FnMut(Error),
    ) -> Self {
        let range = RowKey::cluster_range(Scope::Home, SystemCluster::HomeGrants.id());
        let mut denied = BTreeSet::new();
        let read = home.rows(&range, &mut |key, fields| {
            if key.aspect() == ENTITY_TARGET && !readable_allow(fields) {
                denied.insert(key.entity());
            }
        });
        let mut reach = Self::default();
        if let Err(error) = read {
            failed(error);
            reach.everywhere = true;
            return reach;
        }
        for entity in denied {
            match deny_reach(branch, entity) {
                Ok(Reach::Nowhere) => {}
                Ok(Reach::Partition(scope)) => {
                    reach.scopes.insert(scope);
                }
                Ok(Reach::Everywhere) => reach.everywhere = true,
                Err(error) => {
                    failed(error);
                    reach.everywhere = true;
                }
            }
        }
        reach
    }

    pub(super) fn reaches(&self, scope: ScopeKey) -> bool {
        self.everywhere || self.scopes.contains(&scope)
    }
}

fn deny_reach<B: RowRead + ?Sized>(branch: &B, entity: EntityId) -> Result<Reach, Error> {
    let mut related = false;
    branch.rows(
        &RowKey::entity_range(Scope::Branch, SystemCluster::RelationIn.id(), entity),
        &mut |_, _| related = true,
    )?;
    if related {
        return Ok(Reach::Everywhere);
    }
    Ok(match branch.row(&directory_key(entity))? {
        Some(cell) => Reach::Partition(DirectoryRow::decode(&cell)?.scope),
        None => Reach::Nowhere,
    })
}
