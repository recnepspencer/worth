//! What a membership carries to its member: the allows and denials of the
//! group it joins and of every group above that one, and whatever the
//! schema's rules give or withhold by relation.

use std::collections::{BTreeMap, BTreeSet};

use worth_authz::{ClosureIndex, GrantEffect, PathEffect, RebacPolicy};
use worth_id::EntityId;
use worth_relational::{
    each_grant, grant_at, DbRoot, Error, LoggedWrite, RowKey, Scope, StoredCell, SystemCluster,
};

use super::Change;

/// Who the point allows and denies, who the archive's end denies, and the
/// group hierarchy at each.
pub(super) struct Subjects {
    allowed: BTreeSet<EntityId>,
    denied: BTreeSet<EntityId>,
    denied_since: BTreeSet<EntityId>,
    groups: ClosureIndex,
    groups_since: ClosureIndex,
    /// A path rule may allow any group's members something.
    rules_allow: bool,
    /// A conflict or path rule may withhold something from them.
    rules_withhold: bool,
}

impl Subjects {
    /// Reads `root`'s grants and memberships, and what the `last` writes
    /// after it make of them. Empty when no membership changed.
    pub(super) fn of(
        root: &DbRoot,
        last: &BTreeMap<RowKey, LoggedWrite>,
        policy: &RebacPolicy,
    ) -> Result<Self, Error> {
        let mut found = Self {
            allowed: BTreeSet::new(),
            denied: BTreeSet::new(),
            denied_since: BTreeSet::new(),
            groups: ClosureIndex::new(),
            groups_since: ClosureIndex::new(),
            rules_allow: false,
            rules_withhold: !policy.conflict_rules().is_empty(),
        };
        for rule in policy.path_rules() {
            match rule.effect() {
                PathEffect::Allow(_) => found.rules_allow = true,
                PathEffect::Deny(_) => found.rules_withhold = true,
            }
        }
        let range = RowKey::cluster_range(Scope::Home, SystemCluster::Memberships.id());
        if last.range(range.clone()).next().is_none() {
            return Ok(found);
        }
        each_grant(&root.home_rows, |key, grant| match grant.effect() {
            GrantEffect::Allow => {
                found.allowed.insert(grant.subject());
            }
            GrantEffect::Deny => {
                found.denied.insert(grant.subject());
                if !last.contains_key(&key) {
                    found.denied_since.insert(grant.subject());
                }
            }
        })?;
        for (key, write) in last {
            if key.cluster() == SystemCluster::HomeGrants.id()
                && let Some(cell) = &write.after
            {
                let grant = grant_at(*key, cell)?;
                if grant.effect() == GrantEffect::Deny {
                    found.denied_since.insert(grant.subject());
                }
            }
        }
        let mut edges = BTreeSet::new();
        root.home_rows.scan(&range, |key, _| {
            edges.insert((key.entity(), key.item()));
        })?;
        found.groups = ClosureIndex::from_edges(edges.iter().copied());
        for (key, write) in last.range(range) {
            let edge = (key.entity(), key.item());
            match write.after {
                Some(_) => edges.insert(edge),
                None => edges.remove(&edge),
            };
        }
        found.groups_since = ClosureIndex::from_edges(edges);
        Ok(found)
    }

    /// What a membership in `group` that stood at the point and stands at
    /// the archive's end as `(was, is)` withdraws; `row` is its row there.
    ///
    /// Ending one withdraws the allows it carried, and would lift any
    /// denial it carried too. Beginning one withdraws what its denials
    /// withhold, and would open any allow the point gives those groups.
    pub(super) fn change(
        &self,
        group: EntityId,
        (was, is): (bool, bool),
        row: Option<&StoredCell>,
    ) -> Change {
        let allows = self.rules_allow || reaches(&self.groups, group, &self.allowed);
        let (withdraws, opens) = match (was, is) {
            (true, false) => {
                let denies = self.rules_withhold || reaches(&self.groups, group, &self.denied);
                (allows, denies)
            }
            (false, true) => {
                let denied = reaches(&self.groups_since, group, &self.denied_since);
                (self.rules_withhold || denied, allows)
            }
            (true, true) | (false, false) => return Change::Keeps,
        };
        match (withdraws, opens) {
            (false, _) => Change::Keeps,
            (true, false) => Change::Withdraws(row.cloned()),
            (true, true) => Change::Inapplicable,
        }
    }
}

/// Whether `group`, or a group above it in `groups`, is one of `subjects`.
fn reaches(groups: &ClosureIndex, group: EntityId, subjects: &BTreeSet<EntityId>) -> bool {
    subjects.contains(&group)
        || groups
            .reachable_from(group)
            .any(|above| subjects.contains(&above))
}
