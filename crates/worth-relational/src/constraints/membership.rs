//! The transitive closure of group membership over a root's home rows,
//! for committed reads: built from the membership rows the first time a
//! view authorizes, then carried across every commit by the membership
//! rows it adds and removes, so a nested group resolves by one closure
//! lookup instead of a traversal. Transactions keep traversing, so each
//! membership row they rely on stays in their read set.

use std::sync::{Arc, OnceLock};

use worth_authz::{ClosureDelta, ClosureIndex};

use crate::rows::{RowChange, RowKey, RowSpace, Scope, SystemCluster};
use crate::Error;

#[derive(Clone, Default)]
pub(crate) struct MembershipClosure(Arc<OnceLock<ClosureIndex>>);

fn memberships() -> std::ops::RangeInclusive<RowKey> {
    RowKey::cluster_range(Scope::Home, SystemCluster::Memberships.id())
}

impl MembershipClosure {
    /// The closure of `home`'s membership rows, which this closure was
    /// carried to; built from them on first use.
    pub(crate) fn of(&self, home: &RowSpace) -> Result<&ClosureIndex, Error> {
        if let Some(built) = self.0.get() {
            return Ok(built);
        }
        let mut edges = Vec::new();
        home.scan(&memberships(), |key, _| {
            edges.push((key.entity(), key.item()))
        })?;
        Ok(self.0.get_or_init(|| ClosureIndex::from_edges(edges)))
    }

    /// The closure after home row `changes`: the membership rows they add
    /// and remove applied to it if it was built, else still unbuilt.
    pub(crate) fn advanced(&self, changes: &[RowChange]) -> Result<Self, Error> {
        let range = memberships();
        let mut delta = ClosureDelta::new();
        for change in changes.iter().filter(|change| range.contains(&change.key)) {
            let edge = (change.key.entity(), change.key.item());
            match (&change.before, &change.after) {
                (None, Some(_)) => delta.add(edge.0, edge.1),
                (Some(_), None) => delta.remove(edge.0, edge.1),
                _ => continue,
            };
        }
        if delta.is_empty() {
            return Ok(self.clone());
        }
        let Some(built) = self.0.get() else {
            return Ok(Self::default());
        };
        let mut next = built.clone();
        next.apply(&delta)?;
        Ok(Self(Arc::new(OnceLock::from(next))))
    }
}
